//! Where the frames of a running scan come from.

use std::time::Duration;

use device::{
    LaserMode, LaserPattern, RawFrame, Scanner, StereoFrame, VideoCamera, VideoError, VideoStream,
    video_formats,
};
use recording::{FrameSource, RecordingError, SessionReader};

use crate::ScanError;

/// Windows needs a moment before the first frame.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);
/// What laser mode starts with.
const FULL_BRIGHTNESS: u32 = 255;

/// A source that can be paused.
pub trait LiveSource: FrameSource + Send {
    /// Also called at the end of every scan.
    fn pause(&mut self);
    fn resume(&mut self) -> Result<(), ScanError>;
    fn set_brightness(&mut self, level: u32) -> Result<(), ScanError>;
}

impl LiveSource for SessionReader {
    fn pause(&mut self) {
        self.restart_clock();
    }

    fn resume(&mut self) -> Result<(), ScanError> {
        Ok(())
    }

    /// The laser in a recording can't change any more.
    fn set_brightness(&mut self, _: u32) -> Result<(), ScanError> {
        Ok(())
    }
}

/// The stereo camera with the laser on. Fields drop in order: laser off, then
/// camera off.
pub struct LaserCamera {
    laser: Option<LaserMode>,
    stream: VideoStream,
}

impl LaserCamera {
    /// **Turns the laser on**, even without a pattern. A pattern also changes
    /// the scanner's settings.
    pub fn start(pattern: Option<LaserPattern>) -> Result<Self, ScanError> {
        let format = video_formats(VideoCamera::Stereo)?
            .into_iter()
            .find(StereoFrame::is_format)
            .ok_or(VideoError::UnsupportedFormat)?;
        let mut camera = Self {
            laser: None,
            stream: VideoStream::start(VideoCamera::Stereo, &format)?,
        };
        camera.stream.next_frame(FIRST_FRAME_TIMEOUT)?;
        if let Some(pattern) = pattern {
            camera.laser = Some(LaserMode::start(Scanner::connect()?, pattern)?);
            // Frames that arrived during set-up have mixed settings.
            while camera.stream.next_frame(Duration::ZERO).is_ok() {}
        }
        Ok(camera)
    }

    pub fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        self.stream.next_frame(timeout)
    }

    /// Every setting sent so far, to keep with a recording.
    pub fn settings(&self) -> Vec<String> {
        let sent = self.laser.iter().flat_map(LaserMode::sent);
        sent.map(ToString::to_string).collect()
    }
}

/// The scanner in single-line mode. A pause closes the camera, because only
/// that is known to turn the laser off. Markers let the scan continue later,
/// from wherever the scanner is then.
pub struct LiveScanner {
    camera: Option<LaserCamera>,
    brightness: u32,
}

impl LiveScanner {
    /// **Turns the laser on.**
    pub fn start() -> Result<Self, ScanError> {
        let mut scanner = Self {
            camera: None,
            brightness: FULL_BRIGHTNESS,
        };
        scanner.resume()?;
        Ok(scanner)
    }
}

impl FrameSource for LiveScanner {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>, RecordingError> {
        let camera = self.camera.as_ref().ok_or(VideoError::Ended)?;
        Ok(Some(camera.next_frame(timeout)?))
    }
}

impl LiveSource for LiveScanner {
    fn pause(&mut self) {
        self.camera = None;
    }

    fn resume(&mut self) -> Result<(), ScanError> {
        self.camera = Some(LaserCamera::start(Some(LaserPattern::Single))?);
        let wanted = std::mem::replace(&mut self.brightness, FULL_BRIGHTNESS);
        self.set_brightness(wanted)
    }

    fn set_brightness(&mut self, level: u32) -> Result<(), ScanError> {
        if level == self.brightness {
            return Ok(());
        }
        let laser = self.camera.as_mut().and_then(|c| c.laser.as_mut());
        if let Some(laser) = laser {
            laser.set_brightness(level)?;
        }
        self.brightness = level;
        Ok(())
    }
}
