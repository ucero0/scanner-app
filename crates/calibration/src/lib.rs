//! Loads the scanner's stereo calibration and turns pixels into 3D points
//! (stories C-01 to C-03).

mod opencv_yaml;
mod rectify;
mod stereo;

pub use rectify::Rectifier;
pub use stereo::{Camera, StereoCalibration};

use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum CalibrationError {
    #[error("line {line}: {problem}")]
    Syntax { line: usize, problem: &'static str },
    #[error("the calibration has no \"{0}\"")]
    Missing(&'static str),
    #[error("the calibration value \"{0}\" is not valid")]
    Invalid(&'static str),
    #[error("this calibration belongs to a different scanner")]
    WrongScanner,
}
