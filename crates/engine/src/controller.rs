//! Runs one scan after the other (stories U-01 and U-09).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;

use device_api::{Button, FullFieldBrightness, LaserPattern, LaserSetup, Model, Scanners, Surface};
use fusion::{Cloud, PlyError};
use recording::turn_of_result;
use scanning::{CameraImages, DistanceRange, Light, Standby};

use crate::job::{Job, Message, Source};
use crate::library::free_name;
use crate::{EngineError, Method, Refusal, ScanCommand, Wake};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Ready,
    Scanning,
    Paused,
    /// Calculating the final cloud.
    Finishing,
}

struct Unsaved {
    points: Points,
    name: String,
    /// A recording can be played again and a turn in HD has its own folder, but
    /// this scan can't be repeated.
    is_unique: bool,
}

enum Points {
    Calculated(Arc<Cloud>),
    /// They are saved as an exact copy, so their colours stay.
    InFile(PathBuf),
}

pub struct Controller {
    scanners: Arc<dyn Scanners>,
    wake: Wake,
    source: Option<Source>,
    phase: Phase,
    job: Option<Job>,
    /// Has the scanner between scans. The job must be dropped before it.
    standby: Arc<Standby>,
    unsaved: Option<Unsaved>,
    /// The result of a turn in HD that is being opened.
    opening_turn: Option<Unsaved>,
    /// The connected scanner, as far as known.
    model: Model,
    surface: Surface,
    method: Method,
    laser_brightness: u32,
    hd_brightness: FullFieldBrightness,
    range: DistanceRange,
    warnings: VecDeque<String>,
}

impl Controller {
    /// `on_press` hears of the buttons on the scanner. It runs on the thread that
    /// reads the frames, so it must not wait for anything.
    pub(crate) fn new(
        wake: Wake,
        scanners: Arc<dyn Scanners>,
        on_press: impl Fn(Button) + Send + Sync + 'static,
    ) -> Self {
        let model = scanners.default_model();
        let standby = Standby::new(scanners.clone(), on_press);
        Self {
            scanners,
            wake,
            source: None,
            phase: Phase::Ready,
            job: None,
            standby: Arc::new(standby),
            unsaved: None,
            opening_turn: None,
            model,
            surface: Surface::Normal,
            method: Method::Laser(LaserPattern::Single),
            laser_brightness: model.brightness(Surface::Normal),
            hd_brightness: hd_brightness(model, Surface::Normal),
            range: DistanceRange::working(model),
            warnings: VecDeque::new(),
        }
    }

    /// Has the scanner between scans.
    pub(crate) fn standby(&self) -> Arc<Standby> {
        self.standby.clone()
    }

    pub(crate) fn scanners(&self) -> Arc<dyn Scanners> {
        self.scanners.clone()
    }

    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn is_loading(&self) -> bool {
        self.job.is_some()
    }

    /// Of the chosen method.
    pub fn brightness(&self) -> u32 {
        match self.method {
            Method::Laser(_) => self.laser_brightness,
            Method::HdTurn => self.hd_brightness.step().into(),
        }
    }

    /// The highest brightness of the chosen method. The lowest is always 1.
    pub fn brightest(&self) -> u32 {
        match self.method {
            Method::Laser(_) => self.model.brightest(),
            Method::HdTurn => FullFieldBrightness::BRIGHTEST.step().into(),
        }
    }

    /// For a turn in HD.
    pub fn hd_brightness(&self) -> FullFieldBrightness {
        self.hd_brightness
    }

    pub fn model(&self) -> Model {
        self.model
    }

    /// Which distances are added to the scan.
    pub fn range(&self) -> DistanceRange {
        self.range
    }

    pub fn surface(&self) -> Surface {
        self.surface
    }

    /// For scans with the scanner. A recording has its own laser lines.
    pub fn method(&self) -> Method {
        self.method
    }

    /// For the user, as soon as the program asks for news.
    pub(crate) fn warn(&mut self, problem: String) {
        self.warnings.push_back(problem);
    }

    pub(crate) fn next_warning(&mut self) -> Option<String> {
        self.warnings.pop_front()
    }

    /// Stays [`Light::On`] until the laser was really switched off.
    pub fn laser_light(&self) -> Light {
        match self.control() {
            Some(control) if self.source == Some(Source::Scanner) => control.light(),
            _ => self.standby.light(),
        }
    }

