//! Scanner position, marker map and refinement (epic 8).

mod locate;
mod map;
mod plate;
mod pose;

pub use locate::{Marker, MarkerSettings, locate_markers};
pub use map::MarkerMap;
pub use plate::Plate;
pub use pose::{MIN_MARKERS, MIN_MARKERS_WHEN_LOST, Pose, find_pose};
