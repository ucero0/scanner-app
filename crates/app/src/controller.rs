//! Decides what every button does (stories U-01 and U-09). It draws nothing,
//! so it can be tested without a window.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;

use anyhow::{Context, Result};
use device::{LaserPattern, LaserSetup, Surface};
use eframe::egui;
use fusion::CloudPoint;
use scanning::{CameraImages, Choice, DistanceRange};

use crate::buttons::{Button, Dial};
use crate::library::{Kind, free_name, scan_file};
use crate::loading::{Clouds, Job, Message, Source};

/// Laser brightness goes from 1 to this, as in Revo Scan.
pub const BRIGHTEST: u32 = 255;
/// How much one press of + or - changes it.
const BRIGHTNESS_STEP: i32 = 15;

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
    LaserOn,
    DiscardScan,
}

impl Question {
    fn text(self) -> &'static str {
        match self {
            Self::LaserOn => {
                "The laser will turn on. Point the scanner away from eyes, then press Start again."
            }
            Self::DiscardScan => {
                "The last scan is not saved. Save it, or do the same again to discard it."
            }
        }
    }
}

/// The last scan. Both choices of points can be saved.
struct Finished {
    clouds: Clouds,
    name: String,
    /// A recording can be played again, but this scan can't be repeated.
    is_unique: bool,
    saved: Vec<Choice>,
}

pub struct Controller {
    context: egui::Context,
    source: Option<Source>,
    phase: Phase,
    job: Option<Job>,
    finished: Option<Finished>,
    choice: Choice,
    asked: Option<Question>,
    is_laser_accepted: bool,
    dial: Dial,
    surface: Surface,
    pattern: LaserPattern,
    brightness: u32,
    range: DistanceRange,
    notice: Option<String>,
}

