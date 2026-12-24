//! Runs commands and hands out what happened (story S-05).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use device_api::{Button, Scanners};
use fusion::Cloud;
use scanning::{CameraImages, Update};
use turntable::Connect;
use update::{Staged, Updates};

use crate::hd_turn::Devices;
use crate::job::Message;
use crate::joining::{Joining, Work};
use crate::library::{Kind, free_folder};
use crate::{
    Command, Controller, Desk, Effect, EngineError, JoinNews, Method, NewScan, News, PartCommand,
    Phase, Refusal, ScanCommand, Source, Table, TurntableCommand, UpdateCommand, Updater, Wake,
};

/// What happened to the part when a scan was saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adding {
    /// Nothing, because it is busy or wasn't asked for.
    No,
    ToOpenPart,
    ToNewPart,
}

pub enum Event {
    /// A button on the scanner. What it means is up to the program.
    Pressed(Button),
    /// A problem that the user has to know.
    Warning(String),
    /// A scan in progress.
    Growing(Box<Update>),
    /// The complete cloud of a scan or a saved file.
    Complete {
        cloud: Arc<Cloud>,
        /// Why it ended earlier than planned.
        problem: Option<String>,
    },
    Saved {
        path: PathBuf,
        adding: Adding,
    },
    Part(News),
    /// About a turn in HD, or pictures that are joined.
    Join(JoinNews),
    /// A turn of the table is over, with the laser or in HD, or it failed. The
    /// light is off. Unless the user ended the scan or it has nothing yet, it is
    /// paused for the next part.
    TurnEnded(Result<(), EngineError>),
}

/// The scan, the turntable and the part. It belongs to one thread; the others
/// report to it through queues.
pub struct Session {
    // They are dropped in this order: the laser goes off, then the table stops.
    joining: Option<Joining>,
    scan: Controller,
    table: Table,
    part: Desk,
    updater: Updater,
    presses: Receiver<Button>,
    /// From commands, still to be handed out.
    events: VecDeque<Event>,
    wake: Wake,
    /// Frames of the running scan with a known position.
    tracked: usize,
}

impl Session {
    /// Connects to nothing yet.
    pub fn new(wake: Wake, scanners: Arc<dyn Scanners>, connect_turntable: Connect) -> Self {
        let (sender, presses) = channel();
        let on_press = {
            let wake = wake.clone();
            move |button| {
                // Without a session there is nothing to control.
                _ = sender.send(button);
                wake();
            }
        };
        Self {
            joining: None,
            scan: Controller::new(wake.clone(), scanners, on_press),
            table: Table::new(wake.clone(), connect_turntable),
            part: Desk::new(wake.clone()),
            updater: Updater::new(wake.clone()),
            presses,
            events: VecDeque::new(),
            wake,
            tracked: 0,
        }
    }

    /// Makes updates possible. A new version goes to `installer`, which must wait for
    /// the end of this session: only then the laser is off and the table stands still.
    pub fn offer_updates(&mut self, updates: Updates, installer: Sender<Staged>) {
        self.updater.offer(updates, installer);
    }

    pub fn updater(&self) -> &Updater {
        &self.updater
    }

    pub fn scan(&self) -> &Controller {
        &self.scan
    }

    pub fn table(&self) -> &Table {
        &self.table
    }

    pub fn part(&self) -> &Desk {
        &self.part
    }

    /// Whether the command is possible now, or why not.
    pub fn check(&self, command: &Command) -> Result<(), Refusal> {
        if let Some(joining) = &self.joining {
            check_beside(joining, command)?;
        }
        match command {
            Command::Scan(ScanCommand::HdTurn(_)) if self.table.is_moving() => {
                Err(Refusal::TableMoving)
            }
            Command::Scan(ScanCommand::SetMethod(Method::HdTurn)) if !self.table.is_connected() => {
                Err(Refusal::TableNotConnected)
            }
            Command::Scan(command) => self.scan.check(command),
            Command::Turntable(TurntableCommand::Use(_)) if !self.is_between_turns() => {
                Err(Refusal::ScanRunning)
            }
            Command::Turntable(command) => self.table.check(command),
            Command::Part(command) => self.part.check(command),
            Command::Update(command) => self.check_update(*command),
        }
    }

