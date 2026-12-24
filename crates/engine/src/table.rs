//! The turntable, and its part in a scan (story T-10).

use turntable::{
    Connect, OutOfRange, Remote, State, Status, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed,
};

use crate::table_scan::{Step, TableScan};
use crate::{Controller, Phase, Source, Wake};

/// Slow enough for many laser lines per degree, and in Revo Scan's range.
const TURN_SECONDS: f64 = 60.0;

/// Dropping it stops every movement it started.
pub struct Table {
    wake: Wake,
    connect: Connect,
    remote: Option<Remote>,
    scan: Option<TableScan>,
    /// Start, Pause, Resume and Stop of a scan count for the table too.
    is_used: bool,
    turn_seconds: f64,
}

impl Table {
    pub fn new(wake: Wake, connect: Connect) -> Self {
        Self {
            wake,
            connect,
            remote: None,
            scan: None,
            is_used: false,
            turn_seconds: TURN_SECONDS,
        }
    }

    /// `None` before the first connection.
    pub fn status(&self) -> Option<Status> {
        self.remote.as_ref().map(Remote::status)
    }

    /// Takes a few seconds in the background, and moves nothing.
    pub fn connect_if_needed(&mut self) {
        if matches!(self.status(), None | Some(Status::Ended(_))) {
            // The old connection must be gone first.
            self.remote = None;
            let wake = self.wake.clone();
            self.remote = Some(Remote::connect(self.connect, move || wake()));
        }
    }

    /// A running scan can still use the table when it is connected later.
    pub fn cancel_connecting(&mut self) {
        self.remote = None;
    }

    pub fn disconnect(&mut self) {
        self.remote = None;
        // A new connection knows nothing about the old turn.
        self.scan = None;
    }

    pub fn is_used(&self) -> bool {
        self.is_used
    }

    pub fn use_or_not(&mut self) {
        self.is_used = !self.is_used;
        if self.is_used {
            self.connect_if_needed();
        }
    }

    /// Whether it turns for a scan now, or will.
    pub fn is_scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub fn is_moving(&self) -> bool {
        self.state().is_some_and(|s| s.is_turning || s.is_tilting)
    }

    /// `None` unless it is connected.
    fn state(&self) -> Option<State> {
        match self.status()? {
            Status::Connected(state) => Some(state),
            Status::Connecting | Status::Ended(_) => None,
        }
    }

    pub fn turn_seconds(&self) -> f64 {
        self.turn_seconds
    }

    /// For a full turn, by hand and in scans.
    pub fn set_turn_seconds(&mut self, seconds: f64) {
        self.turn_seconds = seconds;
    }

    /// Clockwise seen from above, or back when negative. **It moves.**
    pub fn turn(&mut self, degrees: f64) -> Result<(), OutOfRange> {
        let (angle, speed) = turn_values(degrees, self.turn_seconds)?;
        if let Some(remote) = &mut self.remote {
            remote.turn(angle, speed);
        }
        Ok(())
    }

    /// The shorter way to where it was when switched on. **It moves.**
    pub fn turn_back(&mut self) -> Result<(), OutOfRange> {
        let speed = TurnSpeed::new(self.turn_seconds)?;
        if let Some(remote) = &mut self.remote {
            remote.turn_back(speed);
        }
        Ok(())
    }

    /// **It moves,** and objects can slide.
    pub fn tilt(&self, degrees: f64, seconds: f64) -> Result<(), OutOfRange> {
        let (angle, speed) = (TiltAngle::new(degrees)?, TiltSpeed::new(seconds)?);
        if let Some(remote) = &self.remote {
            remote.tilt(angle, speed);
        }
        Ok(())
    }

    /// **It moves.**
    pub fn level(&self, seconds: f64) -> Result<(), OutOfRange> {
        let speed = TiltSpeed::new(seconds)?;
        if let Some(remote) = &self.remote {
            remote.level(speed);
        }
        Ok(())
    }

    /// Stops all movement.
    pub fn stop(&self) {
        if let Some(remote) = &self.remote {
            remote.stop();
        }
    }

    /// Call it for every new scan. Playing a recording needs no turntable.
    pub fn scan_started(&mut self, source: Option<&Source>) {
        let is_wanted = self.is_used && source == Some(&Source::Scanner);
        self.scan = is_wanted.then(|| TableScan::new(self.turn_seconds));
        if is_wanted {
            self.connect_if_needed();
        }
    }

    /// Keeps the table and the scan together. `tracked` counts the frames of
    /// this scan with a known position.
    pub fn follow_scan(&mut self, controller: &mut Controller, tracked: usize) {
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
            Step::Turn(degrees) => match turn_values(degrees, self.turn_seconds) {
                Ok((angle, speed)) => scan.turn_started(remote.turn(angle, speed)),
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
            Step::FinishScan => {
                controller.stop();
                self.scan = None;
            }
        }
        if matches!(phase, Phase::Finishing | Phase::Ready) {
            self.scan = None;
        }
    }
}

fn turn_values(degrees: f64, seconds: f64) -> Result<(TurnAngle, TurnSpeed), OutOfRange> {
    Ok((TurnAngle::new(degrees)?, TurnSpeed::new(seconds)?))
}
