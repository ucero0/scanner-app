//! Loads the scanner's stereo calibration and turns pixels into 3D points
//! (stories C-01 to C-03 and X-01).

mod color;
mod laser_lines;
mod opencv_yaml;
mod rectify;
mod stereo;

pub use color::ColorCalibration;
pub use laser_lines::{LaserLine, LaserLines};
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
    #[error("the calibration is not text")]
    NotText,
    #[error("this calibration belongs to a different scanner")]
    WrongScanner,
}
