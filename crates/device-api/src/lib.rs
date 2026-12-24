//! What the app needs from a scanner, whatever its model and connection: the
//! traits, and the general frames, settings and errors.
//!
//! The `device` crate implements this for real scanners. This crate must never
//! depend on USB, Windows or one scanner model.

mod calibration_files;
mod controls;
mod errors;
mod frames;
mod model;
#[cfg(feature = "other-scanner")]
pub mod other_scanner;
mod scanners;
mod temperature;
mod usb;
mod video;

pub use calibration_files::CalibrationFiles;
pub use controls::{Button, DepthSize, FullFieldBrightness, LaserPattern, LaserSetup, Surface};
pub use errors::{CommandError, ConnectError, ReadError};
pub use frames::{DepthFrame, FrameSizeError, Photo, StereoFrame};
pub use model::{
    ButtonWatcher, CalibrationPart, FullField, Model, Scanner, ScannerLight, ScannerModel,
    WorkingDistance,
};
pub use scanners::{Scanners, Video};
pub use temperature::Temperatures;
pub use usb::{FoundScanner, UsbId};
pub use video::{RawFrame, VideoCamera, VideoError, VideoFormat};
