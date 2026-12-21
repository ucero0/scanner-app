//! Direct USB access to the Revopoint MetroY Ultra.
//!
//! The HID command channel has full rights on the scanner, so this crate only
//! exposes approved files ([`ReadableFile`]) and approved settings
//! ([`Setting`]). It must never accept free-form paths or shell text.

mod conflict;
mod protocol;
mod reader;
mod scanner;
mod settings;

pub use reader::ReadError;
pub use scanner::{ConnectError, Scanner, ScannerInfo, find_scanners};
pub use settings::{LaserPattern, RegisterWrite, Setting, SettingError};

/// The only files on the scanner that this app may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadableFile {
    /// Stereo calibration, as OpenCV YAML.
    StereoCalibration,
    /// Laser-plane calibration, in a format we have not decoded yet.
    LaserCalibration,
}

impl ReadableFile {
    pub const ALL: [Self; 2] = [Self::StereoCalibration, Self::LaserCalibration];

    pub fn file_name(self) -> &'static str {
        match self {
            Self::StereoCalibration => "camparam.yaml",
            Self::LaserCalibration => "metroExtra.bin",
        }
    }

    fn device_path(self) -> &'static str {
        match self {
            Self::StereoCalibration => "/data/camparam/camparam.yaml",
            Self::LaserCalibration => "/data/camparam/metroExtra.bin",
        }
    }
}
