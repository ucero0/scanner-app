//! Turns stereo frames into one 3D cloud, afterwards or while they arrive
//! (stories T-04, T-07 and U-03).

mod cloud;
mod images;
mod live;
mod preview;

use std::io;
use std::path::PathBuf;

use calibration::CalibrationError;
use device::FrameSizeError;
use recording::RecordingError;
use thiserror::Error;

pub use cloud::{Finished, Scan, ScanSettings, View};
pub use images::{board_profiles, dots, laser_profile, laser_sheet, load_rectifier};
pub use live::{Progress, Update, run_live};

#[derive(Debug, Error)]
pub enum ScanError {
    #[error(transparent)]
    Recording(#[from] RecordingError),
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