    pub fn can_save(&self) -> bool {
        self.phase == Phase::Ready && self.unsaved.is_some()
    }

    /// Whether a scan would be lost that can't be repeated.
    pub fn has_unique_scan(&self) -> bool {
        self.unsaved.as_ref().is_some_and(|u| u.is_unique)
    }

    pub(crate) fn check(&self, command: &ScanCommand) -> Result<(), Refusal> {
        let is_ready = self.phase == Phase::Ready;
        let require = |is_met: bool, refusal| if is_met { Ok(()) } else { Err(refusal) };
        match command {
            ScanCommand::New { discards, .. } | ScanCommand::Open { discards, .. } => {
                require(is_ready, Refusal::ScanRunning)?;
                require(*discards || !self.has_unique_scan(), Refusal::UnsavedScan)
            }
            ScanCommand::Start { discards } => {
                require(is_ready, Refusal::ScanRunning)?;
                require(self.source.is_some(), Refusal::NothingChosen)?;
                let is_hd = self.source == Some(Source::Scanner) && self.method == Method::HdTurn;
                require(!is_hd, Refusal::HdChosen)?;
                require(*discards || !self.has_unique_scan(), Refusal::UnsavedScan)
            }
            ScanCommand::HdTurn(_)
            | ScanCommand::JoinShots { .. }
            | ScanCommand::JoinRecording(_) => require(is_ready, Refusal::ScanRunning),
            ScanCommand::Pause => require(self.phase == Phase::Scanning, Refusal::NotScanning),
            ScanCommand::Resume => require(self.phase == Phase::Paused, Refusal::NotPaused),
            ScanCommand::Save { .. } => require(self.can_save(), Refusal::NothingToSave),
            ScanCommand::SetMethod(Method::HdTurn) => require(is_ready, Refusal::ScanRunning),
            ScanCommand::SetMethod(Method::Laser(_)) | ScanCommand::SetSurface(_) => {
                let is_recorded = matches!(self.source, Some(Source::Recording(_)));
                require(is_ready || !is_recorded, Refusal::Recorded)
            }
            ScanCommand::Stop | ScanCommand::SetBrightness(_) | ScanCommand::SetRange(_) => Ok(()),
        }
    }

    /// Only after [`Self::check`]. Saving has a result, see [`Self::save`], and
    /// joining is up to the session.
    pub(crate) fn execute(&mut self, command: ScanCommand) {
        match command {
            ScanCommand::New { source, .. } => {
                self.choose(source);
                self.stand_by();
            }
            ScanCommand::Start { .. } => self.start(),
            ScanCommand::Pause => self.pause(),
            ScanCommand::Resume => self.resume(),
            ScanCommand::Stop => self.stop(),
            ScanCommand::Save { .. }
            | ScanCommand::HdTurn(_)
            | ScanCommand::JoinShots { .. }
            | ScanCommand::JoinRecording(_) => {}
            ScanCommand::Open { path, .. } => self.open(path),
            ScanCommand::SetMethod(method) => {
                self.method = method;
                self.change_laser();
            }
            ScanCommand::SetSurface(surface) => {
                self.surface = surface;
                self.suit_surface();
            }
            ScanCommand::SetBrightness(level) => self.set_brightness(level),
            ScanCommand::SetRange(range) => self.set_range(range),
        }
    }

    fn choose(&mut self, source: Source) {
        if source != Source::Scanner {
            self.standby.close();
        }
        self.unsaved = None;
        self.opening_turn = None;
        self.source = Some(source);
        self.job = None;
    }

    /// Opens the scanner's camera if the scanner is chosen, so that its Play
    /// button can start a scan. **The laser lights up** for a moment. Not for a
    /// turn in HD, which needs the camera in another video mode.
    fn stand_by(&mut self) {
        if self.source == Some(Source::Scanner) {
            self.recognise_scanner();
            if self.method != Method::HdTurn {
                self.standby.open(self.model);
            }
        }
    }

    /// Changes to the model of the connected scanner. Sends it no command.
    fn recognise_scanner(&mut self) {
        // One on standby is known already. If there is none, connecting to it
        // tells the user.
        if !self.standby.is_ready()
            && let Ok(model) = self.scanners.connected_model()
            && model.id() != self.model.id()
        {
            self.model = model;
            self.suit_surface();
            self.set_range(DistanceRange::working(model));
        }
    }

    /// Whether the buttons on the scanner work between scans.
    pub fn is_on_standby(&self) -> bool {
        self.phase == Phase::Ready && self.standby.is_ready()
    }

