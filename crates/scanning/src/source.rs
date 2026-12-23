//! Where the frames of a running scan come from.

use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use device::{
    DepthSize, FullFieldBrightness, LaserMode, LaserSetup, RawFrame, Scanner, StereoFrame,
    VideoCamera, VideoError, VideoFormat, VideoStream, video_formats,
};
use recording::{FrameSource, RecordingError, SessionReader};

use crate::ScanError;
use crate::laser_check::{self, Laser, skip_waiting};

/// Windows needs a moment before the first frame.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// Rest for the scanner after its camera closes. Once, starting again soon
/// after a stop came together with a failure of the computer's USB controller,
/// which cut off every USB device (2026-12-23). The cause is not proven.
const REST: Duration = Duration::from_secs(3);

/// When this program last closed the camera.
static CLOSED: Mutex<Option<Instant>> = Mutex::new(None);

/// Waits until the scanner had time to rest since the camera closed. Call it
/// before anything else is sent to the scanner.
pub fn let_scanner_rest() {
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
    /// Turns the laser off.
    fn pause(&mut self) -> Result<(), ScanError>;
    /// Called again and again during a pause. Returns `false` when the laser
    /// may be on, and then the source must be closed.
    fn is_still_off(&mut self) -> Result<bool, ScanError>;
    /// **Turns the laser on.** After a close it starts everything again.
    fn resume(&mut self) -> Result<(), ScanError>;
    fn set_brightness(&mut self, level: u32) -> Result<(), ScanError>;
    /// Turns everything off. Called at the end of every scan.
    fn close(&mut self);
}

impl LiveSource for SessionReader {
    fn pause(&mut self) -> Result<(), ScanError> {
        self.restart_clock();
        Ok(())
    }

    fn is_still_off(&mut self) -> Result<bool, ScanError> {
        Ok(true)
    }

    fn resume(&mut self) -> Result<(), ScanError> {
        Ok(())
    }

    /// The laser in a recording can't change any more.
    fn set_brightness(&mut self, _: u32) -> Result<(), ScanError> {
        Ok(())
    }

    fn close(&mut self) {}
}

/// The stereo camera with the laser on. Fields drop in order: laser off, then
/// camera off, then the note about it.
pub struct LaserCamera {
    laser: Option<LaserMode>,
    stream: VideoStream,
    _closed: Closed,
}

impl LaserCamera {
    /// **Turns the laser on**, even without a setup. A setup also changes
    /// the scanner's settings.
    pub fn start(setup: Option<LaserSetup>) -> Result<Self, ScanError> {
        let mut camera = Self::open(StereoFrame::is_format)?;
        camera.stream.next_frame(FIRST_FRAME_TIMEOUT)?;
        tracing::info!("the first frame arrived");
        if let Some(setup) = setup {
            camera.laser = Some(LaserMode::start(Scanner::connect()?, setup)?);
            camera.skip_waiting_frames();
        }
        Ok(camera)
    }

    /// Opens Full-field HD video without sending any setting (story H-01).
    /// **The laser may light up**, as it does for stereo video. The first frame
    /// is not awaited, because it often takes 13 to 15 seconds.
    pub fn open_depth(size: DepthSize) -> Result<Self, ScanError> {
        Self::open(|format| size.is_format(format))
    }

    /// **Turns the light on** for Full-field HD. Call it after the first frame.
    pub fn light_full_field(
        &mut self,
        size: DepthSize,
        brightness: FullFieldBrightness,
    ) -> Result<(), ScanError> {
        self.laser = Some(LaserMode::start_full_field(
            Scanner::connect()?,
            size,
            brightness,
        )?);
        self.skip_waiting_frames();
        Ok(())
    }

    /// Asks for one 1600x1200 frame. Call it after
    /// [`light_full_field`](Self::light_full_field).
    pub fn take_shot(&mut self) -> Result<(), ScanError> {
        self.skip_waiting_frames();
        let laser = self.laser.as_mut();
        Ok(laser.map_or(Ok(()), LaserMode::take_shot)?)
    }

    /// Switches only the light. The other settings stay as they are.
    pub fn set_light(&mut self, is_on: bool) -> Result<(), ScanError> {
        let laser = self.laser.as_mut();
        Ok(laser.map_or(Ok(()), |laser| laser.set_power(is_on))?)
    }

    /// Frames that arrived during set-up have mixed settings.
    fn skip_waiting_frames(&self) {
        while self.stream.next_frame(Duration::ZERO).is_ok() {}
    }

