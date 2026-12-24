//! Runs one scan after the other (stories U-01 and U-09).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;

use device_api::{Button, LaserPattern, LaserSetup, Model, Scanners, Surface};
use fusion::{Cloud, PlyError};
use scanning::{CameraImages, DistanceRange, Light, Standby};

use crate::job::{Job, Message, Source};
use crate::library::free_name;
use crate::{EngineError, Notice, Wake};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Ready,
    Scanning,
    Paused,
    /// Calculating the final cloud.
    Finishing,
}

/// Needs a second press before it happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Question {
    DiscardScan,
}

impl Question {
    fn text(self) -> &'static str {
        match self {
            Self::DiscardScan => {
                "The last scan is not saved. Save it, or do the same again to discard it."
            }
        }
    }
}

struct Unsaved {
    cloud: Arc<Cloud>,
    name: String,
    /// A recording can be played again, but this scan can't be repeated.
    is_unique: bool,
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
    asked: Option<Question>,
    /// The connected scanner, as far as known.
    model: Model,
    surface: Surface,
    pattern: LaserPattern,
    brightness: u32,
    range: DistanceRange,
    notice: Option<Notice>,
}

impl Controller {
    /// `on_press` hears of the buttons on the scanner. It runs on the thread that
    /// reads the frames, so it must not wait for anything.
    pub fn new(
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
            asked: None,
            model,
            surface: Surface::Normal,
            pattern: LaserPattern::Single,
            brightness: model.brightness(Surface::Normal),
            range: DistanceRange::working(model),
            notice: None,
        }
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