    /// An update must never disturb a scan, the laser or the table.
    fn check_update(&self, command: UpdateCommand) -> Result<(), Refusal> {
        self.updater.check(command)?;
        if command == UpdateCommand::Cancel {
            return Ok(());
        }
        if self.scan.phase() != Phase::Ready || self.joining.is_some() || self.scan.is_loading() {
            return Err(Refusal::ScanRunning);
        }
        // Then its camera can be open, or just be opening.
        if self.scan.source() == Some(&Source::Scanner) {
            return Err(Refusal::ScannerInUse);
        }
        if self.table.is_moving() {
            return Err(Refusal::TableMoving);
        }
        if self.part.is_working() {
            return Err(Refusal::PartBusy);
        }
        match command {
            UpdateCommand::Install { discards: false } if self.scan.has_unique_scan() => {
                Err(Refusal::UnsavedScan)
            }
            _ => Ok(()),
        }
    }

    /// Whether no part of a scan depends on the table now.
    fn is_between_turns(&self) -> bool {
        match self.scan.phase() {
            Phase::Ready => true,
            Phase::Paused => !self.table.is_scanning(),
            Phase::Scanning | Phase::HdTurn | Phase::Finishing => false,
        }
    }

    /// What the command would do outside the computer now.
    pub fn effect(&self, command: &Command) -> Effect {
        let is_scanner = self.scan.source() == Some(&Source::Scanner);
        match command {
            Command::Scan(ScanCommand::New { source, .. }) => Effect {
                // For a turn in HD, the camera stays closed until it starts.
                lights_laser: *source == Source::Scanner && self.scan.method() != Method::HdTurn,
                moves_table: false,
            },
            Command::Scan(ScanCommand::Start { .. }) => Effect {
                lights_laser: is_scanner,
                moves_table: is_scanner && self.table.is_used(),
            },
            Command::Scan(ScanCommand::HdTurn(_)) => Effect {
                lights_laser: true,
                moves_table: true,
            },
            Command::Scan(ScanCommand::Resume) => Effect {
                lights_laser: is_scanner,
                moves_table: self.table.is_scanning() || self.table.turns_again(self.scan.source()),
            },
            Command::Scan(ScanCommand::SetMethod(_) | ScanCommand::SetSurface(_))
                if self.scan.phase() == Phase::Scanning =>
            {
                Effect {
                    lights_laser: is_scanner,
                    moves_table: self.table.is_scanning(),
                }
            }
            Command::Turntable(
                TurntableCommand::Turn(_)
                | TurntableCommand::TurnBack
                | TurntableCommand::Tilt(..)
                | TurntableCommand::Level(_),
            ) => Effect {
                lights_laser: false,
                moves_table: true,
            },
            Command::Scan(_) | Command::Turntable(_) | Command::Part(_) | Command::Update(_) => {
                Effect::default()
            }
        }
    }

