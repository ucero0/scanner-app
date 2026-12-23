//! Turns stereo frames into one 3D cloud, afterwards or while they arrive
//! (stories T-04, T-07, U-02, U-03 and X-02 to X-04).

mod camera_images;
mod cloud;
mod control;
mod images;
mod laser_check;
mod lines;
mod live;
mod meter;
mod preview;
mod source;
mod thinning;

use std::io;
use std::path::PathBuf;

use calibration::{CalibrationError, Rectifier};
use device::{CommandError, ConnectError, FrameSizeError, ReadError, VideoError};
use recording::RecordingError;
use thiserror::Error;

pub use camera_images::{CameraImage, CameraImages};
pub use cloud::{Finished, Scan, ScanSettings, View};
pub use control::Control;
pub use images::{board_profiles, dots, laser_profile, laser_sheet, load_rectifier};
pub use lines::Lines;
pub use live::{Outcome, Progress, Update, run_live};
pub use meter::FrameRate;
pub use preview::MapMarker;
pub use recon::{Dot, Stroke};
pub use source::{LaserCamera, LiveScanner, LiveSource, let_scanner_rest};
pub use tracking::MIN_MARKERS;

#[derive(Debug, Error)]
pub enum ScanError {
    #[error(transparent)]
    Recording(#[from] RecordingError),
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error(transparent)]
    Video(#[from] VideoError),
    #[error(transparent)]
    Command(#[from] CommandError),
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error(transparent)]
    Frame(#[from] FrameSizeError),
    #[error(transparent)]
    Calibration(#[from] CalibrationError),
    #[error("the calibration is not text")]
    CalibrationNotText,
    #[error("could not read {path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("the image has the wrong size")]
    ImageSize,
    #[error("the board images gave no 3D points")]
    NoLaserSheet,
    #[error("no frame shows enough markers")]
    NoMarkers,
    #[error("no frame could be tracked")]
    NeverTracked,
    #[error("the markers are not on a plate")]
    NoPlate,
    #[error("the scan was cancelled")]
    Cancelled,
}
