//! The turntable, and its part in a scan (story T-10).

use turntable::{Connect, Remote, State, Status, TurnAngle, TurnSpeed};

use crate::table_scan::{Step, TableScan};
use crate::{Controller, Phase, Refusal, ScanCommand, Source, TurntableCommand, Wake};

/// Dropping it stops every movement it started.
pub struct Table {
    wake: Wake,
    connect: Connect,
    remote: Option<Remote>,
    scan: Option<TableScan>,
    /// Start, Pause, Resume and Stop of a scan count for the table too.
    is_used: bool,
    turn_speed: TurnSpeed,
    /// Something else has the connection for now.
    is_lent: bool,
}

impl Table {
    pub(crate) fn new(wake: Wake, connect: Connect) -> Self {
        Self {
            wake,
            connect,
            remote: None,
            scan: None,
            is_used: false,
            turn_speed: TurnSpeed::default(),
            is_lent: false,
        }
    }

    /// `None` before the first connection.
    pub fn status(&self) -> Option<Status> {
        self.remote.as_ref().map(Remote::status)
    }

    /// Takes a few seconds in the background, and moves nothing.
    fn connect_if_needed(&mut self) {
        if matches!(self.status(), None | Some(Status::Ended(_))) {
            // The old connection must be gone first.
            self.remote = None;
            let wake = self.wake.clone();
            self.remote = Some(Remote::connect(self.connect, move || wake()));
        }
    }

    /// Lets go of the table, so that something else can connect to it.
    pub(crate) fn lend(&mut self) -> Connect {
        self.is_lent = self.remote.take().is_some();
        // The rest of a turn is worth nothing after someone else moved the table.
        self.scan = None;
        self.connect
    }

    /// Connects again if it was connected before [`Self::lend`]. Only when the
    /// other connection is gone.
    pub(crate) fn take_back(&mut self) {
        if std::mem::take(&mut self.is_lent) {
            self.connect_if_needed();
        }
    }

    pub fn is_used(&self) -> bool {
        self.is_used
    }

    /// Whether it turns for a scan now, or will.
    pub fn is_scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub fn is_moving(&self) -> bool {
        self.state().is_some_and(|s| s.is_turning || s.is_tilting)
    }

    pub fn is_connected(&self) -> bool {
        self.state().is_some()
    }

    /// `None` unless it is connected.
    fn state(&self) -> Option<State> {
        match self.status()? {
            Status::Connected(state) => Some(state),
            Status::Connecting | Status::Ended(_) => None,
        }
    }

    /// By hand and in scans.
    pub fn turn_speed(&self) -> TurnSpeed {
        self.turn_speed
    }

    pub(crate) fn check(&self, command: &TurntableCommand) -> Result<(), Refusal> {
        match command {
            TurntableCommand::Connect
            | TurntableCommand::CancelConnecting
            | TurntableCommand::Disconnect
            | TurntableCommand::Use(_)
            | TurntableCommand::Stop => return Ok(()),
            // During such a scan, only stopping makes sense.
            _ if self.scan.is_some() => return Err(Refusal::TableScanning),
            TurntableCommand::SetTurnSpeed(_) => return Ok(()),
            TurntableCommand::Turn(_)
            | TurntableCommand::TurnBack
            | TurntableCommand::Tilt(..)
            | TurntableCommand::Level(_) => {}
        }
        let state = self.state().ok_or(Refusal::TableNotConnected)?;
        let is_turn = matches!(
            command,
            TurntableCommand::Turn(_) | TurntableCommand::TurnBack
        );
        if (is_turn && state.is_turning) || (!is_turn && state.is_tilting) {
            return Err(Refusal::TableMoving);
        }
        Ok(())
    }

    /// Only after [`Self::check`].
    pub(crate) fn execute(&mut self, command: TurntableCommand) {
        match command {
            TurntableCommand::Connect => self.connect_if_needed(),
            // A running scan can still use the table when it is connected later.
            TurntableCommand::CancelConnecting => self.remote = None,
            TurntableCommand::Disconnect => {
                self.remote = None;
                // A new connection knows nothing about the old turn.
                self.scan = None;
            }
            TurntableCommand::Use(is_used) => {
                self.is_used = is_used;
                if is_used {
                    self.connect_if_needed();
                }
            }
            TurntableCommand::SetTurnSpeed(speed) => self.turn_speed = speed,
            command => {
                if let Some(remote) = &mut self.remote {
                    move_by_hand(remote, &command, self.turn_speed);
                }
            }
        }
    }

