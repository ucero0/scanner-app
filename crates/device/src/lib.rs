//! Direct access to 3D scanners over USB.
//!
//! The app only uses the general types and traits here. Everything about one
//! scanner model is in its own folder, and [`MODELS`] lists them all.
//!
//! A command channel can have full rights on the scanner. Each model therefore
//! only reads approved files and sends approved settings, and keeps its commands
//! private. This crate must never accept free-form paths or shell text.

mod calibration_files;
mod controls;
mod errors;
mod frames;
mod metroy_ultra;
mod model;
mod models;
mod programs;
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
pub use models::{
    MODELS, connect, connected_model, default_model, find_scanners, not_connected, recorded_model,
};
pub use temperature::Temperatures;
pub use usb::{FoundScanner, UsbId};
pub use video::{RawFrame, VideoCamera, VideoError, VideoFormat, VideoStream, video_formats};