    /// Returns at once: long work goes on in the background and reports through
    /// [`Self::next_event`]. After an error, everything is as before.
    pub fn execute(&mut self, command: Command) -> Result<(), EngineError> {
        let id = command.id();
        if let Err(refusal) = self.check(&command) {
            tracing::info!("{id} refused: {refusal}");
            return Err(refusal.into());
        }
        if !command.is_adjustment() {
            let effect = self.effect(&command);
            tracing::info!(effect.lights_laser, effect.moves_table, "{id}");
        }
        if self.is_before_scan(&command) {
            self.updater.make_way();
        }
        match command {
            Command::Scan(ScanCommand::Save { folder, parts }) => {
                let path = self.scan.save(&folder)?;
                let adding = parts.map_or(Adding::No, |parts| self.add_saved(&path, parts));
                self.events.push_back(Event::Saved { path, adding });
                (self.wake)();
            }
            Command::Scan(ScanCommand::HdTurn(turn)) => {
                let known = match self.scan.phase() {
                    Phase::Paused => self.scan.known(),
                    _ => Vec::new(),
                };
                let devices = Devices {
                    laser_scan: self.scan.begin_hd_turn(turn.clone()),
                    known,
                    scanners: self.scan.scanners(),
                    standby: self.scan.standby(),
                    speed: self.table.turn_speed(),
                    connect_table: self.table.lend(),
                };
                self.join(Work::HdTurn(turn, devices));
            }
            Command::Scan(ScanCommand::JoinShots { folder, above }) => {
                self.join(Work::Shots { folder, above });
            }
            Command::Scan(ScanCommand::JoinRecording(work)) => self.join(Work::Recording(work)),
            Command::Scan(command) => {
                if let (ScanCommand::Stop, Some(joining)) = (&command, &self.joining) {
                    joining.cancel();
                }
                let is_start = matches!(command, ScanCommand::Start { .. });
                let is_resume = command == ScanCommand::Resume;
                if is_resume && !self.scan.has_laser_scan() {
                    // Its frames are counted from here.
                    self.tracked = 0;
                }
                self.table
                    .execute_for_scan(&mut self.scan, command, self.tracked);
                if is_start {
                    self.tracked = 0;
                    self.table.scan_started(self.scan.source());
                }
                if is_resume {
                    self.table.scan_resumed(self.scan.source(), self.tracked);
                }
                self.join_ended_scan();
            }
            Command::Turntable(command) => {
                if let (TurntableCommand::Stop, Some(joining)) = (&command, &self.joining)
                    && joining.uses_table()
                {
                    joining.cancel();
                }
                self.table.execute(command);
            }
            Command::Part(command) => self.part.execute(command),
            Command::Update(command) => self.updater.execute(command),
        }
        Ok(())
    }

    /// Whether the command uses the scanner or the table, or plays a recording.
    fn is_before_scan(&self, command: &Command) -> bool {
        let effect = self.effect(command);
        let is_scan = matches!(
            command,
            Command::Scan(ScanCommand::New { .. } | ScanCommand::Start { .. })
        );
        effect.lights_laser || effect.moves_table || is_scan
    }

    /// Starts to join the parts of a scan as soon as it has ended.
    fn join_ended_scan(&mut self) {
        if let Some(parts) = self.scan.take_parts() {
            self.join(Work::Parts(parts));
        }
    }

    fn join(&mut self, work: Work) {
        self.joining = Some(Joining::start(
            work,
            self.scan.scanners(),
            self.wake.clone(),
        ));
    }

    fn add_saved(&mut self, path: &std::path::Path, parts: PathBuf) -> Adding {
        let Some(name) = path.file_stem() else {
            return Adding::No;
        };
        let scan = NewScan {
            name: name.to_string_lossy().trim().to_owned(),
            file: path.to_owned(),
        };
        if self.part.is_working() {
            Adding::No
        } else if self.part.folder().is_some() {
            self.part.execute(PartCommand::AddScan(scan));
            Adding::ToOpenPart
        } else {
            self.part.create(free_folder(&parts, Kind::Part), scan);
            Adding::ToNewPart
        }
    }

    /// Keeps the turntable and the scan together. Call it regularly, also while
    /// the window is hidden, so that the laser goes off when the table is done.
    pub fn follow_table(&mut self) {
        self.table.follow_scan(&mut self.scan, self.tracked);
    }

    /// The newest camera images of the running scan. Ask before the events,
    /// because the last one ends the scan and its images.
    pub fn take_images(&self) -> Option<CameraImages> {
        self.scan.take_images()
    }

    /// `None` when there is no more news for now.
    pub fn next_event(&mut self) -> Option<Event> {
        self.updater.follow();
        if let Some(event) = self.events.pop_front() {
            return Some(event);
        }
        if let Ok(button) = self.presses.try_recv() {
            return Some(Event::Pressed(button));
        }
        loop {
            // A message can cause a warning.
            if let Some(problem) = self.scan.next_warning() {
                return Some(Event::Warning(problem));
            }
            match self.scan.next_message() {
                Some(Message::Growing(update)) => {
                    self.tracked = update.progress.tracked;
                    return Some(Event::Growing(update));
                }
                // It waits for the other parts.
                Some(Message::Complete { .. }) if self.scan.phase() == Phase::Finishing => {}
                Some(Message::Complete { cloud, problem }) => {
                    return Some(Event::Complete { cloud, problem });
                }
                Some(Message::Lost(_) | Message::Failed(_)) => {}
                None => break,
            }
        }
        self.join_ended_scan();
        if self.scan.take_turn_end() {
            return Some(Event::TurnEnded(Ok(())));
        }
        self.scan.check_standby();
        if let Some(problem) = self.scan.next_warning() {
            return Some(Event::Warning(problem));
        }
        if let Some(news) = self.joining.as_ref().and_then(Joining::next_news) {
            return Some(self.follow_joining(news));
        }
        self.part.next_news().map(Event::Part)
    }

