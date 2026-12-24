//! Where the frames of a running scan come from.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use device_api::{
    Button, ButtonWatcher, CalibrationFiles, CalibrationPart, CommandError, DepthSize,
    FullFieldBrightness, LaserPattern, LaserSetup, Model, RawFrame, ScannerLight, Scanners,
    Surface, Video, VideoError, VideoFormat,
};
use recording::{FrameSource, RecordingError, SessionReader};

use crate::ScanError;
use crate::control::Light;
use crate::depth_scan::full_field;
use crate::laser_check::{self, Laser, skip_waiting};
use crate::{Lines, Rectifier, load_rectifier};

/// A scanner that was in another video mode needs 13 to 15 seconds to change.
/// Closing its camera before that made it stop answering (story D-06). Revo Scan
/// also waits this long.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(20);

/// Rest for the scanner after its camera closes. Once, starting again soon
/// after a stop came together with a failure of the computer's USB controller,
/// which cut off every USB device (2026-12-23). The cause is not proven.
const REST: Duration = Duration::from_secs(3);

/// When this program last closed the camera.
static CLOSED: Mutex<Option<Instant>> = Mutex::new(None);

/// Waits until the scanner had time to rest since the camera closed. Call it
/// before anything else is sent to the scanner.
pub(crate) fn let_scanner_rest() {
    let closed = *CLOSED.lock().unwrap_or_else(PoisonError::into_inner);
    let left = rest_left(closed.map(|time| time.elapsed()));
    if !left.is_zero() {
        tracing::info!(?left, "waiting before using the scanner again");
        thread::sleep(left);
    }
}

fn rest_left(since_closed: Option<Duration>) -> Duration {
    since_closed.map_or(Duration::ZERO, |time| REST.saturating_sub(time))
}

/// Notes when the camera is closed. It is dropped after the camera.
struct Closed;

impl Drop for Closed {
    fn drop(&mut self) {
        tracing::info!("camera closed");
        *CLOSED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }
}

/// A source that can be paused. After an error it must be closed.
pub trait LiveSource: FrameSource + Send {
    /// Knows how to read the frames.
    fn model(&self) -> Model;
    /// Turns the laser off, and tells whether that was confirmed.
    fn pause(&mut self) -> Result<Light, ScanError>;
    /// Called again and again during a pause. Returns `false` when the laser
    /// may be on, and then the source must be closed.
    fn is_still_off(&mut self) -> Result<bool, ScanError>;
    /// **Turns the laser on**, set up like this. After a close it starts
    /// everything again.
    fn resume(&mut self, laser: LaserSetup) -> Result<(), ScanError>;
    /// Changes the laser while it is on. Returns whether that interrupted the
    /// frames, which another pattern or surface does.
    fn set_laser(&mut self, laser: LaserSetup) -> Result<bool, ScanError>;
    /// The laser lines in the next frame. `None` when they never change.
    fn current_lines(&self) -> Option<Lines> {
        None
    }
    /// Turns the laser off after the user ended the scan. The source may stay
    /// open for the next one.
    fn finish(&mut self) -> Result<Light, ScanError> {
        self.close();
        Ok(Light::Off)
    }
    /// Turns everything off.
    fn close(&mut self);
}

impl LiveSource for SessionReader {
    fn model(&self) -> Model {
        SessionReader::model(self)
    }

    fn pause(&mut self) -> Result<Light, ScanError> {
        self.restart_clock();
        Ok(Light::Off)
    }

    fn is_still_off(&mut self) -> Result<bool, ScanError> {
        Ok(true)
    }

    fn resume(&mut self, _: LaserSetup) -> Result<(), ScanError> {
        Ok(())
    }

    /// The laser in a recording can't change any more.
    fn set_laser(&mut self, _: LaserSetup) -> Result<bool, ScanError> {
        Ok(false)
    }

    fn close(&mut self) {}
}