impl Controller {
    pub fn new(context: egui::Context) -> Self {
        Self {
            context,
            source: None,
            phase: Phase::Ready,
            job: None,
            finished: None,
            choice: Choice::default(),
            asked: None,
            is_laser_accepted: false,
            dial: Dial::Zoom,
            surface: Surface::Normal,
            pattern: LaserPattern::Single,
            brightness: Surface::Normal.brightness(),
            range: DistanceRange::default(),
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

    pub fn dial(&self) -> Dial {
        self.dial
    }

    pub fn brightness(&self) -> u32 {
        self.brightness
    }

    /// Which points of a finished scan are shown and saved.
    pub fn choice(&self) -> Choice {
        self.choice
    }

    /// Returns the points to show instead, if a scan is finished.
    pub fn set_choice(&mut self, choice: Choice) -> Option<Arc<Vec<CloudPoint>>> {
        self.choice = choice;
        let finished = self.finished.as_ref()?;
        Some(finished.clouds.get(choice).clone())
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
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn notify(&mut self, notice: String) {
        self.notice = Some(notice);
    }

    /// Stays `true` until the camera has really closed.
    pub fn is_laser_on(&self) -> bool {
        let is_on = self.control().is_some_and(scanning::Control::is_source_on);
        is_on && self.source == Some(Source::Scanner)
    }

    pub fn can_save(&self) -> bool {
        let finished = self.finished.as_ref();
        let is_new = finished.is_some_and(|f| !f.saved.contains(&self.choice));
        self.phase == Phase::Ready && is_new
    }

    /// Returns whether the view should be emptied for it.
    pub fn choose(&mut self, source: Source) -> bool {
        if self.phase != Phase::Ready || !self.may_discard() {
            return false;
        }
        self.source = Some(source);
        self.job = None;
        self.forget_question();
        true
    }

    /// Opens a finished scan. Returns whether it started.
    pub fn open(&mut self, path: PathBuf) -> bool {
        if self.phase != Phase::Ready || !self.may_discard() {
            return false;
        }
        self.source = None;
        self.forget_question();
        self.job = Some(Job::open(path, self.context.clone()));
        true
    }

    /// Returns whether a new scan started.
    pub fn start(&mut self) -> bool {
        if self.phase != Phase::Ready {
            return false;
        }
        let Some(source) = self.source.clone() else {
            self.notice = Some("Choose the scanner or a recording first".to_owned());
            return false;
        };
        if !self.may_discard() {
            return false;
        }
        if source == Source::Scanner && !self.is_laser_accepted {
            if !self.confirm(Question::LaserOn) {
                return false;
            }
            self.is_laser_accepted = true;
        }
        // The old job must be gone before the camera opens again.
        self.job = None;
        let laser = LaserSetup {
            pattern: self.pattern,
            surface: self.surface,
            brightness: self.brightness,
        };
        self.job = Some(Job::scan(source, laser, self.range, self.context.clone()));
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
        self.brightness = level.clamp(1, BRIGHTEST);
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
            self.set_brightness(surface.brightness());
        }
    }

    /// Only between scans, like the surface.
    pub fn set_pattern(&mut self, pattern: LaserPattern) {
        if self.phase == Phase::Ready {
            self.pattern = pattern;
        }
    }

    /// A button on the scanner.
    pub fn press(&mut self, button: Button) -> Reaction {
        let step = match button {
            Button::Play => {
                match self.phase {
                    Phase::Ready => {
                        if self.start() {
                            return Reaction::Started;
                        }
                    }
                    Phase::Scanning => self.pause(),
                    Phase::Paused => self.resume(),
                    Phase::Finishing => {}
                }
                return Reaction::None;
            }
            Button::Mode => {
                self.dial = self.dial.next();
                return Reaction::None;
            }
            Button::Plus => 1,
            Button::Minus => -1,
        };
        match self.dial {
            Dial::Zoom => Reaction::Zoom(step),
            Dial::Brightness => {
                self.set_brightness(
                    self.brightness
                        .saturating_add_signed(step * BRIGHTNESS_STEP),
                );
                Reaction::None
            }
        }
    }

    /// Writes the scan to a new file. Existing files are never replaced.
    pub fn save(&mut self, folder: &Path) -> Result<PathBuf> {
        let finished = self.finished.as_mut();
        let finished = finished.context("there is nothing to save")?;
        std::fs::create_dir_all(folder)?;
        // The second file gets the name of the first, unless it was taken since.
        let mut name = finished.name.clone();
        let is_taken = scan_file(folder, &name, self.choice).exists();
        if finished.saved.is_empty() || is_taken {
            name = free_name(folder, &name);
        }
        let path = scan_file(folder, &name, self.choice);
        fusion::write_ply(&path, finished.clouds.get(self.choice))?;
        finished.name = name;
        finished.saved.push(self.choice);
        self.forget_question();
        self.notice = Some(format!("Saved {}", path.display()));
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
            self.notice = Some(Question::DiscardScan.text().to_owned());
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
                    self.notice = Some(lost_text(problem));
                }
                return Some(message);
            }
            // A question about closing the window is still open.
            Message::Opened(_) => self.notice = self.asked.map(|q| q.text().to_owned()),
            Message::Complete {
                clouds, problem, ..
            } => {
                // A question about closing the window is still open.
                let question = self.asked.map(|q| q.text().to_owned());
                self.notice = problem.clone().or(question);
                if let Some(source) = self.source.as_ref().filter(|_| !clouds.all.is_empty()) {
                    self.finished = Some(Finished {
                        clouds: clouds.clone(),
                        saved: Vec::new(),
                        name: name(source),
                        is_unique: *source == Source::Scanner,
                    });
                }
            }
            Message::Failed(problem) => self.notice = Some(problem.clone()),
        }
        self.job = None;
        self.phase = Phase::Ready;
        Some(message)
    }

    fn control(&self) -> Option<&scanning::Control> {
        self.job.as_ref()?.control()
    }

    fn may_discard(&mut self) -> bool {
        let finished = self.finished.as_ref();
        let would_be_lost = finished.is_some_and(|f| f.is_unique && f.saved.is_empty());
        if would_be_lost && !self.confirm(Question::DiscardScan) {
            return false;
        }
        self.finished = None;
        if self.asked != Some(Question::LaserOn) {
            self.notice = None;
        }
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
        self.notice = Some(question.text().to_owned());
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

/// What the window has to do after a button on the scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    None,
    /// Empty the view for a new scan.
    Started,
    /// Steps to zoom in, or out when negative.
    Zoom(i32),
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

/// Where new scans are saved.
pub fn save_folder() -> PathBuf {
    let folder = crate::library::find_folder(Kind::Scan);
    folder.unwrap_or_else(|| PathBuf::from(Kind::Scan.folder()))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use device::{RawFrame, STEREO_HEIGHT, STEREO_WIDTH};
    use nalgebra::Point3;
    use recording::SessionWriter;
    use scanning::{Progress, Target};

    use super::*;
    use crate::fake_scanner::{
        CALIBRATION, Desk, FakeScanner, LINE_LENGTH, OBJECT_HEIGHT, PLATE_DISTANCE,
    };

    const FRAMES: u64 = 40;

    /// Dark frames, so that it takes time but gives no points.
    fn recording(folder: &Path) -> PathBuf {
        let folder = folder.join("dark");
        let text = include_bytes!("../../calibration/testdata/example-camparam.yaml");
        let files = [("camparam.yaml", &text[..])];
        let mut writer = SessionWriter::create(&folder, Vec::new(), None, &files).unwrap();
        for number in 0..FRAMES {
            let frame = RawFrame {
                number,
                time: Duration::from_millis(number * 11),
                data: vec![0; 2 * STEREO_WIDTH * STEREO_HEIGHT],
            };
            writer.write(&frame).unwrap();
        }
        writer.finish().unwrap();
        folder
    }

    fn controller(source: Source) -> Controller {
        let mut controller = Controller::new(egui::Context::default());
        assert!(controller.choose(source));
        controller
    }

    fn finished(is_unique: bool) -> Option<Finished> {
        let point = CloudPoint {
            position: Point3::new(1.0, 2.0, 3.0),
            frame: 4,
        };
        Some(Finished {
            clouds: Clouds {
                all: Arc::new(vec![point; 2]),
                closest: Arc::new(vec![point]),
            },
            name: "scan".to_owned(),
            is_unique,
            saved: Vec::new(),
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
        assert_eq!(controller.press(Button::Play), Reaction::Started);
        assert_eq!(controller.phase(), Phase::Scanning);
        controller.press(Button::Play);
        assert_eq!(controller.phase(), Phase::Paused);
        // Longer than the recording, which must wait meanwhile.
        std::thread::sleep(Duration::from_millis(700));
        while controller.next_message().is_some() {}
        assert_eq!(controller.phase(), Phase::Paused);
        controller.press(Button::Play);
        assert_eq!(controller.phase(), Phase::Scanning);
        assert_eq!(finish(&mut controller), FRAMES as usize, "nothing was lost");
        assert!(controller.notice().unwrap().contains("markers"));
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
        assert_eq!(controller.press(Button::Play), Reaction::None);
        assert!(finish(&mut controller) < FRAMES as usize);
    }

    #[test]
    fn m_chooses_what_plus_and_minus_change() {
        let mut controller = Controller::new(egui::Context::default());
        assert_eq!(controller.press(Button::Plus), Reaction::Zoom(1));
        assert_eq!(controller.press(Button::Minus), Reaction::Zoom(-1));
        controller.press(Button::Mode);
        assert_eq!(controller.press(Button::Plus), Reaction::None);
        assert_eq!(controller.brightness(), 44 + 15);
        for _ in 0..20 {
            controller.press(Button::Minus);
        }
        assert_eq!(controller.brightness(), 1);
        for _ in 0..20 {
            controller.press(Button::Plus);
        }
        assert_eq!(controller.brightness(), 255);
        controller.press(Button::Mode);
        assert_eq!(controller.press(Button::Plus), Reaction::Zoom(1));
    }

    #[test]
    fn the_object_type_sets_the_brightness_between_scans_only() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = controller(Source::Recording(recording(folder.path())));
        controller.set_surface(Surface::Dark);
        assert_eq!(controller.brightness(), 193);
        assert!(controller.start());
        controller.set_surface(Surface::Shiny);
        controller.set_pattern(LaserPattern::Cross);
        assert_eq!(controller.pattern(), LaserPattern::Single);
        assert_eq!(controller.surface(), Surface::Dark);
        assert_eq!(controller.brightness(), 193);
        controller.stop();
        finish(&mut controller);
    }

    #[test]
    fn one_press_never_turns_the_laser_on() {
        // Only the first press: a second one would use a connected scanner.
        let mut controller = controller(Source::Scanner);
        assert_eq!(controller.press(Button::Play), Reaction::None);
        assert_eq!(controller.phase(), Phase::Ready);
        assert!(controller.notice().unwrap().contains("laser"));
        // Choosing again forgets the first press.
        assert!(controller.choose(Source::Scanner));
        assert!(!controller.start());
        assert!(!controller.is_loading() && !controller.is_laser_on());
    }

    #[test]
    fn an_unsaved_scan_needs_a_second_press_to_be_lost() {
        let mut controller = controller(Source::Scanner);
        controller.finished = finished(true);
        assert!(!controller.may_close());
        assert!(controller.can_save(), "still there");
        assert!(controller.may_close());
        controller.finished = finished(true);
        assert!(!controller.choose(Source::Scanner));
        assert!(controller.choose(Source::Scanner));
        assert!(!controller.can_save());
        controller.finished = finished(false);
        assert!(controller.may_close(), "a recording can be played again");
    }

    /// Scans with a stand-in for the scanner.
    fn fake_scan() -> (Controller, Arc<Desk>) {
        let desk = Arc::new(Desk::default());
        let mut controller = controller(Source::Scanner);
        let scanner = FakeScanner::new(desk.clone());
        controller.job = Some(Job::scan_with(
            scanner,
            CALIBRATION,
            controller.range(),
            egui::Context::default(),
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
        assert!(controller.can_save() && !controller.is_laser_on());
        let folder = tempfile::tempdir().unwrap();
        let points = fusion::read_ply(&controller.save(folder.path()).unwrap()).unwrap();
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
        assert!(controller.notice().unwrap().contains("the video stopped"));
        assert!(!controller.is_laser_on());

        // Too early: the scan must survive this as well.
        controller.press(Button::Play);
        assert_eq!(controller.phase(), Phase::Scanning);
        assert_eq!(controller.notice(), None);
        read_until(&mut controller, |c, _| c.phase() == Phase::Paused);
        assert!(controller.notice().unwrap().contains("USB cable"));

        // The scanner is back, and stands somewhere else. The laser waits.
        desk.is_moved.store(true, Ordering::SeqCst);
        desk.is_unplugged.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        assert!(controller.next_message().is_none());
        assert_eq!(controller.phase(), Phase::Paused);
        assert_eq!(desk.restarts.load(Ordering::SeqCst), 0);

        controller.press(Button::Play);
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
                read_until(&mut controller, |c, _| !c.is_laser_on());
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
        let points = &controller.finished.as_ref().unwrap().clouds.all;
        let newest = points.iter().map(|p| p.frame).max().unwrap() as usize;
        assert!(newest >= 9 && newest < filtered.frames, "{newest}");
    }

    #[test]
    fn both_choices_of_points_can_be_shown_and_saved() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = Controller::new(egui::Context::default());
        assert!(controller.set_choice(Choice::Closest).is_none());
        assert!(controller.set_choice(Choice::All).is_none());
        controller.finished = finished(true);
        let all = controller.save(folder.path()).unwrap();
        assert!(!controller.can_save());
        assert_eq!(controller.set_choice(Choice::Closest).unwrap().len(), 1);
        assert!(controller.can_save());
        let closest = controller.save(folder.path()).unwrap();
        assert_eq!(closest, folder.path().join("scan-closest.ply"));
        let count = |path| fusion::read_ply(path).unwrap().len();
        assert_eq!((count(&all), count(&closest)), (2, 1));
        assert!(!controller.can_save());
        assert!(controller.choose(Source::Scanner), "nothing would be lost");
        assert!(controller.set_choice(Choice::All).is_none());
    }

    #[test]
    fn both_files_of_a_scan_share_a_name() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = Controller::new(egui::Context::default());
        let (all, closest) = (Choice::All, Choice::Closest);
        let scans = [
            ([all, closest], ["scan.ply", "scan-closest.ply"]),
            ([closest, all], ["scan-2-closest.ply", "scan-2.ply"]),
            ([all, closest], ["scan-3.ply", "scan-3-closest.ply"]),
        ];
        for (choices, names) in scans {
            controller.finished = finished(true);
            for (choice, name) in choices.into_iter().zip(names) {
                controller.set_choice(choice);
                let path = controller.save(folder.path()).unwrap();
                assert_eq!(path, folder.path().join(name));
            }
        }
        // Another program took the second name.
        controller.finished = finished(true);
        controller.set_choice(all);
        controller.save(folder.path()).unwrap();
        std::fs::write(folder.path().join("scan-4-closest.ply"), "other").unwrap();
        controller.set_choice(closest);
        let path = controller.save(folder.path()).unwrap();
        assert!(!path.ends_with("scan-4-closest.ply"));
    }

    #[test]
    fn saving_never_replaces_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut controller = Controller::new(egui::Context::default());
        assert!(controller.save(folder.path()).is_err());
        for name in ["scan.ply", "scan-2.ply"] {
            controller.finished = finished(true);
            let path = controller.save(folder.path()).unwrap();
            assert_eq!(path, folder.path().join(name));
            assert_eq!(fusion::read_ply(&path).unwrap().len(), 2);
            assert!(!controller.can_save() && controller.may_close());
        }
    }
}