    /// Tells the user when the buttons on the scanner stopped working.
    pub(crate) fn check_standby(&mut self) {
        if let Some(problem) = self.standby.take_problem()
            && self.phase == Phase::Ready
        {
            self.warn(format!(
                "The buttons on the scanner don't work now: {problem}. Press New Scan to try \
                 again, or Start to scan."
            ));
        }
    }

    /// Opens a finished scan.
    fn open(&mut self, path: PathBuf) {
        self.unsaved = None;
        self.source = None;
        self.standby.close();
        self.opening_turn = turn_of_result(&path).map(|turn| Unsaved {
            name: file_name(turn),
            points: Points::InFile(path.clone()),
            is_unique: false,
        });
        self.job = Some(Job::open(path, self.wake.clone()));
    }

    /// **Turns the laser on** if the source is the scanner.
    fn start(&mut self) {
        let Some(source) = self.source.clone() else {
            return;
        };
        self.unsaved = None;
        // The old job must be gone before the camera opens again.
        self.job = None;
        if source == Source::Scanner {
            self.recognise_scanner();
        }
        self.job = Some(Job::scan(
            source,
            self.model,
            self.laser(),
            self.range,
            self.scanners.clone(),
            self.standby.clone(),
            self.wake.clone(),
        ));
        self.phase = Phase::Scanning;
    }

    pub(crate) fn pause(&mut self) {
        if let (Phase::Scanning, Some(control)) = (self.phase, self.control()) {
            control.pause();
            self.phase = Phase::Paused;
        }
    }

    pub(crate) fn resume(&mut self) {
        if let (Phase::Paused, Some(control)) = (self.phase, self.control()) {
            control.resume();
            self.phase = Phase::Scanning;
        }
    }

    /// Ends the scan and keeps what it has so far.
    pub(crate) fn stop(&mut self) {
        let is_active = matches!(self.phase, Phase::Scanning | Phase::Paused);
        if let (true, Some(control)) = (is_active, self.control()) {
            control.stop();
            self.phase = Phase::Finishing;
        }
    }

    /// The usual brightness for the surface, with every method.
    fn suit_surface(&mut self) {
        self.laser_brightness = self.model.brightness(self.surface);
        self.hd_brightness = hd_brightness(self.model, self.surface);
        self.change_laser();
    }

    fn set_brightness(&mut self, level: u32) {
        let level = level.clamp(1, self.brightest());
        match self.method {
            Method::Laser(_) => self.laser_brightness = level,
            Method::HdTurn => {
                let step = u8::try_from(level).ok().and_then(FullFieldBrightness::new);
                self.hd_brightness = step.unwrap_or(self.hd_brightness);
            }
        }
        self.change_laser();
    }

    fn laser(&self) -> LaserSetup {
        let pattern = match self.method {
            Method::Laser(pattern) => pattern,
            // Only a recording can start now, and it has its own lines.
            Method::HdTurn => LaserPattern::Single,
        };
        LaserSetup {
            pattern,
            surface: self.surface,
            brightness: self.laser_brightness,
        }
    }

    /// Also in the middle of a scan, because one object can have several
    /// materials (story D-10).
    fn change_laser(&self) {
        if let Some(control) = self.control() {
            control.set_laser(self.laser());
        }
    }

    /// During a scan it counts for new points only.
    fn set_range(&mut self, range: DistanceRange) {
        self.range = range;
        if let Some(control) = self.control() {
            control.set_range(range);
        }
    }

    /// Writes the scan to a new file. Existing files are never replaced.
    pub(crate) fn save(&mut self, folder: &Path) -> Result<PathBuf, EngineError> {
        let unsaved = self.unsaved.as_ref().ok_or(Refusal::NothingToSave)?;
        let path = free_name(folder, &unsaved.name);
        let write = |()| match &unsaved.points {
            Points::Calculated(cloud) => fusion::write_ply(&path, &cloud.points, &cloud.markers),
            Points::InFile(file) => Ok(std::fs::copy(file, &path).map(|_| ())?),
        };
        std::fs::create_dir_all(folder)
            .map_err(PlyError::from)
            .and_then(write)
            .map_err(EngineError::Save)?;
        self.unsaved = None;
        Ok(path)
    }

    /// New camera images from the running scan.
    pub(crate) fn take_images(&self) -> Option<CameraImages> {
        self.job.as_ref()?.take_images()
    }

