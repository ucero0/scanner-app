//! Direct USB access to the Revopoint MetroY Ultra.
//!
//! The HID command channel has full rights on the scanner, so this crate only
//! exposes approved files ([`ReadableFile`]) and approved settings
//! ([`Setting`]). It must never accept free-form paths or shell text.

mod color_frame;
mod conflict;
mod depth_frame;
mod laser;
mod protocol;
mod reader;
mod scanner;
mod settings;
mod stereo_frame;
mod temperature;
mod video;

pub use color_frame::ColorFrame;
pub use depth_frame::{DepthFrame, DepthSize, InfraredImage};
pub use laser::{CommandError, FullFieldBrightness, LaserMode, LaserSetup, Surface};
pub use reader::ReadError;
pub use scanner::{ConnectError, Scanner, ScannerInfo, find_scanners};
pub use settings::{LaserPattern, RegisterWrite, Setting, SettingError};
pub use stereo_frame::{FrameSizeError, STEREO_HEIGHT, STEREO_WIDTH, StereoFrame};
pub use temperature::Temperatures;
pub use video::{RawFrame, VideoCamera, VideoError, VideoFormat, VideoStream, video_formats};

/// The only files on the scanner that this app may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadableFile {
    /// Stereo calibration, as OpenCV YAML.
    StereoCalibration,
    /// Where each laser line of the cross and parallel patterns shines.
    LaserCalibration,
    /// Temperature during calibration, as JSON.
    CalibrationTemperature,
    /// Focal length and centre of the colour camera. The user approved this
    /// file and the next two on 2026-12-23.
    ColorCamera,
    /// Lens distortion of the colour camera.
    ColorDistortion,
    /// Position of the colour camera, seen from the left infrared camera.
    ColorPosition,
}

impl ReadableFile {
    /// The files every recording needs.
    pub const CALIBRATION: [Self; 2] = [Self::StereoCalibration, Self::LaserCalibration];

    /// The files needed to give points a colour.
    pub const COLOR_CALIBRATION: [Self; 3] = [
        Self::ColorCamera,
        Self::ColorDistortion,
        Self::ColorPosition,
    ];

    pub fn file_name(self) -> &'static str {
        match self {
            Self::StereoCalibration => "camparam.yaml",
            Self::LaserCalibration => "metroExtra.bin",
            Self::CalibrationTemperature => "calibTemperature.json",
            Self::ColorCamera => "Prgb.bin",
            Self::ColorDistortion => "Distort.bin",
            Self::ColorPosition => "LC_RT.bin",
        }
    }

    fn device_path(self) -> &'static str {
        match self {
            Self::StereoCalibration => "/data/camparam/camparam.yaml",
            Self::LaserCalibration => "/data/camparam/metroExtra.bin",
            Self::CalibrationTemperature => "/data/camparam/calibTemperature.json",
            Self::ColorCamera => "/data/camparam/Prgb.bin",
            Self::ColorDistortion => "/data/camparam/Distort.bin",
            Self::ColorPosition => "/data/camparam/LC_RT.bin",
        }
    }
}