    pub fn brightness(&self) -> u32 {
        self.brightness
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

    /// The laser lines for the next scan with the scanner. A recording has its
    /// own.
    pub fn pattern(&self) -> LaserPattern {
        self.pattern
    }

    /// A problem, a question or a confirmation for the user.
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub fn warn(&mut self, problem: String) {
        self.notice = Some(Notice::Problem(problem));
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

    /// Returns whether the view should be emptied for it.
    pub fn choose(&mut self, source: Source) -> bool {
        if self.phase != Phase::Ready || !self.may_discard() {
            return false;
        }
        if source != Source::Scanner {
            self.standby.close();
        }
        self.source = Some(source);
        self.job = None;
        self.forget_question();
        true
    }

    /// Opens the scanner's camera if the scanner is chosen, so that its Play
    /// button can start a scan. **The laser lights up** for a moment.
    pub fn stand_by(&mut self) {
        if self.source == Some(Source::Scanner) {
            self.recognise_scanner();
            self.standby.open(self.model);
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
            self.set_brightness(model.brightness(self.surface));
            self.set_range(DistanceRange::working(model));
        }
    }

    /// Whether the buttons on the scanner work between scans.
    pub fn is_on_standby(&self) -> bool {
        self.phase == Phase::Ready && self.standby.is_ready()
    }

    /// Tells the user when the buttons on the scanner stopped working.
    pub fn check_standby(&mut self) {
        if let Some(problem) = self.standby.take_problem()
            && self.phase == Phase::Ready
        {
            self.warn(format!(
                "The buttons on the scanner don't work now: {problem}. Press New Scan to try \
                 again, or Start to scan."
            ));
        }
    }

    /// Opens a finished scan. Returns whether it started.
    pub fn open(&mut self, path: PathBuf) -> bool {
        if self.phase != Phase::Ready || !self.may_discard() {
            return false;
        }
        self.source = None;
        self.standby.close();
        self.forget_question();
        self.job = Some(Job::open(path, self.wake.clone()));
        true
    }

    /// **Turns the laser on** if the source is the scanner. Returns whether a new
    /// scan started.
    pub fn start(&mut self) -> bool {
        if self.phase != Phase::Ready {
            return false;
        }
        let Some(source) = self.source.clone() else {
            self.warn("Press New Scan or choose a recording first".to_owned());
            return false;
        };
        if !self.may_discard() {
            return false;
        }
        // The old job must be gone before the camera opens again.
        self.job = None;
        if source == Source::Scanner {
            self.recognise_scanner();
        }
        let laser = LaserSetup {
            pattern: self.pattern,
            surface: self.surface,
            brightness: self.brightness,
        };
        self.job = Some(Job::scan(
            source,
            self.model,
            laser,
            self.range,
            self.scanners.clone(),
            self.standby.clone(),
            self.wake.clone(),
        ));
        self.phase = Phase::Scanning;
        true
    }

    pub fn pause(&mut self) {
        if let (Phase::Scanning, Some(control)) = (self.phase, self.control()) {
            control.pause();
            self.phase = Phase::Paused;
        }
    }

    pub fn resume(&mut self) {
        if let (Phase::Paused, Some(control)) = (self.phase, self.control()) {
            control.resume();
            self.phase = Phase::Scanning;
            // It may still tell about a lost scanner.
            self.forget_question();
        }
    }

    /// Ends the scan and keeps what it has so far.
    pub fn stop(&mut self) {
        let is_active = matches!(self.phase, Phase::Scanning | Phase::Paused);
        if let (true, Some(control)) = (is_active, self.control()) {
            control.stop();
            self.phase = Phase::Finishing;
        }
    }

    pub fn set_brightness(&mut self, level: u32) {
        self.brightness = level.clamp(1, self.model.brightest());
        if let Some(control) = self.control() {
            control.set_brightness(self.brightness);
        }
    }

    /// During a scan it counts for new points only.
    pub fn set_range(&mut self, range: DistanceRange) {
        self.range = range;
        if let Some(control) = self.control() {
            control.set_range(range);
        }
    }

    /// Only between scans, because the camera has to start with it.
    pub fn set_surface(&mut self, surface: Surface) {
        if self.phase == Phase::Ready {
            self.surface = surface;
            self.set_brightness(self.model.brightness(surface));
        }
    }

    /// Only between scans, like the surface.
    pub fn set_pattern(&mut self, pattern: LaserPattern) {
        if self.phase == Phase::Ready {
            self.pattern = pattern;
        }
    }

    /// What Play on the scanner does: starts, pauses or goes on. Returns whether a
    /// new scan started.
    pub fn play(&mut self) -> bool {
        match self.phase {
            Phase::Ready => return self.start(),
            Phase::Scanning => self.pause(),
            Phase::Paused => self.resume(),
            Phase::Finishing => {}
        }
        false
    }

    /// Writes the scan to a new file. Existing files are never replaced.
    pub fn save(&mut self, folder: &Path) -> Result<PathBuf, EngineError> {
        let unsaved = self.unsaved.as_ref().ok_or(EngineError::NothingToSave)?;
        let path = free_name(folder, &unsaved.name);
        let cloud = &unsaved.cloud;
        std::fs::create_dir_all(folder)
            .map_err(PlyError::from)
            .and_then(|()| fusion::write_ply(&path, &cloud.points, &cloud.markers))
            .map_err(EngineError::Save)?;
        self.unsaved = None;
        self.forget_question();
        self.notice = Some(Notice::Done(format!("Saved {}", path.display())));
        Ok(path)
    }

    /// Whether the window may close now. A running scan stops first, and then
    /// waits to be saved.
    pub fn may_close(&mut self) -> bool {
        let is_scanner = self.source == Some(Source::Scanner);
        if is_scanner && self.phase != Phase::Ready {
            if self.asked == Some(Question::DiscardScan) {
                return true;
            }
            self.stop();
            self.asked = Some(Question::DiscardScan);
            self.warn(Question::DiscardScan.text().to_owned());
            return false;
        }
        self.may_discard()
    }

    /// New camera images from the running scan.
    pub fn take_images(&self) -> Option<CameraImages> {
        self.job.as_ref()?.take_images()
    }

    /// The next news from the running job.
    pub fn next_message(&mut self) -> Option<Message> {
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
            Message::Complete { cloud, problem } => {
                // A question about closing the window is still open.
                let question = self.asked.map(|q| q.text().to_owned());
                self.notice = problem.clone().or(question).map(Notice::Problem);
                if let Some(source) = self.source.as_ref().filter(|_| !cloud.points.is_empty()) {
                    self.unsaved = Some(Unsaved {
                        cloud: cloud.clone(),
                        name: name(source),
                        is_unique: *source == Source::Scanner,
                    });
                }
            }
            Message::Failed(problem) => self.warn(problem.clone()),
        }
        self.job = None;
        self.phase = Phase::Ready;
        Some(message)
    }

    fn control(&self) -> Option<&scanning::Control> {
        self.job.as_ref()?.control()
    }

    fn may_discard(&mut self) -> bool {
        let is_unique = self.unsaved.as_ref().is_some_and(|u| u.is_unique);
        if is_unique && !self.confirm(Question::DiscardScan) {
            return false;
        }
        self.unsaved = None;
        self.notice = None;
        true
    }

    fn forget_question(&mut self) {
        self.asked = None;
        self.notice = None;
    }

    /// `true` the second time in a row that the same question comes up.
    fn confirm(&mut self, question: Question) -> bool {
        if self.asked.take() == Some(question) {
            self.notice = None;
            return true;
        }
        self.asked = Some(question);
        self.warn(question.text().to_owned());
        false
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
        Source::Recording(folder) => {
            let name = folder.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        }
    }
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
    use turntable::{Status, TurntableError};

    use super::*;
    use crate::Table;
    use crate::fake_scanner::{
        CALIBRATION, Desk, FRAME_BYTES, FakeScanner, LINE_LENGTH, OBJECT_HEIGHT, PLATE_DISTANCE,
        rectifier,
    };

    const FRAMES: u64 = 40;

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
        assert!(controller.choose(source));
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
            cloud: Arc::new(Cloud {
                points: vec![point],
                colors: None,
                markers: vec![Point3::origin()],
            }),
            name: "scan".to_owned(),
            is_unique,
        })
    }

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
    fn the_play_button_starts_pauses_and_continues() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        assert!(controller.play());
        assert_eq!(controller.phase(), Phase::Scanning);
        controller.play();
        assert_eq!(controller.phase(), Phase::Paused);
        // Longer than the recording, which must wait meanwhile.
        std::thread::sleep(Duration::from_millis(700));
        while controller.next_message().is_some() {}
        assert_eq!(controller.phase(), Phase::Paused);
        controller.play();
        assert_eq!(controller.phase(), Phase::Scanning);
        assert_eq!(finish(&mut controller), FRAMES as usize, "nothing was lost");
        assert!(controller.notice().unwrap().text().contains("markers"));
    }

    #[test]
    fn camera_images_arrive_during_a_scan() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        assert!(controller.take_images().is_none());
        assert!(controller.start());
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
        assert!(controller.start());
        assert!(!controller.start(), "it already runs");
        controller.pause();
        controller.stop();
        assert_eq!(controller.phase(), Phase::Finishing);
        assert!(!controller.play());
        assert!(finish(&mut controller) < FRAMES as usize);
    }

    #[test]
    fn the_object_type_sets_the_brightness_between_scans_only() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        controller.set_surface(Surface::Dark);
        assert_eq!(controller.brightness(), 200);
        assert!(controller.start());
        controller.set_surface(Surface::Shiny);
        controller.set_pattern(LaserPattern::Cross);
        assert_eq!(controller.pattern(), LaserPattern::Single);
        assert_eq!(controller.surface(), Surface::Dark);
        assert_eq!(controller.brightness(), 200);
        controller.stop();
        finish(&mut controller);
    }

    #[test]
    fn an_unsaved_scan_needs_a_second_press_to_be_lost() {
        let mut controller = controller(Source::Scanner);
        controller.unsaved = unsaved(true);
        assert!(!controller.may_close());
        assert!(controller.can_save(), "still there");
        assert!(controller.may_close());
        controller.unsaved = unsaved(true);
        assert!(!controller.choose(Source::Scanner));
        assert!(controller.choose(Source::Scanner));
        assert!(!controller.can_save());
        controller.unsaved = unsaved(false);
        assert!(controller.may_close(), "a recording can be played again");
    }

    /// Scans with a stand-in for the scanner.
    fn fake_scan() -> (Controller, Arc<Desk>) {
        let desk = Arc::new(Desk::default());
        let mut controller = controller(Source::Scanner);
        let scanner = FakeScanner::new(desk.clone());
        controller.job = Some(Job::scan_with(
            scanner,
            rectifier(),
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
        assert!(
            controller
                .notice()
                .unwrap()
                .text()
                .contains("the video stopped")
        );
        assert_eq!(controller.laser_light(), Light::Off);

        // Too early: the scan must survive this as well.
        controller.play();
        assert_eq!(controller.phase(), Phase::Scanning);
        assert_eq!(controller.notice(), None);
        read_until(&mut controller, |c, _| c.phase() == Phase::Paused);
        assert!(controller.notice().unwrap().text().contains("USB cable"));

        // The scanner is back, and stands somewhere else. The laser waits.
        desk.is_moved.store(true, Ordering::SeqCst);
        desk.is_unplugged.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        assert!(controller.next_message().is_none());
        assert_eq!(controller.phase(), Phase::Paused);
        assert_eq!(desk.restarts.load(Ordering::SeqCst), 0);

        controller.play();
        let more = before.tracked + 30;
        let after = read_until(&mut controller, |_, p| p.tracked >= more);
        assert_eq!(after.tracked, after.frames, "every frame was placed");
        assert_eq!(desk.restarts.load(Ordering::SeqCst), 1);
        assert!(save_and_check(controller) > 0);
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
            read_until(&mut controller, |c, _| c.notice().is_some());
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
        let points = &controller.unsaved.as_ref().unwrap().cloud.points;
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
    fn a_scan_with_the_turntable_ends_after_one_full_turn_despite_a_pause() {
        let (mut controller, _) = fake_scan();
        let mut table = Table::new(Arc::new(|| {}), |_| Ok(Box::new(Simulator::new().0)));
        // The stand-in is 100 times faster, so this takes a second.
        table.set_turn_seconds(100.0);
        table.use_or_not();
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
        table.use_or_not();
        table.scan_started(controller.source());
        follow_until(&mut controller, &mut table, &mut 0, |_, t| !t.is_scanning());
        assert_eq!(controller.phase(), Phase::Scanning);
        let notice = controller.notice().unwrap().text();
        assert!(notice.contains("without the turntable"), "{notice}");
        controller.stop();
        read_until(&mut controller, |c, _| c.phase() == Phase::Ready);
    }

    #[test]
    fn a_played_recording_never_uses_the_turntable() {
        let mut table = Table::new(Arc::new(|| {}), |_| Ok(Box::new(Simulator::new().0)));
        table.use_or_not();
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
            assert!(!controller.can_save() && controller.may_close());
        }
    }
}