/// The stereo camera with the laser on. Fields drop in order: laser off, then
/// camera off, then the note about it.
pub struct LaserCamera {
    light: Option<Box<dyn ScannerLight>>,
    scanners: Arc<dyn Scanners>,
    model: Model,
    stream: Box<dyn Video>,
    _closed: Closed,
}

impl LaserCamera {
    /// **Turns the laser on**, even without a setup. A setup also changes
    /// the scanner's settings.
    pub fn start(
        scanners: Arc<dyn Scanners>,
        model: Model,
        setup: Option<LaserSetup>,
    ) -> Result<Self, ScanError> {
        let mut camera = Self::open(scanners, model, |format| model.is_stereo_format(format))?;
        camera.wait_for_video()?;
        if let Some(setup) = setup {
            camera.light = Some(camera.scanners.connect_to(model)?.start_laser(setup)?);
            camera.skip_waiting_frames();
        }
        Ok(camera)
    }

    /// Waits for the first frame. Nothing may cut this short, because the
    /// scanner can be changing its video mode.
    pub(crate) fn wait_for_video(&self) -> Result<(), VideoError> {
        self.stream.next_frame(FIRST_FRAME_TIMEOUT)?;
        tracing::info!("the first frame arrived");
        Ok(())
    }

    /// Opens Full-field HD video without sending any setting (story H-01).
    /// **The laser may light up**, as it does for stereo video. The first frame
    /// is not awaited, because it can take long.
    pub fn open_depth(
        scanners: Arc<dyn Scanners>,
        model: Model,
        size: DepthSize,
    ) -> Result<Self, ScanError> {
        let full_field = full_field(model)?;
        Self::open(scanners, model, |format| {
            full_field.is_depth_format(size, format)
        })
    }

    /// **Turns the light on** for Full-field HD. Call it after the first frame.
    pub fn light_full_field(
        &mut self,
        size: DepthSize,
        brightness: FullFieldBrightness,
    ) -> Result<(), ScanError> {
        let scanner = self.scanners.connect_to(self.model)?;
        self.light = Some(scanner.start_full_field(size, brightness)?);
        self.skip_waiting_frames();
        Ok(())
    }

    /// Asks for one [`DepthSize::Full`] frame. Call it after
    /// [`light_full_field`](Self::light_full_field).
    pub fn take_shot(&mut self) -> Result<(), ScanError> {
        self.skip_waiting_frames();
        self.change_light(|light| light.take_shot())
    }

    /// Switches only the light. The other settings stay as they are.
    pub fn set_light(&mut self, is_on: bool) -> Result<(), ScanError> {
        self.change_light(|light| light.set_power(is_on))
    }

    /// Frames that arrived during set-up have mixed settings.
    fn skip_waiting_frames(&self) {
        while self.stream.next_frame(Duration::ZERO).is_ok() {}
    }

    fn open(
        scanners: Arc<dyn Scanners>,
        model: Model,
        is_format: impl Fn(&VideoFormat) -> bool,
    ) -> Result<Self, ScanError> {
        let_scanner_rest();
        tracing::info!("opening the camera");
        let camera = model.stereo_camera();
        let format = scanners
            .video_formats(camera)?
            .into_iter()
            .find(is_format)
            .ok_or(VideoError::UnsupportedFormat)?;
        // Made first, so that the scanner also rests after a failed start.
        let closed = Closed;
        Ok(Self {
            light: None,
            model,
            stream: scanners.start_video(camera, &format)?,
            scanners,
            _closed: closed,
        })
    }