    fn follow_joining(&mut self, news: JoinNews) -> Event {
        match news {
            JoinNews::StopTaken { .. } => self.scan.stop_taken(),
            JoinNews::StopSeen(ref update) => self.scan.show_markers(&update.markers),
            JoinNews::Complete {
                cloud,
                file,
                problem,
            } => {
                self.scan.parts_joined(&cloud, file);
                return Event::Complete { cloud, problem };
            }
            JoinNews::Done(result) => {
                // This waits until it has let go of the table.
                self.joining = None;
                self.table.take_back();
                match self.scan.phase() {
                    Phase::HdTurn => {
                        self.scan.hd_turn_ended();
                        self.join_ended_scan();
                        return Event::TurnEnded(result);
                    }
                    Phase::Finishing => self.scan.parts_ended(&result),
                    Phase::Ready | Phase::Scanning | Phase::Paused => {}
                }
                return Event::Join(JoinNews::Done(result));
            }
            _ => {}
        }
        Event::Join(news)
    }
}

/// Whether the command can run while pictures are taken or joined.
fn check_beside(joining: &Joining, command: &Command) -> Result<(), Refusal> {
    match command {
        Command::Scan(
            ScanCommand::New { .. }
            | ScanCommand::Start { .. }
            | ScanCommand::Open { .. }
            | ScanCommand::HdTurn(_)
            | ScanCommand::JoinShots { .. }
            | ScanCommand::JoinRecording(_),
        ) => Err(Refusal::ScanRunning),
        Command::Turntable(TurntableCommand::Stop) => Ok(()),
        Command::Turntable(_) if joining.uses_table() => Err(Refusal::TableScanning),
        Command::Scan(_) | Command::Turntable(_) | Command::Part(_) | Command::Update(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use device_api::other_scanner::NoScanners;
    use device_api::{FullFieldBrightness, LaserPattern};
    use part::Merge;
    use turntable::simulator::Simulator;
    use turntable::{TiltAngle, TiltSpeed, TurnAngle};
    use update::Version;
    use update::fake_web::{FakeWeb, NEW_PROGRAM};

    use super::*;
    use crate::joining::Parts;
    use crate::{HdTurn, Notice, UpdatePhase};

    fn session() -> Session {
        Session::new(Arc::new(|| {}), Arc::new(NoScanners), |_| {
            Ok(Box::new(Simulator::new().0))
        })
    }

    fn new(source: Source) -> Command {
        let discards = false;
        ScanCommand::New { source, discards }.into()
    }

    fn turn(degrees: f64) -> Command {
        TurntableCommand::Turn(TurnAngle::new(degrees).unwrap()).into()
    }

    fn wait_until(session: &mut Session, mut is_done: impl FnMut(&Session, Option<Event>) -> bool) {
        let start = Instant::now();
        loop {
            let event = session.next_event();
            if is_done(session, event) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "it never comes");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn an_impossible_command_is_refused_with_its_reason() {
        let mut session = session();
        let scan = NewScan {
            file: PathBuf::from("a.ply"),
            name: "a".to_owned(),
        };
        let save = ScanCommand::Save {
            folder: PathBuf::from("scans"),
            parts: None,
        };
        let expected: [(Command, Refusal); 11] = [
            (
                ScanCommand::Start { discards: true }.into(),
                Refusal::NothingChosen,
            ),
            (ScanCommand::Pause.into(), Refusal::NotScanning),
            (ScanCommand::Resume.into(), Refusal::NotPaused),
            (save.into(), Refusal::NothingToSave),
            (turn(10.0), Refusal::TableNotConnected),
            (
                TurntableCommand::TurnBack.into(),
                Refusal::TableNotConnected,
            ),
            (PartCommand::Close.into(), Refusal::NoPart),
            (PartCommand::AddScan(scan).into(), Refusal::NoPart),
            (PartCommand::Merge(Merge::default()).into(), Refusal::NoPart),
            (PartCommand::DeleteMerge.into(), Refusal::NoPart),
            (PartCommand::AlignOrigin.into(), Refusal::NoPart),
        ];
        for (command, refusal) in expected {
            let id = command.id();
            assert_eq!(session.check(&command), Err(refusal), "{id}");
            let result = session.execute(command);
            assert!(
                matches!(result, Err(EngineError::Refused(why)) if why == refusal),
                "{id}"
            );
        }
        assert!(session.next_event().is_none(), "nothing happened");
    }

    /// Waits for the end of the work, which must fail.
    fn join_error(session: &mut Session) -> EngineError {
        let mut error = None;
        wait_until(session, |_, event| {
            if let Some(Event::Join(JoinNews::Done(result)) | Event::TurnEnded(result)) = event {
                error = result.err();
                return true;
            }
            false
        });
        error.unwrap()
    }

    fn hd_turn(folder: PathBuf) -> Command {
        ScanCommand::HdTurn(HdTurn {
            folder,
            step: TurnAngle::new(15.0).unwrap(),
            stops: 24,
            brightness: FullFieldBrightness::new(1).unwrap(),
            above: 1.0,
        })
        .into()
    }

    #[test]
    fn one_turn_or_recording_is_joined_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let mut session = session();
        let turn = hd_turn(folder.path().join("turn"));
        let both = Effect {
            lights_laser: true,
            moves_table: true,
        };
        assert_eq!(session.effect(&turn), both);
        let join: Command = ScanCommand::JoinShots {
            folder: folder.path().to_owned(),
            above: 1.0,
        }
        .into();
        assert_eq!(session.effect(&join), Effect::default());

        session.execute(turn.clone()).unwrap();
        // Its last news was not asked for yet.
        for (command, refusal) in [
            (turn, Refusal::ScanRunning),
            (join.clone(), Refusal::ScanRunning),
            (new(Source::Scanner), Refusal::ScanRunning),
            (TurntableCommand::Connect.into(), Refusal::TableScanning),
        ] {
            assert_eq!(session.check(&command), Err(refusal), "{}", command.id());
        }
        session.execute(TurntableCommand::Stop.into()).unwrap();
        session.execute(ScanCommand::Stop.into()).unwrap();
        assert!(matches!(join_error(&mut session), EngineError::Scan(_)));
        session.execute(join).unwrap();
        assert!(matches!(
            join_error(&mut session),
            EngineError::Recording(_)
        ));
    }

    #[test]
    fn a_connected_table_is_connected_again_after_a_turn_in_hd() {
        for was_connected in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let mut session = session();
            if was_connected {
                session.execute(TurntableCommand::Connect.into()).unwrap();
                wait_until(&mut session, |s, _| s.check(&turn(1.0)).is_ok());
            }
            session
                .execute(hd_turn(folder.path().join("turn")))
                .unwrap();
            assert!(session.table().status().is_none(), "the turn has it");
            join_error(&mut session);
            assert_eq!(session.table().status().is_some(), was_connected);
        }
    }

    #[test]
    fn a_turn_in_hd_can_be_chosen_with_a_connected_table_and_lights_no_laser() {
        let mut session = session();
        let choose = |method| Command::from(ScanCommand::SetMethod(method));
        let hd = choose(Method::HdTurn);
        assert_eq!(session.check(&hd), Err(Refusal::TableNotConnected));
        session.execute(TurntableCommand::Connect.into()).unwrap();
        wait_until(&mut session, |s, _| s.check(&hd).is_ok());
        session.execute(hd).unwrap();
        assert_eq!(session.effect(&new(Source::Scanner)), Effect::default());
        session.execute(new(Source::Scanner)).unwrap();
        assert!(!session.scan().is_on_standby());
        let start = ScanCommand::Start { discards: true }.into();
        assert_eq!(session.check(&start), Err(Refusal::HdChosen));

        let laser = Method::Laser(LaserPattern::Cross);
        session.execute(choose(laser)).unwrap();
        assert_eq!(session.scan().method(), laser);
        assert_eq!(session.check(&start), Ok(()));
    }

    #[test]
    fn a_laser_scan_is_kept_when_its_turns_in_hd_are_lost() {
        let mut session = session();
        let cloud = Arc::new(Cloud {
            points: Vec::new(),
            colors: None,
            markers: Vec::new(),
        });
        for laser in [Some(cloud), None] {
            let has_laser = laser.is_some();
            session.join(Work::Parts(Parts {
                laser,
                turns: vec![PathBuf::from("missing"), PathBuf::from("gone")],
                above: 1.0,
            }));
            let mut kept = None;
            wait_until(&mut session, |_, event| {
                if let Some(Event::Complete { problem, .. }) = &event {
                    kept = problem.clone();
                }
                matches!(event, Some(Event::Join(JoinNews::Done(_))))
            });
            let is_told = kept.is_some_and(|text| text.contains("recordings folder"));
            assert_eq!(is_told, has_laser);
        }
    }

    #[test]
    fn stopping_is_always_possible() {
        let mut session = session();
        session.execute(ScanCommand::Stop.into()).unwrap();
        session.execute(TurntableCommand::Stop.into()).unwrap();
        assert_eq!(session.scan().phase(), Phase::Ready);
    }

    #[test]
    fn a_command_tells_whether_it_lights_the_laser_or_moves_the_table() {
        let mut session = session();
        let start: Command = ScanCommand::Start { discards: false }.into();
        let laser = Effect {
            lights_laser: true,
            moves_table: false,
        };
        let both = Effect {
            moves_table: true,
            ..laser
        };
        let table = Effect {
            lights_laser: false,
            moves_table: true,
        };
        assert_eq!(session.effect(&new(Source::Scanner)), laser);
        let recording = new(Source::Recording(PathBuf::from("recording")));
        assert_eq!(session.effect(&recording), Effect::default());

        session.execute(recording).unwrap();
        session.execute(TurntableCommand::Use(true).into()).unwrap();
        assert_eq!(session.effect(&start), Effect::default(), "only played");
        session.execute(new(Source::Scanner)).unwrap();
        assert_eq!(session.effect(&start), both);
        session
            .execute(TurntableCommand::Use(false).into())
            .unwrap();
        assert_eq!(session.effect(&start), laser);

        let speed = TiltSpeed::new(90.0).unwrap();
        let tilt = TurntableCommand::Tilt(TiltAngle::new(5.0).unwrap(), speed);
        for command in [
            turn(5.0),
            TurntableCommand::TurnBack.into(),
            tilt.into(),
            TurntableCommand::Level(speed).into(),
        ] {
            assert_eq!(session.effect(&command), table, "{}", command.id());
        }
        for command in [TurntableCommand::Connect, TurntableCommand::Stop] {
            assert_eq!(session.effect(&command.into()), Effect::default());
        }
    }

    #[test]
    fn the_table_turns_once_at_a_time() {
        let mut session = session();
        session.execute(TurntableCommand::Connect.into()).unwrap();
        wait_until(&mut session, |s, _| s.check(&turn(300.0)).is_ok());
        session.execute(turn(300.0)).unwrap();
        wait_until(&mut session, |s, _| s.table().is_moving());
        assert_eq!(session.check(&turn(1.0)), Err(Refusal::TableMoving));
        session.execute(TurntableCommand::Stop.into()).unwrap();
        wait_until(&mut session, |s, _| !s.table().is_moving());
        assert_eq!(session.check(&turn(1.0)), Ok(()));
    }

    #[test]
    fn a_saved_scan_goes_into_the_part_unless_it_is_busy() {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        let save = |parts| -> Command {
            let folder = place("scans");
            ScanCommand::Save { folder, parts }.into()
        };
        let saved = |event| match event {
            Some(Event::Saved { path, adding }) => (path, adding),
            _ => panic!("the scan was not saved first"),
        };
        let mut session = session();
        for (parts, name, expected) in [
            (None, "scan.ply", Adding::No),
            (Some(place("parts")), "scan-2.ply", Adding::ToNewPart),
            // The new part still works on the scan before.
            (Some(place("parts")), "scan-3.ply", Adding::No),
        ] {
            session.scan.set_unsaved(Arc::new(Cloud {
                points: Vec::new(),
                colors: None,
                markers: Vec::new(),
            }));
            session.execute(save(parts)).unwrap();
            assert!(!session.scan().can_save());
            let (path, adding) = saved(session.next_event());
            assert_eq!((path, adding), (place("scans").join(name), expected));
            assert!(place("scans").join(name).is_file());
        }
        assert_eq!(
            session.part().folder(),
            Some(&*place("parts").join("part-1"))
        );
    }

    #[test]
    fn a_part_tells_when_its_work_is_done() {
        let folder = tempfile::tempdir().unwrap();
        let part = folder.path().join("part");
        let mut session = session();
        session.execute(PartCommand::Open(part).into()).unwrap();
        assert_eq!(
            session.check(&PartCommand::Close.into()),
            Err(Refusal::PartBusy)
        );
        wait_until(&mut session, |_, event| {
            matches!(event, Some(Event::Part(News::Done(None))))
        });
        let align: Command = PartCommand::AlignOrigin.into();
        assert_eq!(session.check(&align), Err(Refusal::NoScans));
        let missing = NewScan {
            file: folder.path().join("missing.ply"),
            name: "missing".to_owned(),
        };
        session
            .execute(PartCommand::AddScan(missing).into())
            .unwrap();
        wait_until(&mut session, |_, event| {
            matches!(
                event,
                Some(Event::Part(News::Done(Some(Notice::Problem(_)))))
            )
        });
        session.execute(PartCommand::Close.into()).unwrap();
        assert!(session.part().folder().is_none());
    }

    /// A session that finds version 0.2.0, with an installed program in `folder`.
    fn with_updates(folder: &std::path::Path) -> (Session, Arc<FakeWeb>, Receiver<Staged>) {
        let program = folder.join("scanner-app.exe");
        std::fs::write(&program, "old").unwrap();
        let web = Arc::new(FakeWeb::new("0.2.0"));
        let mut session = session();
        let (installer, staged) = channel();
        let updates = Updates {
            web: web.clone(),
            program,
            version: Version::new(0, 1, 0),
            key: None,
        };
        session.offer_updates(updates, installer);
        (session, web, staged)
    }

    fn run(session: &mut Session, command: UpdateCommand, until: UpdatePhase) {
        session.execute(command.into()).unwrap();
        wait_until(session, |s, _| s.updater().phase() == until);
    }

    const INSTALL: UpdateCommand = UpdateCommand::Install { discards: false };

    #[test]
    fn an_update_is_found_loaded_and_handed_over_step_by_step() {
        let folder = tempfile::tempdir().unwrap();
        let (mut session, _, staged) = with_updates(folder.path());
        let check = |s: &Session, command: UpdateCommand| s.check(&command.into());
        assert_eq!(
            check(&session, UpdateCommand::Download),
            Err(Refusal::NoNewVersion)
        );
        run(&mut session, UpdateCommand::Check, UpdatePhase::Idle);
        let found = session.updater().release().map(|r| r.version.clone());
        assert_eq!(found, Some(Version::new(0, 2, 0)));
        assert_eq!(check(&session, INSTALL), Err(Refusal::UpdateNotLoaded));

        run(&mut session, UpdateCommand::Download, UpdatePhase::Ready);
        assert!(staged.try_recv().is_err(), "only after another command");
        run(&mut session, INSTALL, UpdatePhase::Closing);
        let staged = staged.try_recv().unwrap();
        drop(session);
        let program = staged.install().unwrap();
        assert_eq!(std::fs::read(program).unwrap(), NEW_PROGRAM);
    }

    #[test]
    fn a_copy_that_is_no_release_never_asks_for_updates() {
        let session = session();
        let check = UpdateCommand::Check.into();
        assert_eq!(session.check(&check), Err(Refusal::NoUpdates));
        assert!(!session.updater().is_possible());
    }

    #[test]
    fn no_update_beside_the_scanner_or_a_moving_table() {
        let folder = tempfile::tempdir().unwrap();
        let (mut session, web, staged) = with_updates(folder.path());
        run(&mut session, UpdateCommand::Check, UpdatePhase::Idle);
        run(&mut session, UpdateCommand::Download, UpdatePhase::Ready);
        let requests = web.requests();
        let refused = |session: &mut Session, why| {
            let result = session.execute(INSTALL.into());
            assert!(
                matches!(result, Err(EngineError::Refused(r)) if r == why),
                "{why}"
            );
        };

        session.execute(TurntableCommand::Connect.into()).unwrap();
        wait_until(&mut session, |s, _| s.check(&turn(300.0)).is_ok());
        session.execute(turn(300.0)).unwrap();
        wait_until(&mut session, |s, _| s.table().is_moving());
        refused(&mut session, Refusal::TableMoving);
        session.execute(TurntableCommand::Stop.into()).unwrap();
        wait_until(&mut session, |s, _| !s.table().is_moving());

        session.execute(new(Source::Scanner)).unwrap();
        refused(&mut session, Refusal::ScannerInUse);
        session
            .execute(hd_turn(folder.path().join("turn")))
            .unwrap();
        refused(&mut session, Refusal::ScanRunning);
        session.execute(UpdateCommand::Cancel.into()).unwrap();
        for command in [UpdateCommand::Check, UpdateCommand::Download] {
            assert_eq!(session.check(&command.into()), Err(Refusal::ScanRunning));
        }
        assert_eq!(web.requests(), requests);
        assert!(staged.try_recv().is_err());
    }

    #[test]
    fn a_scan_stops_a_download_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let recording = Source::Recording(folder.path().join("recording"));
        for command in [new(Source::Scanner), new(recording)] {
            let (mut session, web, _staged) = with_updates(folder.path());
            run(&mut session, UpdateCommand::Check, UpdatePhase::Idle);
            web.hangs.store(true, std::sync::atomic::Ordering::Relaxed);
            session.execute(UpdateCommand::Download.into()).unwrap();
            let downloading = UpdatePhase::Downloading { done: 0 };
            assert_eq!(session.updater().phase(), downloading);
            session.execute(command).unwrap();
            assert_eq!(session.updater().phase(), UpdatePhase::Idle);
            assert!(session.updater().problem().is_some());
            // The thread ends too and leaves nothing.
            let staging = folder.path().join(".scanner-update");
            wait_until(&mut session, |_, _| {
                Arc::strong_count(&web) == 2 && !staging.exists()
            });
        }
    }

    #[test]
    fn an_unsaved_scan_is_not_lost_for_an_update() {
        let folder = tempfile::tempdir().unwrap();
        let (mut session, _, staged) = with_updates(folder.path());
        run(&mut session, UpdateCommand::Check, UpdatePhase::Idle);
        run(&mut session, UpdateCommand::Download, UpdatePhase::Ready);
        session.scan.set_unsaved(Arc::new(Cloud {
            points: Vec::new(),
            colors: None,
            markers: Vec::new(),
        }));
        assert_eq!(session.check(&INSTALL.into()), Err(Refusal::UnsavedScan));
        assert!(staged.try_recv().is_err());
        let discards = true;
        run(
            &mut session,
            UpdateCommand::Install { discards },
            UpdatePhase::Closing,
        );
        assert!(staged.try_recv().is_ok());
    }

    #[test]
    fn a_failed_update_is_told_and_can_be_tried_again() {
        let folder = tempfile::tempdir().unwrap();
        let (mut session, _, _staged) = with_updates(folder.path());
        run(&mut session, UpdateCommand::Check, UpdatePhase::Idle);
        std::fs::write(folder.path().join(".scanner-update"), "in the way").unwrap();
        run(&mut session, UpdateCommand::Download, UpdatePhase::Idle);
        assert!(session.updater().problem().is_some());
        std::fs::remove_file(folder.path().join(".scanner-update")).unwrap();
        run(&mut session, UpdateCommand::Download, UpdatePhase::Ready);
        assert!(session.updater().problem().is_none());
    }
}
