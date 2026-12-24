//! Turns stereo frames into one 3D cloud, afterwards or while they arrive
//! (stories T-04, T-07, U-02, U-03 and X-02 to X-04).

mod batches;
mod blending;
mod camera_images;
mod cloud;
mod color_camera;
mod coloring;
mod control;
mod depth_edges;
mod depth_scan;
mod distance;
#[cfg(test)]
mod fake_scanners;
mod images;
mod laser_check;
mod lines;
mod live;
mod meter;
mod photo_coloring;
mod preview;
mod shot_preview;
mod shots;
mod source;
mod standby;
mod thinning;

use std::io;
use std::path::PathBuf;

use calibration::CalibrationError;
use device_api::{CommandError, ConnectError, FrameSizeError, ReadError, VideoError};
use recording::RecordingError;
use thiserror::Error;

pub use batches::process_all;
pub use calibration::Rectifier;
pub use camera_images::{CameraImage, CameraImages};
pub use cloud::{Finished, PlacedPoint, Placement, Scan, ScanSettings, View};
pub use color_camera::ColorCamera;
pub use coloring::Colored;
pub use control::{Control, Light};
pub use depth_scan::{DepthCalibration, JoinedShots, full_field, join_shots};
pub use distance::{Distance, DistanceRange, Target};
pub use images::{
    board_profiles, dots, laser_profile, laser_sheet, load_rectifier, recorded_rectifier,
};
pub use lines::Lines;
pub use live::{News, Outcome, Progress, Update, run_live};
pub use meter::FrameRate;
pub use photo_coloring::{PhotoColored, color_with_photos, join_with_laser};
pub use preview::MapMarker;
pub use recon::{Dot, Stroke};
pub use shot_preview::{Picture, ShotPreview, ShotUpdate};
pub use shots::{ShotCamera, ShotNews, Shots, Watcher};
pub use source::{LaserCamera, LiveScanner, LiveSource};
pub use standby::Standby;
pub use tracking::{MIN_MARKERS, MIN_MARKERS_WHEN_LOST};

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
    #[error("the {0} has no Full-field HD")]
    NoFullField(&'static str),
    #[error("could not read {path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("could not use the colour camera")]
    ColorCamera(#[source] VideoError),
    #[error("the scanner did not answer {0} shots; start again")]
    ShotsUnanswered(u32),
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
    #[error(
        "the turn in HD shows other markers than the laser scan; both need the same marker plate"
    )]
    DifferentMarkers,
    #[error("the pictures show that the laser is still on, so the camera was closed")]
    LaserStaysOn,
    #[error("the scan was cancelled")]
    Cancelled,
}

impl ScanError {
    /// Whether the scanner or its video failed (story D-06). The scan can then
    /// go on once the scanner is back. Never true for a recording's own errors.
    pub(crate) fn is_scanner_loss(&self) -> bool {
        matches!(
            self,
            Self::Video(_)
                | Self::Recording(RecordingError::Video(_))
                | Self::Connect(_)
                | Self::Command(CommandError::Link(_))
                | Self::Read(_)
                | Self::Frame(_)
        )
    }
}

/// The geometry of an example calibration.
#[cfg(test)]
fn test_rectifier() -> Rectifier {
    let text = include_str!("../../calibration/testdata/example-camparam.yaml");
    let calibration = calibration::StereoCalibration::from_yaml(text).unwrap();
    Rectifier::new(&calibration).unwrap()
}