    /// The next news from the running job.
    pub(crate) fn next_message(&mut self) -> Option<Message> {
        let message = match self.job.as_ref()?.messages.try_recv() {
            Ok(message) => message,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Message::Failed("The calculations stopped early".to_owned())
            }
        };
        match &message {
            Message::Growing(_) => return Some(message),
            Message::Lost(problem) => {
                // Not when the user ended the scan or continued meanwhile.
                if self.control().is_some_and(scanning::Control::is_paused) {
                    self.phase = Phase::Paused;
                    self.warn(lost_text(problem));
                }
                return Some(message);
            }
            Message::Complete { cloud, .. } => {
                let turn = self.opening_turn.take();
                let scan = self.source.as_ref().map(|source| Unsaved {
                    points: Points::Calculated(cloud.clone()),
                    name: name(source),
                    is_unique: *source == Source::Scanner,
                });
                if !cloud.points.is_empty() {
                    self.unsaved = turn.or(scan);
                }
            }
            Message::Failed(problem) => self.warn(problem.clone()),
        }
        self.job = None;
        self.phase = Phase::Ready;
        Some(message)
    }

    #[cfg(test)]
    pub(crate) fn set_unsaved(&mut self, cloud: Arc<Cloud>) {
        self.unsaved = Some(Unsaved {
            points: Points::Calculated(cloud),
            name: "scan".to_owned(),
            is_unique: true,
        });
    }

    fn control(&self) -> Option<&scanning::Control> {
        self.job.as_ref()?.control()
    }
}

/// The app can't see whether the laser went off when the scanner doesn't answer.
fn lost_text(problem: &str) -> String {
    format!(
        "Scan paused ({problem}). Everything scanned so far is kept. If the laser is still on, \
         unplug the scanner. To go on, check the cable and press Resume: the laser turns on \
         again. To keep only this, press Stop, then Save."
    )
}

fn name(source: &Source) -> String {
    match source {
        Source::Scanner => "scan".to_owned(),
        Source::Recording(folder) => file_name(folder),
    }
}