    fn open(is_format: impl Fn(&VideoFormat) -> bool) -> Result<Self, ScanError> {
        let_scanner_rest();
        tracing::info!("opening the camera");
        let format = video_formats(VideoCamera::Stereo)?
            .into_iter()
            .find(is_format)
            .ok_or(VideoError::UnsupportedFormat)?;
        // Made first, so that the scanner also rests after a failed start.
        let closed = Closed;
        Ok(Self {
            laser: None,
            stream: VideoStream::start(VideoCamera::Stereo, &format)?,
            _closed: closed,
        })
    }

    pub fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        self.stream.next_frame(timeout)
    }

    fn set_lamp(&mut self, is_on: bool) -> Result<(), ScanError> {
        let laser = self.laser.as_mut();
        Ok(laser.map_or(Ok(()), |laser| laser.set_lamp(is_on))?)
    }

    /// Every setting sent so far, to keep with a recording.
    pub fn settings(&self) -> Vec<String> {
        let sent = self.laser.iter().flat_map(LaserMode::sent);
        sent.map(ToString::to_string).collect()
    }
}

impl Laser for LaserCamera {
    fn switch(&mut self, is_on: bool) -> Result<(), ScanError> {
        self.set_light(is_on)
    }

    fn next_frame(&mut self, timeout: Duration) -> Result<RawFrame, VideoError> {
        self.stream.next_frame(timeout)
    }
}

/// The scanner during a scan. A pause keeps the camera open if the pictures
/// show that the laser went off, because opening it again takes seconds.
/// Otherwise the camera is closed, which is known to turn the laser off.
/// Markers let the scan continue later, from wherever the scanner is then.
pub struct LiveScanner {
    camera: Option<LaserCamera>,
    setup: LaserSetup,
}

impl LiveScanner {
    /// **Turns the laser on.**
    pub fn start(setup: LaserSetup) -> Result<Self, ScanError> {
        let mut scanner = Self {
            camera: None,
            setup,
        };
        scanner.resume()?;
        Ok(scanner)
    }
}

impl FrameSource for LiveScanner {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>, RecordingError> {
        let camera = self.camera.as_ref().ok_or(VideoError::Ended)?;
        Ok(Some(whole(camera.next_frame(timeout)?)?))
    }
}

/// A failing connection can cut an image short. That must not reach the
/// calculations, because an error there ends the scan.
fn whole(frame: RawFrame) -> Result<RawFrame, VideoError> {
    match StereoFrame::new(&frame) {
        Ok(_) => Ok(frame),
        Err(error) => {
            tracing::warn!(%error, "incomplete image");
            Err(VideoError::Incomplete)
        }
    }
}

impl LiveSource for LiveScanner {
    fn pause(&mut self) -> Result<(), ScanError> {
        let Some(camera) = &mut self.camera else {
            return Ok(());
        };
        // The laser comes first, because the lamp is harmless.
        if laser_check::switch_off(camera)? {
            camera.set_lamp(false)
        } else {
            self.close();
            Ok(())
        }
    }

    fn is_still_off(&mut self) -> Result<bool, ScanError> {
        // Without a camera there is no laser.
        let camera = self.camera.as_mut();
        camera.map_or(Ok(true), laser_check::is_still_off)
    }

    fn resume(&mut self) -> Result<(), ScanError> {
        if let Some(camera) = &mut self.camera {
            camera.set_lamp(true)?;
            camera.switch(true)?;
            // Frames that arrived until now can be dark.
            skip_waiting(camera);
            tracing::info!("the laser is on again");
        } else {
            self.camera = Some(LaserCamera::start(Some(self.setup))?);
        }
        Ok(())
    }

    fn close(&mut self) {
        self.camera = None;
    }

    fn set_brightness(&mut self, level: u32) -> Result<(), ScanError> {
        if level == self.setup.brightness {
            return Ok(());
        }
        let laser = self.camera.as_mut().and_then(|c| c.laser.as_mut());
        if let Some(laser) = laser {
            laser.set_brightness(level)?;
        }
        self.setup.brightness = level;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use device::{STEREO_HEIGHT, STEREO_WIDTH};

    use super::*;

    #[test]
    fn an_incomplete_image_counts_as_a_video_failure() {
        let complete = 2 * STEREO_WIDTH * STEREO_HEIGHT;
        let frame = |bytes| RawFrame {
            number: 0,
            time: Duration::ZERO,
            data: vec![0; bytes],
        };
        assert!(whole(frame(complete)).is_ok());
        for bytes in [0, complete - 1] {
            assert!(matches!(whole(frame(bytes)), Err(VideoError::Incomplete)));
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
