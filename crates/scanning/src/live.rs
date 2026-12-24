//! Scans while frames arrive (story U-03). Reading never waits for the
//! calculations: frames that don't fit in the queue are dropped and counted.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use calibration::Rectifier;
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use device_api::{Model, RawFrame};
use fusion::{CloudPoint, Extent};
use nalgebra::Isometry3;
use rayon::prelude::*;

use crate::camera_images::{CameraImages, Detections};
use crate::cloud::{Finished, Scan, ScanSettings};
use crate::control::{Control, Light, State};
use crate::distance::{Distance, Guide, Sight, keep_range, median};
use crate::meter::{FrameRate, Meter};
use crate::preview::{Change, MapMarker, Preview};
use crate::source::LiveSource;
use crate::{Lines, ScanError};

/// Frames waiting for calculation: about a third of a second, or 120 MB.
const QUEUE_FRAMES: usize = 32;
/// Frames calculated together. A few per core keep the picture prompt.
const BATCH: usize = 16;
/// A frame is due every 11 ms; this long without one means it stopped.
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
/// Time between two looks at the laser during a pause.
const PAUSE_CHECK: Duration = Duration::from_millis(50);
/// Time between camera images. More would cost time and look no better.
const IMAGE_INTERVAL: Duration = Duration::from_millis(66);
/// Single frames without a position are normal and don't matter. This many in a
/// row, a quarter of a second, mean that tracking is lost.
const LOST_FRAMES: usize = 22;
/// Enough points to know how large the cloud is.
const EXTENT_SAMPLE: usize = 20_000;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Progress {
    pub frames: usize,
    pub tracked: usize,
    /// Frames that came too fast to be used.
    pub dropped: usize,
    /// Frames lost before they could be read. For a recording, frames that
    /// are missing in it.
    pub lost: usize,
    /// `None` during the first moments.
    pub rate: Option<FrameRate>,
    /// How many of the newest frames in a row could not be placed.
    pub unplaced: usize,
    /// Markers that both cameras see in the newest frame. This can include
    /// ones that aren't in the map yet.
    pub markers_in_view: usize,
    /// How far away the object is. `None` when nothing shows it.
    pub distance: Option<Distance>,
    /// Share of the object's points now that the distance filter leaves out.
    pub left_out: f64,
}

impl Progress {
    /// Whether the user should be warned that nothing is added (story U-05).
    pub fn is_lost(&self) -> bool {
        self.unplaced >= LOST_FRAMES
    }
}

/// News for the 3D view.
#[derive(Debug, Clone)]
pub struct Update {
    /// All earlier points must be removed first.
    pub is_new_cloud: bool,
    pub points: Vec<CloudPoint>,
    /// Size of the whole cloud so far.
    pub extent: Extent,
    /// Every marker found so far.
    pub markers: Vec<MapMarker>,
    /// Where the scanner is now, see [`Rectifier::scanner`]. `None` while that is
    /// unknown.
    pub scanner: Option<Isometry3<f32>>,
    /// What the cameras saw last. Not in every update.
    pub images: Option<CameraImages>,
    pub progress: Progress,
}

/// What a running scan reports.
pub enum News {
    Update(Box<Update>),
    /// The scanner is gone or its video stopped (story D-06). The source is
    /// closed and the scan paused, with everything it has so far. Only
    /// `Control::resume` starts the source again.
    Lost(ScanError),
}

/// The result of a scan.
pub struct Outcome {
    pub finished: Finished,
    /// Why the source ended early, for example a damaged recording.
    pub interrupted: Option<ScanError>,
}

/// Scans until the source ends or `control` stops it. `report` returns `false`
/// to cancel.
pub fn run_live(
    source: &mut impl LiveSource,
    rectifier: &Rectifier,
    settings: &ScanSettings,
    control: &Control,
    mut report: impl FnMut(News) -> bool,
) -> Result<Outcome, ScanError> {
    let (sender, frames) = bounded(QUEUE_FRAMES);
    let model = source.model();
    let meter = Mutex::new(Meter::default());
    thread::scope(|scope| {
        let meter = &meter;
        // The queue ends when its sender is gone, so the reader must own it.
        scope.spawn(move || read(source, sender, meter, control));
        let result = calculate(
            frames,
            meter,
            model,
            rectifier,
            settings,
            control,
            &mut report,
        );
        // After an error the reader may still be running, or paused.
        control.cancel();
        result
    })
}