/// A scanner without HD never uses it.
fn hd_brightness(model: Model, surface: Surface) -> FullFieldBrightness {
    let full_field = model.full_field();
    full_field.map_or(FullFieldBrightness::DARKEST, |f| f.brightness(surface))
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use device_api::other_scanner::{NoScanners, OtherScanner};
    use device_api::{CalibrationFiles, RawFrame};
    use fusion::CloudPoint;
    use nalgebra::Point3;
    use recording::SessionWriter;
    use scanning::{Progress, Target};
    use turntable::simulator::Simulator;
    use turntable::{Status, TurnSpeed, TurntableError};

    use super::*;
    use crate::fake_scanner::{
        CALIBRATION, Desk, FRAME_BYTES, FakeScanner, LINE_LENGTH, OBJECT_HEIGHT, PLATE_DISTANCE,
        rectifier,
    };
    use crate::{Table, TurntableCommand};

    const FRAMES: u64 = 40;

    #[test]
    fn the_result_of_a_turn_in_hd_is_saved_with_its_colours() {
        let place = tempfile::tempdir().unwrap();
        let turn = place.path().join("hd-1");
        std::fs::create_dir(&turn).unwrap();
        let result = turn.join("scan.ply");
        let point = fusion::ColoredPoint {
            position: Point3::new(1.0, 2.0, 3.0),
            color: [10, 20, 30],
            to_scanner: nalgebra::Vector3::z(),
        };
        fusion::write_colored_ply(&result, &[point], &[]).unwrap();
        let mut controller = new_controller();
        let open = |controller: &mut Controller| {
            controller.open(result.clone());
            read_until(controller, |c, _| !c.is_loading());
        };
        open(&mut controller);
        assert!(!controller.can_save(), "a file like any other");

        std::fs::write(turn.join("00-shot.bin"), []).unwrap();
        open(&mut controller);
        assert!(controller.can_save() && !controller.has_unique_scan());
        let scans = place.path().join("scans");
        let saved = controller.save(&scans).unwrap();
        assert_eq!(saved, scans.join("hd-1.ply"));
        let colors = fusion::read_ply(&saved).unwrap().colors;
        assert_eq!(colors, Some(vec![[10, 20, 30]]));
        assert!(!controller.can_save());
    }

    /// Dark frames, so that it takes time but gives no points.
    fn recording(folder: &Path) -> PathBuf {
        let folder = folder.join("dark");
        let files = CalibrationFiles::from_iter([
            ("cameras.txt", CALIBRATION.to_vec()),
            ("lines.txt", Vec::new()),
        ]);
        let mut writer =
            SessionWriter::create(&folder, &OtherScanner, Vec::new(), None, &files).unwrap();
        for number in 0..FRAMES {
            let frame = RawFrame {
                number,
                time: Duration::from_millis(number * 11),
                data: vec![0; FRAME_BYTES],
            };
            writer.write(&frame).unwrap();
        }
        writer.finish().unwrap();
        folder
    }

    fn new_controller() -> Controller {
        Controller::new(Arc::new(|| {}), Arc::new(NoScanners), |_| {})
    }

    fn controller(source: Source) -> Controller {
        let mut controller = new_controller();
        controller.choose(source);
        controller
    }

    fn unsaved(is_unique: bool) -> Option<Unsaved> {
        let point = CloudPoint {
            position: Point3::new(1.0, 2.0, 3.0),
            frame: 4,
            distance: 250.0,
            to_scanner: nalgebra::Vector3::z(),
        };
        Some(Unsaved {
            points: Points::Calculated(Arc::new(Cloud {
                points: vec![point],
                colors: None,
                markers: vec![Point3::origin()],
            })),
            name: "scan".to_owned(),
            is_unique,
        })
    }

    fn is_possible(controller: &Controller, command: ScanCommand) -> bool {
        controller.check(&command).is_ok()
    }

    const START: ScanCommand = ScanCommand::Start { discards: false };

    /// Reads messages until the job ends, and returns the last frame count.
    fn finish(controller: &mut Controller) -> usize {
        let start = Instant::now();
        let mut frames = 0;
        while controller.phase() != Phase::Ready {
            assert!(start.elapsed() < Duration::from_secs(20), "it never ends");
            if let Some(Message::Growing(update)) = controller.next_message() {
                frames = update.progress.frames + update.progress.dropped;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        frames
    }

    #[test]
    fn a_recording_starts_pauses_and_continues() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        assert!(is_possible(&controller, START));
        controller.start();
        assert_eq!(controller.phase(), Phase::Scanning);
        controller.pause();
        assert_eq!(controller.phase(), Phase::Paused);
        // Longer than the recording, which must wait meanwhile.
        std::thread::sleep(Duration::from_millis(700));
        while controller.next_message().is_some() {}
        assert_eq!(controller.phase(), Phase::Paused);
        controller.resume();
        assert_eq!(controller.phase(), Phase::Scanning);
        let frames = finish(&mut controller);
        assert_eq!(frames, FRAMES as usize, "nothing was lost");
        assert!(controller.next_warning().unwrap().contains("markers"));
    }

    #[test]
    fn camera_images_arrive_during_a_scan() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        assert!(controller.take_images().is_none());
        controller.start();
        let start = Instant::now();
        let images = loop {
            assert!(start.elapsed() < Duration::from_secs(20), "no image came");
            if let Some(images) = controller.take_images() {
                break images;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(images.left.markers.is_empty() && images.right.lines.is_empty());
        controller.stop();
        finish(&mut controller);
    }

    #[test]
    fn stopping_works_during_a_pause_and_ends_early() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        controller.start();
        assert_eq!(controller.check(&START), Err(Refusal::ScanRunning));
        controller.pause();
        controller.stop();
        assert_eq!(controller.phase(), Phase::Finishing);
        assert!(!is_possible(&controller, ScanCommand::Resume));
        assert!(finish(&mut controller) < FRAMES as usize);
    }

    #[test]
    fn the_object_type_sets_the_brightness_but_not_of_a_recording() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        controller.execute(ScanCommand::SetSurface(Surface::Dark));
        assert_eq!(controller.brightness(), 200);
        controller.start();
        for command in [
            ScanCommand::SetSurface(Surface::Shiny),
            ScanCommand::SetMethod(Method::Laser(LaserPattern::Cross)),
        ] {
            assert_eq!(controller.check(&command), Err(Refusal::Recorded));
        }
        assert!(is_possible(&controller, ScanCommand::SetBrightness(9)));
        controller.stop();
        finish(&mut controller);
    }

    #[test]
    fn an_unsaved_scan_is_only_lost_on_purpose() {
        let open = |discards| ScanCommand::Open {
            path: PathBuf::from("other.ply"),
            discards,
        };
        let new = |discards| ScanCommand::New {
            source: Source::Recording(PathBuf::from("other")),
            discards,
        };
        let start = |discards| ScanCommand::Start { discards };
        let mut controller = controller(Source::Scanner);
        for command in [&open as &dyn Fn(bool) -> ScanCommand, &new, &start] {
            controller.unsaved = unsaved(true);
            let refused = controller.check(&command(false));
            assert_eq!(refused, Err(Refusal::UnsavedScan));
            assert!(controller.can_save(), "still there");
            assert_eq!(controller.check(&command(true)), Ok(()));
            // A recording can be played again.
            controller.unsaved = unsaved(false);
            assert_eq!(controller.check(&command(false)), Ok(()));
        }
        controller.execute(new(true));
        assert!(!controller.can_save() && !controller.has_unique_scan());
    }

    /// Scans with a stand-in for the scanner.
    fn fake_scan() -> (Controller, Arc<Desk>) {
        let desk = Arc::new(Desk::default());
        let mut controller = controller(Source::Scanner);
        let scanner = FakeScanner::new(desk.clone());
        controller.job = Some(Job::scan_with(
            scanner,
            rectifier(),
            controller.laser(),
            controller.range(),
            Arc::new(|| {}),
        ));
        controller.phase = Phase::Scanning;
        (controller, desk)
    }

    /// Reads messages until `is_done`, and returns the newest progress.
    fn read_until(
        controller: &mut Controller,
        is_done: impl Fn(&Controller, &Progress) -> bool,
    ) -> Progress {
        let start = Instant::now();
        let mut progress = Progress::default();
        while !is_done(controller, &progress) {
            assert!(start.elapsed() < Duration::from_secs(60), "{progress:?}");
            match controller.next_message() {
                Some(Message::Growing(update)) => progress = update.progress,
                Some(Message::Failed(problem)) => panic!("{problem}"),
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        progress
    }

    /// Stops and saves, then checks that the file shows one sharp line.
    fn save_and_check(mut controller: Controller) -> usize {
        controller.stop();
        read_until(&mut controller, |c, _| c.phase() == Phase::Ready);
        assert!(controller.can_save() && controller.laser_light() == Light::Off);
        let folder = tempfile::tempdir().unwrap();
        let points = fusion::read_ply(&controller.save(folder.path()).unwrap())
            .unwrap()
            .points;
        let places: Vec<Point3<f64>> = points.iter().map(|p| p.position.cast()).collect();
        // The cloud can be turned any way on the plate, so its ends show how
        // the line runs. A wrong place after a move would widen it.
        let farthest = |from: Point3<f64>| {
            let distance = |p: &&Point3<f64>| (*p - from).norm();
            *places
                .iter()
                .max_by(|a, b| distance(a).total_cmp(&distance(b)))
                .unwrap()
        };
        let start = farthest(places[0]);
        let line = farthest(start) - start;
        assert!((line.norm() - LINE_LENGTH).abs() < 1.0, "{line}");
        for place in &places {
            let beside = line.normalize().cross(&(place - start)).norm();
            assert!(beside < 0.3, "{beside} mm beside the line");
            assert!((place.z - OBJECT_HEIGHT).abs() < 0.5, "{place}");
        }
        points.len()
    }

    #[test]
    fn a_scan_goes_on_in_the_same_place_after_a_loss() {
        let (mut controller, desk) = fake_scan();
        let before = read_until(&mut controller, |_, p| p.tracked >= 10);
        desk.is_unplugged.store(true, Ordering::SeqCst);
        read_until(&mut controller, |c, _| c.phase() == Phase::Paused);
        let warning = controller.next_warning().unwrap();
        assert!(warning.contains("the video stopped"), "{warning}");
        assert_eq!(controller.laser_light(), Light::Off);

        // Too early: the scan must survive this as well.
        controller.resume();
        assert_eq!(controller.phase(), Phase::Scanning);
        assert_eq!(controller.next_warning(), None);
        read_until(&mut controller, |c, _| c.phase() == Phase::Paused);
        assert!(controller.next_warning().unwrap().contains("USB cable"));

        // The scanner is back, and stands somewhere else. The laser waits.
        desk.is_moved.store(true, Ordering::SeqCst);
        desk.is_unplugged.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        assert!(controller.next_message().is_none());
        assert_eq!(controller.phase(), Phase::Paused);
        assert_eq!(desk.restarts.load(Ordering::SeqCst), 0);

        controller.resume();
        let more = before.tracked + 30;
        let after = read_until(&mut controller, |_, p| p.tracked >= more);
        assert_eq!(after.tracked, after.frames, "every frame was placed");
        assert_eq!(desk.restarts.load(Ordering::SeqCst), 1);
        assert!(save_and_check(controller) > 0);
    }

    #[test]
    fn the_laser_mode_changes_during_a_scan() {
        let (mut controller, desk) = fake_scan();
        read_until(&mut controller, |_, p| p.tracked >= 10);
        for (command, pattern, brightness) in [
            (
                ScanCommand::SetSurface(Surface::Dark),
                LaserPattern::Single,
                200,
            ),
            (
                ScanCommand::SetMethod(Method::Laser(LaserPattern::Cross)),
                LaserPattern::Cross,
                200,
            ),
        ] {
            assert_eq!(controller.check(&command), Ok(()));
            controller.execute(command);
            let expected = LaserSetup {
                pattern,
                surface: Surface::Dark,
                brightness,
            };
            read_until(&mut controller, |_, _| {
                *desk.laser.lock().unwrap() == Some(expected)
            });
            assert_eq!(controller.phase(), Phase::Scanning);
        }
        assert!(save_and_check(controller) > 0, "all in one cloud");
    }

    #[test]
    fn a_scan_can_be_saved_after_a_loss_without_going_on() {
        for is_paused_first in [false, true] {
            let (mut controller, desk) = fake_scan();
            read_until(&mut controller, |_, p| p.tracked >= 10);
            if is_paused_first {
                controller.pause();
                read_until(&mut controller, |c, _| c.laser_light() == Light::Off);
            }
            desk.is_unplugged.store(true, Ordering::SeqCst);
            read_until(&mut controller, |c, _| !c.warnings.is_empty());
            assert_eq!(controller.phase(), Phase::Paused);
            assert!(save_and_check(controller) > 0);
            assert_eq!(desk.restarts.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn the_distance_filter_leaves_out_points_but_not_markers() {
        let (mut controller, _) = fake_scan();
        let seen = read_until(&mut controller, |_, p| p.tracked >= 10);
        let distance = seen.distance.unwrap();
        assert_eq!(distance.target, Target::Object);
        let expected = PLATE_DISTANCE - OBJECT_HEIGHT;
        assert!(
            (distance.millimetres - expected).abs() < 1.0,
            "{distance:?}"
        );
        assert_eq!(seen.left_out, 0.0);

        controller.set_range(DistanceRange::new(200.0, expected - 10.0));
        let filtered = read_until(&mut controller, |_, p| p.left_out == 1.0);
        let more = filtered.tracked + 30;
        let after = read_until(&mut controller, |_, p| p.tracked >= more);
        assert_eq!(after.tracked, after.frames, "tracking goes on");
        assert!(after.distance.is_some(), "the gauge still works");

        // Everything seen since the change is missing, and only that.
        controller.stop();
        read_until(&mut controller, |c, _| c.phase() == Phase::Ready);
        let Points::Calculated(cloud) = &controller.unsaved.as_ref().unwrap().points else {
            panic!("it was scanned");
        };
        let points = &cloud.points;
        let newest = points.iter().map(|p| p.frame).max().unwrap() as usize;
        assert!(newest >= 9 && newest < filtered.frames, "{newest}");
    }

    /// Follows a scan with the table until `is_done`.
    fn follow_until(
        controller: &mut Controller,
        table: &mut Table,
        tracked: &mut usize,
        is_done: impl Fn(&Controller, &Table) -> bool,
    ) {
        let start = Instant::now();
        while !is_done(controller, table) {
            assert!(start.elapsed() < Duration::from_secs(60), "it never ends");
            match controller.next_message() {
                Some(Message::Growing(update)) => *tracked = update.progress.tracked,
                Some(Message::Failed(problem)) => panic!("{problem}"),
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
            table.follow_scan(controller, *tracked);
        }
    }

    #[test]
    fn the_table_goes_back_when_the_laser_mode_changes() {
        let (mut controller, desk) = fake_scan();
        let (simulator, switches) = Simulator::new();
        static LINK: std::sync::Mutex<Option<Simulator>> = std::sync::Mutex::new(None);
        *LINK.lock().unwrap() = Some(simulator);
        let mut table = Table::new(Arc::new(|| {}), |_| {
            let link = LINK.lock().unwrap().take();
            Ok(Box::new(link.ok_or(TurntableError::NotFound)?))
        });
        table.execute(TurntableCommand::SetTurnSpeed(
            TurnSpeed::new(100.0).unwrap(),
        ));
        table.execute(TurntableCommand::Use(true));
        table.scan_started(controller.source());
        let mut tracked = 0;
        follow_until(&mut controller, &mut table, &mut tracked, |_, t| {
            t.is_moving()
        });
        let dark = ScanCommand::SetSurface(Surface::Dark);
        table.execute_for_scan(&mut controller, dark, tracked);
        assert_eq!(controller.phase(), Phase::Scanning, "goes on by itself");
        follow_until(&mut controller, &mut table, &mut tracked, |c, _| {
            c.phase() == Phase::Ready
        });
        assert_eq!(desk.laser.lock().unwrap().unwrap().surface, Surface::Dark);
        let sent = switches.sent();
        let turns: Vec<_> = sent.iter().filter(|m| m.contains("TURNANGLE=")).collect();
        assert_eq!(turns.len(), 3, "on, back and the rest: {sent:?}");
        assert!(turns[1].contains("TURNANGLE=-"), "{turns:?}");
    }

    #[test]
    fn a_scan_with_the_turntable_ends_after_one_full_turn_despite_a_pause() {
        let (mut controller, _) = fake_scan();
        let mut table = Table::new(Arc::new(|| {}), |_| Ok(Box::new(Simulator::new().0)));
        // The stand-in is 100 times faster, so this takes a second.
        table.execute(TurntableCommand::SetTurnSpeed(
            TurnSpeed::new(100.0).unwrap(),
        ));
        table.execute(TurntableCommand::Use(true));
        table.scan_started(controller.source());
        let mut tracked = 0;
        follow_until(&mut controller, &mut table, &mut tracked, |_, t| {
            t.is_moving()
        });
        assert!(tracked > 0, "it turned before the position was known");
        controller.pause();
        follow_until(&mut controller, &mut table, &mut tracked, |_, t| {
            !t.is_moving()
        });
        assert_eq!(controller.phase(), Phase::Paused);
        assert!(table.is_scanning());

        controller.resume();
        follow_until(&mut controller, &mut table, &mut tracked, |c, _| {
            c.phase() == Phase::Ready
        });
        assert!(controller.can_save() && !table.is_moving() && !table.is_scanning());
        let Some(Status::Connected(state)) = table.status() else {
            panic!("not connected");
        };
        // One turn in all, so it is back where it began.
        let angle = state.turn_angle.rem_euclid(360.0);
        assert!(angle.min(360.0 - angle) < 0.5, "{angle}");
    }

    #[test]
    fn a_scan_goes_on_when_the_turntable_is_missing() {
        let (mut controller, _) = fake_scan();
        let mut table = Table::new(Arc::new(|| {}), |_| Err(TurntableError::NotFound));
        table.execute(TurntableCommand::Use(true));
        table.scan_started(controller.source());
        follow_until(&mut controller, &mut table, &mut 0, |_, t| !t.is_scanning());
        assert_eq!(controller.phase(), Phase::Scanning);
        let warning = controller.next_warning().unwrap();
        assert!(warning.contains("without the turntable"), "{warning}");
        read_until(&mut controller, |_, p| p.tracked >= 10);
        controller.stop();
        read_until(&mut controller, |c, _| c.phase() == Phase::Ready);
    }

    #[test]
    fn a_played_recording_never_uses_the_turntable() {
        let mut table = Table::new(Arc::new(|| {}), |_| Ok(Box::new(Simulator::new().0)));
        table.execute(TurntableCommand::Use(true));
        table.scan_started(Some(&Source::Recording(PathBuf::from("recording"))));
        assert!(!table.is_scanning());
        table.scan_started(Some(&Source::Scanner));
        assert!(table.is_scanning());
    }

    #[test]
    fn saving_never_replaces_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = new_controller();
        assert!(controller.save(folder.path()).is_err());
        for name in ["scan.ply", "scan-2.ply"] {
            controller.unsaved = unsaved(true);
            let path = controller.save(folder.path()).unwrap();
            assert_eq!(path, folder.path().join(name));
            assert_eq!(fusion::read_ply(&path).unwrap().points.len(), 1);
            assert!(!controller.can_save() && !controller.has_unique_scan());
        }
    }
}
