//! Keeps the scanner's camera open between scans, with the laser off, because
//! its pictures tell about the buttons (story U-09). A scan takes the camera
//! over and gives it back, so it is not closed and opened again each time.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use device_api::{Button, LaserPattern, LaserSetup, Model, Scanners, Surface};

use crate::ScanError;
use crate::control::{Control, Light, State};
use crate::distance::DistanceRange;
use crate::source::{LiveScanner, LiveSource, OnPress};

/// Time between two looks at the laser.
const CHECK: Duration = Duration::from_millis(50);

/// Dropping it closes the camera and waits for that.
pub struct Standby {
    scanners: Arc<dyn Scanners>,
    on_press: OnPress,
    waiting: Mutex<Option<Waiting<LiveScanner>>>,
}

impl Standby {
    /// Does nothing with the scanner yet. `on_press` runs on the thread that
    /// reads the frames, so it must not wait for anything.
    pub fn new(
        scanners: Arc<dyn Scanners>,
        on_press: impl Fn(Button) + Send + Sync + 'static,
    ) -> Self {
        Self {
            scanners,
            on_press: Arc::new(on_press),
            waiting: Mutex::new(None),
        }
    }

    /// Opens the camera unless it is open already. **The laser lights up** for
    /// a moment, until it is switched off.
    pub fn open(&self, model: Model) {
        let mut waiting = self.lock();
        if waiting.as_ref().is_some_and(Waiting::is_waiting) {
            return;
        }
        let before = waiting.take();
        let (scanners, on_press) = (self.scanners.clone(), self.on_press.clone());
        *waiting = Some(Waiting::start(move || {
            // The camera from before must be closed first.
            drop(before);
            let mut scanner = LiveScanner::connect(scanners, model, on_press)?;
            let light = scanner.stand_by()?;
            Ok((scanner, light))
        }));
    }

    /// Takes the scanner back after a scan. A scanner without an open camera
    /// is only let go.
    pub fn keep(&self, mut scanner: LiveScanner) {
        if !scanner.is_open() {
            return;
        }
        *self.lock() = Some(Waiting::start(move || {
            let light = scanner.stand_by()?;
            Ok((scanner, light))
        }));
    }

    /// The scanner for a new scan. Its camera is open if it was on standby.
    /// Otherwise this connects to one of this model.
    pub fn take(&self, model: Model) -> Result<LiveScanner, ScanError> {
        let waiting = self.lock().take();
        match waiting.and_then(Waiting::hand_over) {
            Some(scanner) => Ok(scanner),
            None => LiveScanner::connect(self.scanners.clone(), model, self.on_press.clone()),
        }
    }

    /// Closes the camera, without waiting for it.
    pub fn close(&self) {
        if let Some(waiting) = &*self.lock() {
            waiting.control.cancel();
        }
    }

    /// Closes the camera and waits for that, so that something else can use the
    /// scanner.
    pub fn release(&self) {
        let waiting = self.lock().take();
        drop(waiting);
    }

    pub fn light(&self) -> Light {
        let waiting = self.lock();
        waiting.as_ref().map_or(Light::Off, |w| w.control.light())
    }

    /// Whether the buttons on the scanner work now.
    pub fn is_ready(&self) -> bool {
        let waiting = self.lock();
        waiting
            .as_ref()
            .is_some_and(|w| w.is_waiting() && w.control.light() != Light::On)
    }