enum Queued {
    /// With the lines that it can show, or `None` if the settings have them.
    Frame(RawFrame, Option<Lines>),
    /// More frames can follow.
    Lost(ScanError),
    /// Always the last one.
    Failed(ScanError),
}

fn read(
    source: &mut impl LiveSource,
    queue: Sender<Queued>,
    meter: &Mutex<Meter>,
    control: &Control,
) {
    let result = read_frames(source, &queue, meter, control);
    // Laser off first, whatever happened.
    let light = if result.is_ok() && control.state() == State::Stopped {
        source.finish()
    } else {
        source.close();
        Ok(Light::Off)
    };
    control.set_light(light.unwrap_or_else(|error| {
        // The scan is complete, so it does not suffer from this.
        tracing::warn!(%error, "the scanner failed at the end of the scan");
        source.close();
        Light::Off
    }));
    if let Err(error) = result {
        // If nobody listens any more, the scan was cancelled.
        _ = queue.send(Queued::Failed(error));
    }
}

fn read_frames(
    source: &mut impl LiveSource,
    queue: &Sender<Queued>,
    meter: &Mutex<Meter>,
    control: &Control,
) -> Result<(), ScanError> {
    loop {
        let result = match control.state() {
            State::Running => read_frame(source, queue, meter, control),
            State::Paused => sit_out_pause(source, meter, control).map(|()| true),
            State::Stopped | State::Cancelled => return Ok(()),
        };
        match result {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(error) if error.is_scanner_loss() => {
                tracing::warn!(%error, "the scanner was lost");
                source.close();
                control.set_light(Light::Off);
                // The laser must not come on again by itself, so the user has
                // to continue.
                control.pause();
                if queue.send(Queued::Lost(error)).is_err() {
                    return Ok(());
                }
            }
            Err(error) => return Err(error),
        }
    }
}

/// Returns `false` when there is nothing more to read.
fn read_frame(
    source: &mut impl LiveSource,
    queue: &Sender<Queued>,
    meter: &Mutex<Meter>,
    control: &Control,
) -> Result<bool, ScanError> {
    if source.set_laser(control.laser())? {
        lock(meter).restart();
    }
    let Some(frame) = source.next_frame(FRAME_TIMEOUT)? else {
        return Ok(false);
    };
    let (time, number) = (Instant::now(), frame.number);
    let is_used = match queue.try_send(Queued::Frame(frame, source.current_lines())) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => false,
        Err(TrySendError::Disconnected(_)) => return Ok(false),
    };
    lock(meter).add(time, number, is_used);
    Ok(true)
}

/// Keeps the laser off until the user continues or ends the scan.
fn sit_out_pause(
    source: &mut impl LiveSource,
    meter: &Mutex<Meter>,
    control: &Control,
) -> Result<(), ScanError> {
    control.set_light(source.pause()?);
    while control.wait_while_paused(PAUSE_CHECK) == State::Paused {
        if !source.is_still_off()? {
            control.set_light(Light::On);
            source.close();
            control.set_light(Light::Off);
        }
        if control.is_camera_wanted() {
            source.close();
            control.set_light(Light::Off);
            control.camera_closed();
        }
    }
    if control.state() == State::Running {
        control.set_light(Light::On);
        source.resume(control.laser())?;
        lock(meter).restart();
    }
    Ok(())
}

fn lock(meter: &Mutex<Meter>) -> MutexGuard<'_, Meter> {
    // Counts stay usable, even if another thread panicked.
    meter.lock().unwrap_or_else(PoisonError::into_inner)
}