    pub fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        self.stream.next_frame(timeout)
    }

    fn set_lamp(&mut self, is_on: bool) -> Result<(), ScanError> {
        self.change_light(|light| light.set_lamp(is_on))
    }

    /// Does nothing without a connection to the light.
    fn change_light(
        &mut self,
        change: impl FnOnce(&mut (dyn ScannerLight + 'static)) -> Result<(), CommandError>,
    ) -> Result<(), ScanError> {
        let light = self.light.as_deref_mut();
        Ok(light.map_or(Ok(()), change)?)
    }

    /// Every setting sent so far, to keep with a recording.
    pub fn settings(&self) -> Vec<String> {
        self.light.as_ref().map_or(Vec::new(), |light| light.sent())
    }
}

/// Learns of every press of a button on the scanner.
pub(crate) type OnPress = Arc<dyn Fn(Button) + Send + Sync>;

/// The camera of a scan. Its frames also tell about the buttons, so all of
/// them must be taken here, even during a pause.
struct ButtonCamera {
    camera: LaserCamera,
    buttons: Box<dyn ButtonWatcher>,
    on_press: OnPress,
}

impl ButtonCamera {
    fn new(camera: LaserCamera, on_press: OnPress) -> Self {
        Self {
            buttons: camera.model.button_watcher(),
            camera,
            on_press,
        }
    }

    /// Presses in the frames that waited while nobody read them came at a time
    /// when they should do nothing.
    fn forget_presses(&mut self) {
        while let Ok(raw) = self.camera.next_frame(Duration::ZERO) {
            self.buttons.new_press(&raw);
        }
    }
}

impl Laser for ButtonCamera {
    fn model(&self) -> Model {
        self.camera.model
    }

    fn switch(&mut self, is_on: bool) -> Result<(), ScanError> {
        self.camera.set_light(is_on)
    }

    fn next_frame(&mut self, timeout: Duration) -> Result<RawFrame, VideoError> {
        let raw = self.camera.next_frame(timeout)?;
        if let Some(button) = self.buttons.new_press(&raw) {
            (self.on_press)(button);
        }
        Ok(raw)
    }
}

/// The scanner during a scan. A pause keeps the camera open, because the
/// buttons need it and opening it again takes seconds. Twice, opening it again
/// also came together with a failure of the computer's USB controller. Only
/// when a picture shows the laser after the command to go off, the camera is
/// closed, which is known to turn the laser off.
/// Markers let the scan continue later, from wherever the scanner is then.
pub struct LiveScanner {
    scanners: Arc<dyn Scanners>,
    model: Model,
    camera: Option<ButtonCamera>,
    light: Light,
    setup: LaserSetup,
    /// What the pattern of `setup` shows.
    lines: Lines,
    on_press: OnPress,
    calibration: CalibrationFiles,
}

impl LiveScanner {
    /// Reads the calibration. The camera stays closed and the laser off.
    pub(crate) fn connect(
        scanners: Arc<dyn Scanners>,
        model: Model,
        on_press: OnPress,
    ) -> Result<Self, ScanError> {
        let_scanner_rest();
        let parts = [CalibrationPart::Stereo, CalibrationPart::LaserLines];
        // The laser commands need this connection again, so it closes here.
        let calibration = scanners.connect_to(model)?.read_calibration(&parts)?;
        Ok(Self {
            scanners,
            model,
            camera: None,
            light: Light::Off,
            setup: LaserSetup::new(model, LaserPattern::Single, Surface::Normal),
            lines: Lines::Single,
            on_press,
            calibration,
        })
    }

    pub fn rectifier(&self) -> Result<Rectifier, ScanError> {
        load_rectifier(self.model, &self.calibration)
    }

    pub fn lines(&self, pattern: LaserPattern) -> Result<Lines, ScanError> {
        Lines::new(self.model, pattern, || Ok(self.calibration.clone()))
    }

    pub(crate) fn is_open(&self) -> bool {
        self.camera.is_some()
    }

    /// **Turns the laser on** with this setup, and opens the camera if it is
    /// closed. An open camera stays open, also in the middle of a scan.
    pub fn start(&mut self, setup: LaserSetup) -> Result<(), ScanError> {
        // Before any change, because the calibration can be unusable.
        self.lines = self.lines(setup.pattern)?;
        self.setup = setup;
        self.light = Light::On;
        let Some(camera) = &mut self.camera else {
            let camera = LaserCamera::start(self.scanners.clone(), self.model, Some(setup))
                .inspect_err(|_| self.light = Light::Off)?;
            self.camera = Some(ButtonCamera::new(camera, self.on_press.clone()));
            return Ok(());
        };
        // The connection from before must close first. This also switches off.
        camera.camera.light = None;
        let scanner = self
            .scanners
            .connect_to(self.model)
            .map_err(ScanError::from);
        match scanner.and_then(|scanner| Ok(scanner.start_laser(setup)?)) {
            Ok(light) => camera.camera.light = Some(light),
            Err(error) => {
                self.close();
                return Err(error);
            }
        }
        // Frames that arrived during set-up have mixed settings.
        skip_waiting(camera);
        Ok(())
    }

    /// Waits for the next scan with the camera open and the laser off, except
    /// when the result is [`Light::On`]. **Opening the camera lights the
    /// laser** for a moment.
    pub(crate) fn stand_by(&mut self) -> Result<Light, ScanError> {
        if let Some(camera) = &mut self.camera {
            camera.forget_presses();
        } else {
            let mut camera = LaserCamera::start(self.scanners.clone(), self.model, None)?;
            camera.light = Some(self.scanners.connect_to(self.model)?.light_without_setup());
            self.camera = Some(ButtonCamera::new(camera, self.on_press.clone()));
            self.light = Light::On;
        }
        self.switch_off()
    }

    /// Whether only the brightness differs, which needs no new start.
    fn is_same_mode(&self, laser: LaserSetup) -> bool {
        (self.setup.pattern, self.setup.surface) == (laser.pattern, laser.surface)
    }

    /// Leaves the camera open, whatever the pictures show.
    fn switch_off(&mut self) -> Result<Light, ScanError> {
        if let (Light::On, Some(camera)) = (self.light, &mut self.camera) {
            // The laser comes first, because the lamp is harmless.
            self.light = laser_check::switch_off(camera)?;
            camera.camera.set_lamp(false)?;
        }
        Ok(self.light)
    }
}

impl FrameSource for LiveScanner {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>, RecordingError> {
        let camera = self.camera.as_mut().ok_or(VideoError::Ended)?;
        Ok(Some(whole(self.model, camera.next_frame(timeout)?)?))
    }
}

/// A failing connection can cut an image short. That must not reach the
/// calculations, because an error there ends the scan.
fn whole(model: Model, frame: RawFrame) -> Result<RawFrame, VideoError> {
    match model.stereo_frame(&frame) {
        Ok(_) => Ok(frame),
        Err(error) => {
            tracing::warn!(%error, "incomplete image");
            Err(VideoError::Incomplete)
        }
    }
}

impl LiveSource for LiveScanner {
    fn model(&self) -> Model {
        self.model
    }

    fn pause(&mut self) -> Result<Light, ScanError> {
        if self.switch_off()? == Light::On {
            self.close();
        }
        Ok(self.light)
    }

    /// The camera stays open for the next scan.
    fn finish(&mut self) -> Result<Light, ScanError> {
        self.pause()
    }

    fn is_still_off(&mut self) -> Result<bool, ScanError> {
        // Without a camera there is no laser.
        let camera = self.camera.as_mut();
        camera.map_or(Ok(true), laser_check::is_still_off)
    }

    fn resume(&mut self, laser: LaserSetup) -> Result<(), ScanError> {
        let is_same_mode = self.is_same_mode(laser);
        match &mut self.camera {
            Some(camera) if is_same_mode => {
                camera.camera.set_lamp(true)?;
                camera.switch(true)?;
                // Frames that arrived until now can be dark.
                skip_waiting(camera);
                tracing::info!("the laser is on again");
                self.light = Light::On;
                Ok(())
            }
            _ => self.start(laser),
        }
    }

    fn close(&mut self) {
        self.camera = None;
        self.light = Light::Off;
    }

    fn current_lines(&self) -> Option<Lines> {
        Some(self.lines.clone())
    }

    fn set_laser(&mut self, laser: LaserSetup) -> Result<bool, ScanError> {
        if !self.is_same_mode(laser) {
            tracing::info!(?laser, "another laser mode during the scan");
            return self.start(laser).map(|()| true);
        }
        let level = laser.brightness;
        if level == self.setup.brightness {
            return Ok(false);
        }
        if let Some(camera) = &mut self.camera {
            let change = |light: &mut (dyn ScannerLight + 'static)| light.set_brightness(level);
            camera.camera.change_light(change)?;
        }
        self.setup.brightness = level;
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use device_api::other_scanner::{OtherScanner, SIZE};

    use super::*;
    use crate::fake_scanners::FakeScanners;

    fn setup() -> LaserSetup {
        LaserSetup::new(&OtherScanner, LaserPattern::Single, Surface::Normal)
    }

    fn connect(fake: &FakeScanners) -> LiveScanner {
        let scanner =
            LiveScanner::connect(Arc::new(fake.clone()), &OtherScanner, Arc::new(|_| {})).unwrap();
        assert_eq!(fake.take_steps(), ["connect", "disconnect"]);
        assert!(!scanner.is_open() && !fake.is_lit());
        scanner
    }

    #[test]
    fn the_light_goes_off_before_the_camera() {
        let fake = FakeScanners::default();
        let camera =
            LaserCamera::start(Arc::new(fake.clone()), &OtherScanner, Some(setup())).unwrap();
        assert_eq!(fake.take_steps(), ["camera on", "connect", "set up laser"]);
        assert!(fake.is_lit());
        drop(camera);
        assert_eq!(fake.take_steps(), ["end light", "disconnect", "camera off"]);
    }

    #[test]
    fn a_change_from_another_video_mode_is_waited_for() {
        let fake = FakeScanners::default();
        fake.delay_first_frame(Duration::from_secs(15));
        let camera = LaserCamera::start(Arc::new(fake.clone()), &OtherScanner, Some(setup()));
        assert!(camera.is_ok());
        assert_eq!(fake.take_steps(), ["camera on", "connect", "set up laser"]);
    }

    #[test]
    fn a_camera_whose_laser_fails_to_start_is_closed() {
        let fake = FakeScanners::default();
        fake.refuse_start();
        let camera = LaserCamera::start(Arc::new(fake.clone()), &OtherScanner, Some(setup()));
        assert!(matches!(camera, Err(ScanError::Command(_))));
        let steps = ["camera on", "connect", "disconnect", "camera off"];
        assert_eq!(fake.take_steps(), steps);
        assert!(!fake.is_lit());
    }

    #[test]
    fn a_pause_keeps_the_camera_but_not_the_laser() {
        let fake = FakeScanners::default();
        let mut scanner = connect(&fake);
        scanner.start(setup()).unwrap();
        assert_eq!(fake.take_steps(), ["camera on", "connect", "set up laser"]);
        assert_eq!(scanner.pause().unwrap(), Light::Off);
        assert_eq!(fake.take_steps(), ["laser off", "lamp off"]);
        assert!(scanner.is_still_off().unwrap());
        scanner.resume(setup()).unwrap();
        assert_eq!(fake.take_steps(), ["lamp on", "laser on"]);
        assert!(!scanner.is_still_off().unwrap());
        assert_eq!(scanner.finish().unwrap(), Light::Off);
        assert!(scanner.is_open() && !fake.is_lit());
    }

    #[test]
    fn another_laser_mode_keeps_the_camera_open() {
        let fake = FakeScanners::default();
        let mut scanner = connect(&fake);
        scanner.start(setup()).unwrap();
        fake.take_steps();
        let restart = ["end light", "disconnect", "connect", "set up laser"];
        let mut laser = LaserSetup::new(&OtherScanner, LaserPattern::Single, Surface::Dark);
        assert!(scanner.set_laser(laser).unwrap());
        assert_eq!(fake.take_steps(), restart);
        assert!(fake.is_lit());
        assert!(!scanner.set_laser(laser).unwrap());
        assert!(fake.take_steps().is_empty(), "nothing changed");
        laser.brightness = 7;
        assert!(!scanner.set_laser(laser).unwrap());
        assert_eq!(fake.take_steps(), ["brightness"]);

        // Chosen during a pause, so the laser only comes on at its end.
        scanner.pause().unwrap();
        fake.take_steps();
        scanner.resume(setup()).unwrap();
        assert_eq!(fake.take_steps(), restart);
        assert!(fake.is_lit());
    }

    #[test]
    fn a_pattern_without_calibration_changes_nothing() {
        let fake = FakeScanners::default();
        let mut scanner = connect(&fake);
        scanner.start(setup()).unwrap();
        fake.take_steps();
        let cross = LaserSetup::new(&OtherScanner, LaserPattern::Cross, Surface::Normal);
        let result = scanner.set_laser(cross);
        assert!(matches!(result, Err(ScanError::Calibration(_))));
        assert!(fake.take_steps().is_empty());
    }

    #[test]
    fn another_laser_mode_that_fails_closes_the_camera() {
        let fake = FakeScanners::default();
        let mut scanner = connect(&fake);
        scanner.start(setup()).unwrap();
        fake.refuse_start();
        let dark = LaserSetup::new(&OtherScanner, LaserPattern::Single, Surface::Dark);
        assert!(scanner.set_laser(dark).unwrap_err().is_scanner_loss());
        assert!(!scanner.is_open() && !fake.is_lit());
    }

    #[test]
    fn a_scan_after_standby_uses_the_open_camera() {
        let fake = FakeScanners::default();
        let mut scanner = connect(&fake);
        assert_eq!(scanner.stand_by().unwrap(), Light::Off);
        let steps = ["camera on", "connect", "laser off", "lamp off"];
        assert_eq!(fake.take_steps(), steps);
        scanner.start(setup()).unwrap();
        // Only one connection is possible at a time.
        let steps = ["end light", "disconnect", "connect", "set up laser"];
        assert_eq!(fake.take_steps(), steps);
        assert!(fake.is_lit());
    }

    #[test]
    fn a_scan_that_fails_to_start_after_standby_closes_the_camera() {
        let fake = FakeScanners::default();
        let mut scanner = connect(&fake);
        scanner.stand_by().unwrap();
        fake.refuse_start();
        assert!(scanner.start(setup()).is_err());
        assert_eq!(fake.take_steps().last(), Some(&"camera off"));
        assert!(!scanner.is_open() && !fake.is_lit());
    }

    #[test]
    fn a_laser_that_stays_on_closes_the_camera() {
        let fake = FakeScanners::default();
        fake.ignore_laser_off();
        let mut scanner = connect(&fake);
        scanner.start(setup()).unwrap();
        fake.take_steps();
        assert_eq!(scanner.pause().unwrap(), Light::Off);
        let steps = [
            "laser off",
            "lamp off",
            "end light",
            "disconnect",
            "camera off",
        ];
        assert_eq!(fake.take_steps(), steps);
        assert!(!scanner.is_open() && !fake.is_lit());

        // Going on opens it again, but not before the scanner had its rest.
        let closed = Instant::now();
        scanner.resume(setup()).unwrap();
        assert!(closed.elapsed() > REST - Duration::from_millis(500));
        assert_eq!(fake.take_steps(), ["camera on", "connect", "set up laser"]);
    }

    #[test]
    fn an_incomplete_image_counts_as_a_video_failure() {
        let complete = 2 * SIZE[0] * SIZE[1];
        let frame = |bytes| RawFrame {
            number: 0,
            time: Duration::ZERO,
            data: vec![0; bytes],
        };
        assert!(whole(&OtherScanner, frame(complete)).is_ok());
        for bytes in [0, complete - 1] {
            assert!(matches!(
                whole(&OtherScanner, frame(bytes)),
                Err(VideoError::Incomplete)
            ));
        }
    }

    #[test]
    fn the_scanner_rests_only_after_the_camera_closed() {
        let seconds = Duration::from_secs;
        assert_eq!(rest_left(None), Duration::ZERO);
        assert_eq!(rest_left(Some(Duration::ZERO)), REST);
        assert_eq!(rest_left(Some(seconds(1))), REST - seconds(1));
        assert_eq!(rest_left(Some(REST + seconds(1))), Duration::ZERO);
    }
}