    /// Why the standby ended by itself. Tells it only once.
    pub fn take_problem(&self) -> Option<ScanError> {
        let waiting = self.lock();
        lock(&waiting.as_ref()?.problem).take()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Waiting<LiveScanner>>> {
        lock(&self.waiting)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The values are always complete, even if another thread panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A source that waits on its own thread, paused.
struct Waiting<S> {
    /// Resuming hands the source over, and cancelling closes it.
    control: Arc<Control>,
    problem: Arc<Mutex<Option<ScanError>>>,
    thread: Option<JoinHandle<Option<S>>>,
}

impl<S: LiveSource + 'static> Waiting<S> {
    fn start(open: impl FnOnce() -> Result<(S, Light), ScanError> + Send + 'static) -> Self {
        // Nothing is scanned, so the laser and the range don't matter.
        let laser = LaserSetup {
            pattern: LaserPattern::Single,
            surface: Surface::Normal,
            brightness: 1,
        };
        let control = Arc::new(Control::new(laser, DistanceRange::new(0.0, f64::MAX)));
        control.pause();
        let problem = Arc::new(Mutex::new(None));
        let thread = thread::spawn({
            let (control, problem) = (control.clone(), problem.clone());
            move || {
                let result = open().and_then(|(source, light)| wait(source, light, &control));
                // By now a source that was not handed over is closed.
                let source = result.unwrap_or_else(|error| {
                    tracing::warn!(%error, "the standby ended");
                    *lock(&problem) = Some(error);
                    None
                });
                if source.is_none() {
                    control.set_light(Light::Off);
                }
                source
            }
        });
        Self {
            control,
            problem,
            thread: Some(thread),
        }
    }
}

impl<S> Waiting<S> {
    fn is_waiting(&self) -> bool {
        let is_running = self.thread.as_ref().is_some_and(|t| !t.is_finished());
        is_running && self.control.is_paused()
    }

    /// `None` if the source was closed.
    fn hand_over(mut self) -> Option<S> {
        self.control.resume();
        // After a panic there is no source either.
        self.thread.take()?.join().ok()?
    }
}

impl<S> Drop for Waiting<S> {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(thread) = self.thread.take() {
            // After a panic the source is closed as well.
            _ = thread.join();
        }
    }
}

fn wait<S: LiveSource>(
    mut source: S,
    light: Light,
    control: &Control,
) -> Result<Option<S>, ScanError> {
    if light == Light::On {
        source.close();
        return Err(ScanError::LaserStaysOn);
    }
    control.set_light(light);
    while control.wait_while_paused(CHECK) == State::Paused {
        let is_off = source.is_still_off();
        if !matches!(is_off, Ok(true)) {
            control.set_light(Light::On);
            source.close();
            return Err(is_off.err().unwrap_or(ScanError::LaserStaysOn));
        }
    }
    if control.state() == State::Running {
        return Ok(Some(source));
    }
    source.close();
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use device_api::other_scanner::OtherScanner;
    use device_api::{RawFrame, VideoError};
    use recording::{FrameSource, RecordingError};

    use super::*;
    use crate::fake_scanners::FakeScanners;

    #[derive(Clone, Default)]
    struct Fake {
        is_closed: Arc<AtomicBool>,
        relights: Arc<AtomicBool>,
        is_unplugged: Arc<AtomicBool>,
    }

    impl FrameSource for Fake {
        fn next_frame(&mut self, _: Duration) -> Result<Option<RawFrame>, RecordingError> {
            Ok(None)
        }
    }

    impl LiveSource for Fake {
        fn model(&self) -> Model {
            &OtherScanner
        }

        fn pause(&mut self) -> Result<Light, ScanError> {
            Ok(Light::Off)
        }

        fn is_still_off(&mut self) -> Result<bool, ScanError> {
            if self.is_unplugged.load(Ordering::SeqCst) {
                return Err(VideoError::Ended.into());
            }
            Ok(!self.relights.load(Ordering::SeqCst))
        }

        fn resume(&mut self, _: LaserSetup) -> Result<(), ScanError> {
            Ok(())
        }

        fn set_laser(&mut self, _: LaserSetup) -> Result<bool, ScanError> {
            Ok(false)
        }

        fn close(&mut self) {
            self.is_closed.store(true, Ordering::SeqCst);
        }
    }

    fn waiting(fake: &Fake, light: Light) -> Waiting<Fake> {
        let fake = fake.clone();
        Waiting::start(move || Ok((fake, light)))
    }

    fn wait_until(is_done: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_done() {
            assert!(start.elapsed() < Duration::from_secs(10), "it never comes");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_scan_takes_over_the_open_source() {
        let fake = Fake::default();
        let waiting = waiting(&fake, Light::Unconfirmed);
        wait_until(|| waiting.control.light() == Light::Unconfirmed);
        thread::sleep(3 * CHECK);
        assert!(waiting.is_waiting());
        assert!(waiting.hand_over().is_some());
        assert!(!fake.is_closed.load(Ordering::SeqCst));
    }

    #[test]
    fn the_scanner_waits_dark_and_its_camera_opens_only_once() {
        let fake = FakeScanners::default();
        let standby = Standby::new(Arc::new(fake.clone()), |_| {});
        standby.open(&OtherScanner);
        wait_until(|| standby.is_ready() && !fake.is_lit());
        let scanner = standby.take(&OtherScanner).unwrap();
        standby.keep(scanner);
        wait_until(|| standby.is_ready());
        let count = |steps: &[&str], step| steps.iter().filter(|s| **s == step).count();
        let steps = fake.take_steps();
        assert_eq!(count(&steps, "camera on"), 1, "{steps:?}");
        assert_eq!(count(&steps, "camera off"), 0, "{steps:?}");
        standby.release();
        assert_eq!(fake.take_steps(), ["end light", "disconnect", "camera off"]);
    }

    #[test]
    fn dropping_it_closes_the_source() {
        let fake = Fake::default();
        drop(waiting(&fake, Light::Off));
        assert!(fake.is_closed.load(Ordering::SeqCst));
    }

    #[test]
    fn a_source_ordered_to_close_is_not_handed_over() {
        let fake = Fake::default();
        let waiting = waiting(&fake, Light::Off);
        waiting.control.cancel();
        assert!(!waiting.is_waiting());
        assert!(waiting.hand_over().is_none());
        assert!(fake.is_closed.load(Ordering::SeqCst));
    }

    #[test]
    fn a_laser_that_is_or_comes_on_closes_the_source() {
        for light in [Light::On, Light::Off] {
            let fake = Fake::default();
            let waiting = waiting(&fake, light);
            fake.relights.store(true, Ordering::SeqCst);
            wait_until(|| !waiting.is_waiting());
            assert!(fake.is_closed.load(Ordering::SeqCst));
            assert_eq!(waiting.control.light(), Light::Off);
            let problem = lock(&waiting.problem).take();
            assert!(matches!(problem, Some(ScanError::LaserStaysOn)));
        }
    }

    #[test]
    fn a_lost_scanner_ends_the_standby_with_a_reason() {
        let fake = Fake::default();
        let waiting = waiting(&fake, Light::Off);
        fake.is_unplugged.store(true, Ordering::SeqCst);
        wait_until(|| !waiting.is_waiting());
        assert!(fake.is_closed.load(Ordering::SeqCst));
        let problem = lock(&waiting.problem).take();
        assert!(matches!(problem, Some(ScanError::Video(_))));
        assert!(waiting.hand_over().is_none());
    }
}