fn calculate(
    frames: Receiver<Queued>,
    meter: &Mutex<Meter>,
    model: Model,
    rectifier: &Rectifier,
    settings: &ScanSettings,
    control: &Control,
    report: &mut impl FnMut(News) -> bool,
) -> Result<Outcome, ScanError> {
    let known = &settings.known;
    let (mut scan, mut preview) = if known.is_empty() {
        (Scan::default(), Preview::default())
    } else {
        (Scan::among(known), Preview::in_place())
    };
    let mut progress = Progress::default();
    let mut guide = Guide::default();
    let mut newest_pose = None;
    let mut interrupted = None;
    let mut last_images: Option<Instant> = None;
    while interrupted.is_none()
        && let Ok(first) = frames.recv()
    {
        if control.state() == State::Cancelled {
            return Err(ScanError::Cancelled);
        }
        let batch = std::iter::once(first).chain(frames.try_iter().take(BATCH - 1));
        let mut raws = Vec::with_capacity(BATCH);
        let mut lost = None;
        // Frames before a problem still count.
        for queued in batch {
            match queued {
                Queued::Frame(raw, lines) => raws.push((raw, lines)),
                Queued::Lost(error) => lost = Some(error),
                Queued::Failed(error) => interrupted = Some(error),
            }
        }
        let range = control.range();
        let seen: Result<Vec<_>, ScanError> = raws
            .par_iter()
            .map(|(raw, lines)| {
                let lines = lines.as_ref().unwrap_or(&settings.lines);
                let found = Detections::new(&model.stereo_frame(raw)?, &lines.line_settings())?;
                let mut view = found.view(rectifier, settings, lines);
                let sight = Sight::new(&view, rectifier);
                keep_range(&mut view, &range, rectifier);
                Ok(((view, sight), found))
            })
            .collect();
        let (views, mut found): (Vec<_>, Vec<_>) = seen?.into_iter().unzip();
        let is_due = last_images.is_none_or(|time| time.elapsed() >= IMAGE_INTERVAL);
        let images = match (raws.last(), found.pop()) {
            (Some((raw, _)), Some(found)) if is_due => {
                last_images = Some(Instant::now());
                Some(CameraImages::new(&model.stereo_frame(raw)?, found))
            }
            _ => None,
        };

        let mut start = Some(preview.shown().len());
        let (mut lit, mut unknown) = (Vec::new(), Vec::new());
        for (view, sight) in views {
            progress.markers_in_view = view.markers.len();
            newest_pose = scan.add(view);
            progress.unplaced = match newest_pose {
                Some(_) => 0,
                None => progress.unplaced + 1,
            };
            if let (Some(pose), Some(view)) = (&newest_pose, scan.views().last()) {
                progress.tracked += 1;
                let frame = progress.frames as u32;
                let markers = scan.markers();
                if preview.add(view, frame, &pose.motion, markers, settings) == Change::Everything {
                    start = None;
                }
            }
            progress.frames += 1;
            let pose = newest_pose.as_ref();
            match pose.and_then(|pose| preview.object_check(pose.motion, settings)) {
                Some(is_object) => lit.extend(sight.glimpse(&range, is_object)),
                None => unknown.extend(sight.glimpse(&range, |_| true)),
            }
        }
        let scanned = || {
            let object = preview.object_seen_from(&newest_pose.as_ref()?.motion);
            median(object.iter().map(|p| rectifier.distance(p)).collect())
        };
        (progress.distance, progress.left_out) =
            guide.update(progress.frames, lit, unknown, scanned);
        {
            let meter = lock(meter);
            progress.dropped = meter.dropped();
            progress.lost = meter.lost();
            progress.rate = meter.rate();
        }
        let shown = preview.shown();
        let sample = shown.iter().step_by(shown.len() / EXTENT_SAMPLE + 1);
        let update = Update {
            is_new_cloud: start.is_none(),
            points: shown[start.unwrap_or(0)..].to_vec(),
            extent: Extent::new(sample.map(|p| &p.position)),
            markers: preview.place_markers(scan.markers(), newest_pose.as_ref()),
            scanner: newest_pose
                .as_ref()
                .map(|pose| preview.place_scanner(&(pose.motion * rectifier.scanner()))),
            images,
            progress,
        };
        let news = [News::Update(Box::new(update))].into_iter();
        if !news.chain(lost.map(News::Lost)).all(&mut *report) {
            return Err(ScanError::Cancelled);
        }
    }
    if control.state() == State::Cancelled {
        return Err(ScanError::Cancelled);
    }
    match (scan.finish(rectifier), interrupted) {
        (Ok(finished), interrupted) => Ok(Outcome {
            finished,
            interrupted,
        }),
        // The interruption explains why there is nothing.
        (Err(_), Some(cause)) => Err(cause),
        (Err(error), None) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use device_api::other_scanner::{OtherScanner, SIZE};
    use device_api::{
        CommandError, ConnectError, LaserPattern, LaserSetup, ReadError, Surface, VideoError,
    };
    use recording::{FrameSource, RecordingError};

    use super::*;
    use crate::DistanceRange;

    /// Dark frames, or an error once they run out. Notes what happened to it.
    #[derive(Default)]
    struct Dark {
        left: usize,
        fails: bool,
        is_paused: bool,
        /// Whether the laser comes on again by itself during a pause.
        relights: bool,
        /// Whether the pictures can't show that the laser went off.
        is_unconfirmed: bool,
        /// Shared with the test, which pulls the cable.
        is_unplugged: Arc<AtomicBool>,
        is_open: bool,
        laser: Option<LaserSetup>,
        events: Arc<Mutex<Vec<String>>>,
    }

    impl Dark {
        fn note(&self, event: impl Into<String>) {
            self.events.lock().unwrap().push(event.into());
        }

        fn is_unplugged(&self) -> bool {
            self.is_unplugged.load(Ordering::SeqCst)
        }
    }

    impl FrameSource for Dark {
        fn next_frame(&mut self, _: Duration) -> Result<Option<RawFrame>, RecordingError> {
            assert!(!self.is_paused, "read during a pause");
            self.is_open = true;
            if self.is_unplugged() {
                return Err(VideoError::Stalled(FRAME_TIMEOUT).into());
            }
            if self.left == 0 && self.fails {
                return Err(RecordingError::Damaged("test"));
            }
            if self.left == 0 {
                return Ok(None);
            }
            self.left -= 1;
            thread::sleep(Duration::from_millis(1));
            Ok(Some(RawFrame {
                number: 0,
                time: Duration::ZERO,
                data: vec![0; 2 * SIZE[0] * SIZE[1]],
            }))
        }
    }

    impl LiveSource for Dark {
        fn model(&self) -> Model {
            &OtherScanner
        }

        fn pause(&mut self) -> Result<Light, ScanError> {
            self.is_paused = true;
            self.note("pause");
            let is_unconfirmed = self.is_unconfirmed && self.is_open;
            Ok(if is_unconfirmed {
                Light::Unconfirmed
            } else {
                Light::Off
            })
        }

        fn is_still_off(&mut self) -> Result<bool, ScanError> {
            if self.is_open && self.is_unplugged() {
                return Err(VideoError::Ended.into());
            }
            Ok(!std::mem::take(&mut self.relights))
        }

        fn finish(&mut self) -> Result<Light, ScanError> {
            self.note("finish");
            Ok(Light::Off)
        }

        fn close(&mut self) {
            self.is_paused = true;
            self.is_open = false;
            self.note("close");
        }

        fn resume(&mut self, laser: LaserSetup) -> Result<(), ScanError> {
            if self.is_unplugged() {
                self.note("failed resume");
                return Err(ConnectError::NotConnected("scanner".into()).into());
            }
            self.is_paused = false;
            self.note(if self.is_open { "resume" } else { "restart" });
            self.set_laser(laser).map(drop)
        }

        fn set_laser(&mut self, laser: LaserSetup) -> Result<bool, ScanError> {
            let before = self.laser.replace(laser);
            if before != Some(laser) {
                self.note(format!("{:?} {}", laser.surface, laser.brightness));
            }
            Ok(before.is_some_and(|before| before.surface != laser.surface))
        }
    }

    fn run(
        mut source: Dark,
        control: &Control,
        report: impl FnMut(News) -> bool,
    ) -> Result<Outcome, ScanError> {
        let rectifier = crate::test_rectifier();
        let settings = ScanSettings::default();
        run_live(&mut source, &rectifier, &settings, control, report)
    }

    fn laser(surface: Surface, brightness: u32) -> LaserSetup {
        LaserSetup {
            pattern: LaserPattern::Single,
            surface,
            brightness,
        }
    }

    fn control() -> Control {
        Control::new(
            laser(Surface::Normal, 255),
            DistanceRange::working(&OtherScanner),
        )
    }

    fn dark(left: usize) -> Dark {
        Dark {
            left,
            ..Default::default()
        }
    }

    #[test]
    fn every_frame_is_used_or_counted_as_dropped() {
        let (mut last, mut images) = (Progress::default(), 0);
        let start = Instant::now();
        let result = run(dark(150), &control(), |news| {
            let News::Update(update) = news else {
                panic!("nothing was lost");
            };
            last = update.progress;
            assert!(images > 0 || update.images.is_some(), "the first has one");
            images += u128::from(update.images.is_some());
            true
        });
        assert!(matches!(result, Err(ScanError::NoMarkers)));
        assert_eq!(last.frames + last.dropped, 150);
        assert_eq!((last.unplaced, last.tracked), (last.frames, 0));
        let most = start.elapsed().as_millis() / IMAGE_INTERVAL.as_millis() + 1;
        assert!(
            images <= most,
            "{images} images, but at most {most} are due"
        );
    }

    #[test]
    fn a_few_frames_without_a_position_are_not_a_loss() {
        let is_lost = |unplaced| {
            let progress = Progress {
                unplaced,
                ..Default::default()
            };
            progress.is_lost()
        };
        assert!(!is_lost(0) && !is_lost(LOST_FRAMES - 1));
        assert!(is_lost(LOST_FRAMES));
    }

    #[test]
    fn cancelling_stops_an_endless_source() {
        let result = run(dark(usize::MAX), &control(), |_| false);
        assert!(matches!(result, Err(ScanError::Cancelled)));
        for is_paused in [false, true] {
            let control = control();
            let result = thread::scope(|scope| {
                scope.spawn(|| {
                    thread::sleep(Duration::from_millis(50));
                    if is_paused {
                        control.pause();
                        thread::sleep(Duration::from_millis(50));
                    }
                    control.cancel();
                });
                run(dark(usize::MAX), &control, |_| true)
            });
            assert!(matches!(result, Err(ScanError::Cancelled)));
        }
    }

    #[test]
    fn a_failing_source_is_reported_after_turning_the_laser_off() {
        let source = Dark {
            left: 3,
            fails: true,
            ..Default::default()
        };
        let events = source.events.clone();
        let result = run(source, &control(), |_| true);
        assert!(matches!(result, Err(ScanError::Recording(_))));
        assert_eq!(*events.lock().unwrap(), ["Normal 255", "close"]);
    }

    /// Waits for the next loss, and checks that everything is off then.
    fn next_loss(losses: &Receiver<ScanError>, control: &Control) -> ScanError {
        let error = losses.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(control.is_paused() && control.light() == Light::Off);
        error
    }

    /// Runs `user` beside a scan, and returns what happened to the source.
    fn events_with_user(
        source: Dark,
        control: &Control,
        user: impl FnOnce(&AtomicBool, &Receiver<ScanError>) + Send,
    ) -> Vec<String> {
        let (events, is_unplugged) = (source.events.clone(), source.is_unplugged.clone());
        let (sender, losses) = bounded(10);
        thread::scope(|scope| {
            scope.spawn(move || {
                user(&is_unplugged, &losses);
                control.stop();
            });
            let result = run(source, control, |news| {
                if let News::Lost(error) = news {
                    sender.send(error).unwrap();
                }
                true
            });
            // It reached the end, instead of failing because of the loss.
            assert!(matches!(result, Err(ScanError::NoMarkers)));
        });
        events.lock().unwrap().clone()
    }

    #[test]
    fn lost_video_pauses_the_scan_until_the_user_continues() {
        let control = control();
        let events = events_with_user(dark(usize::MAX), &control, |is_unplugged, losses| {
            thread::sleep(Duration::from_millis(50));
            is_unplugged.store(true, Ordering::SeqCst);
            let error = next_loss(losses, &control);
            assert!(error.to_string().contains("no video"), "{error}");

            // Still unplugged: the scan survives this too.
            control.resume();
            let error = next_loss(losses, &control);
            assert!(error.to_string().contains("USB cable"), "{error}");

            // Plugged in again, but nothing may start by itself.
            is_unplugged.store(false, Ordering::SeqCst);
            thread::sleep(4 * PAUSE_CHECK);
            assert!(control.is_paused() && control.light() == Light::Off);
            control.resume();
            thread::sleep(Duration::from_millis(100));
            assert!(control.light() == Light::On && losses.is_empty());
        });
        let expected = [
            "Normal 255",
            "close",
            "pause",
            "failed resume",
            "close",
            "pause",
            "restart",
            "finish",
        ];
        assert_eq!(events, expected);
    }

    #[test]
    fn a_loss_during_a_pause_is_reported_once() {
        let control = control();
        let events = events_with_user(dark(usize::MAX), &control, |is_unplugged, losses| {
            thread::sleep(Duration::from_millis(50));
            control.pause();
            thread::sleep(2 * PAUSE_CHECK);
            is_unplugged.store(true, Ordering::SeqCst);
            next_loss(losses, &control);
            thread::sleep(4 * PAUSE_CHECK);
            assert!(losses.is_empty());
        });
        let expected = ["Normal 255", "pause", "close", "pause", "finish"];
        assert_eq!(events, expected);
    }

    #[test]
    fn only_problems_with_the_scanner_can_be_continued() {
        for error in [
            VideoError::Ended.into(),
            RecordingError::Video(VideoError::Incomplete).into(),
            ConnectError::NotConnected("scanner".into()).into(),
            CommandError::Link(ReadError::Usb("test".into())).into(),
        ] {
            let error: ScanError = error;
            assert!(error.is_scanner_loss(), "{error}");
        }
        for error in [
            RecordingError::Damaged("test").into(),
            ScanError::NoMarkers,
            ScanError::Cancelled,
        ] {
            assert!(!error.is_scanner_loss(), "{error}");
        }
    }

    #[test]
    fn a_laser_that_comes_on_during_a_pause_closes_the_source() {
        let source = Dark {
            relights: true,
            ..dark(usize::MAX)
        };
        let events = source.events.clone();
        let control = control();
        control.pause();
        thread::scope(|scope| {
            scope.spawn(|| {
                let start = Instant::now();
                while events.lock().unwrap().len() < 2 {
                    assert!(start.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(1));
                }
                control.cancel();
            });
            let result = run(source, &control, |_| true);
            assert!(matches!(result, Err(ScanError::Cancelled)));
        });
        assert_eq!(*events.lock().unwrap(), ["pause", "close", "close"]);
    }

    #[test]
    fn something_else_gets_the_scanner_during_a_pause() {
        let control = control();
        let events = events_with_user(dark(usize::MAX), &control, |_, _| {
            thread::sleep(Duration::from_millis(50));
            control.pause();
            control.let_go_of_camera();
            assert!(control.is_paused() && control.light() == Light::Off);
            control.resume();
            thread::sleep(Duration::from_millis(100));
            assert_eq!(control.light(), Light::On);
        });
        let expected = ["Normal 255", "pause", "close", "restart", "finish"];
        assert_eq!(events, expected);
        // It must not wait for ever when the scan is over.
        control.let_go_of_camera();
    }

    #[test]
    fn an_unconfirmed_pause_is_told_and_keeps_the_source_open() {
        let source = Dark {
            is_unconfirmed: true,
            ..dark(usize::MAX)
        };
        let control = control();
        let events = events_with_user(source, &control, |_, _| {
            thread::sleep(Duration::from_millis(50));
            control.pause();
            thread::sleep(4 * PAUSE_CHECK);
            assert_eq!(control.light(), Light::Unconfirmed);
            control.resume();
            thread::sleep(Duration::from_millis(100));
            assert_eq!(control.light(), Light::On);
        });
        assert_eq!(events, ["Normal 255", "pause", "resume", "finish"]);
    }

    #[test]
    fn pause_resume_and_stop_reach_the_source() {
        let source = dark(usize::MAX);
        let events = source.events.clone();
        let control = control();
        let wait_for = |count: usize| {
            let start = Instant::now();
            while events.lock().unwrap().len() < count {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "nothing happened"
                );
                thread::sleep(Duration::from_millis(1));
            }
        };
        thread::scope(|scope| {
            scope.spawn(|| {
                wait_for(1);
                assert!(control.light() == Light::On);
                control.pause();
                wait_for(2);
                let start = Instant::now();
                while control.light() == Light::On {
                    assert!(start.elapsed() < Duration::from_secs(10));
                }
                control.set_laser(laser(Surface::Dark, 100));
                control.resume();
                wait_for(4);
                assert!(control.light() == Light::On);
                control.set_laser(laser(Surface::Shiny, 90));
                wait_for(5);
                control.stop();
                // Too late: a stopped scan stays stopped.
                control.resume();
                control.pause();
            });
            let result = run(source, &control, |_| true);
            assert!(matches!(result, Err(ScanError::NoMarkers)));
            assert!(control.light() == Light::Off);
        });
        let expected = [
            "Normal 255",
            "pause",
            "resume",
            "Dark 100",
            "Shiny 90",
            "finish",
        ];
        assert_eq!(*events.lock().unwrap(), expected);
    }
}