    /// Call it for every new scan. Playing a recording needs no turntable.
    pub(crate) fn scan_started(&mut self, source: Option<&Source>) {
        let is_wanted = self.is_used && source == Some(&Source::Scanner);
        self.scan = is_wanted.then(|| TableScan::new(self.turn_speed.seconds_per_turn(), 0));
        if is_wanted {
            self.connect_if_needed();
        }
    }

    /// Whether the table begins another full turn when the paused scan goes on.
    /// Not if it was lost: that scan goes on without it.
    pub(crate) fn turns_again(&self, source: Option<&Source>) -> bool {
        let is_there = matches!(
            self.status(),
            Some(Status::Connecting | Status::Connected(_))
        );
        self.scan.is_none() && self.is_used && is_there && source == Some(&Source::Scanner)
    }

    /// Call it when a paused scan goes on. The rest of a turn just follows, but
    /// after a full one another begins.
    pub(crate) fn scan_resumed(&mut self, source: Option<&Source>, tracked: usize) {
        if self.turns_again(source) {
            let seconds = self.turn_speed.seconds_per_turn();
            self.scan = Some(TableScan::new(seconds, tracked));
        }
    }

    /// Runs a command of the scan. Another laser mode turns the laser off for
    /// some seconds. As after any pause, the table then goes back over what it
    /// turned meanwhile.
    pub(crate) fn execute_for_scan(
        &mut self,
        controller: &mut Controller,
        command: ScanCommand,
        tracked: usize,
    ) {
        let is_other_mode = matches!(
            command,
            ScanCommand::SetMethod(_) | ScanCommand::SetSurface(_)
        );
        if !is_other_mode || self.scan.is_none() || controller.phase() != Phase::Scanning {
            controller.execute(command);
            return;
        }
        controller.pause();
        self.follow_scan(controller, tracked);
        controller.execute(command);
        controller.resume();
    }

    /// Keeps the table and the scan together. `tracked` counts the frames of
    /// this scan with a known position.
    pub(crate) fn follow_scan(&mut self, controller: &mut Controller, tracked: usize) {
        let (Some(scan), Some(remote)) = (&mut self.scan, &mut self.remote) else {
            return;
        };
        let phase = controller.phase();
        let state = match remote.status() {
            Status::Connected(state) => state,
            Status::Connecting => {
                scan.wait_for_table(phase, tracked);
                if matches!(phase, Phase::Finishing | Phase::Ready) {
                    self.scan = None;
                }
                return;
            }
            Status::Ended(problem) => {
                self.scan = None;
                if matches!(phase, Phase::Scanning | Phase::Paused) {
                    controller.warn(format!(
                        "The scan goes on without the turntable ({problem}). Press Stop when \
                         you have everything."
                    ));
                }
                return;
            }
        };
        match scan.step(phase, tracked, state.last_turn) {
            Step::None => {}
            Step::Turn(degrees) => match TurnAngle::new(degrees) {
                Ok(angle) => scan.turn_started(remote.turn(angle, self.turn_speed)),
                Err(error) => {
                    self.scan = None;
                    controller.warn(error.to_string());
                }
            },
            Step::StopTable => remote.stop(),
            Step::PauseScan => {
                controller.pause();
                let reason = state
                    .problem
                    .unwrap_or("the turntable was stopped".to_owned());
                controller.warn(format!(
                    "Scan paused ({reason}). Press Resume to scan the rest of the turn."
                ));
            }
            Step::EndTurn => {
                controller.end_turn();
                self.scan = None;
            }
        }
        if matches!(phase, Phase::Finishing | Phase::Ready) {
            self.scan = None;
        }
    }
}

fn move_by_hand(remote: &mut Remote, command: &TurntableCommand, turn_speed: TurnSpeed) {
    match *command {
        TurntableCommand::Turn(angle) => {
            remote.turn(angle, turn_speed);
        }
        TurntableCommand::TurnBack => remote.turn_back(turn_speed),
        TurntableCommand::Tilt(angle, speed) => remote.tilt(angle, speed),
        TurntableCommand::Level(speed) => remote.level(speed),
        TurntableCommand::Stop => remote.stop(),
        TurntableCommand::Connect
        | TurntableCommand::CancelConnecting
        | TurntableCommand::Disconnect
        | TurntableCommand::Use(_)
        | TurntableCommand::SetTurnSpeed(_) => {}
    }
}
