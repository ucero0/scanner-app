//! Turns stereo laser images into 3D points (epic 6).

mod fit;
mod line;
mod profile;

pub use fit::{LineFit, PlaneFit};
pub use line::{GrayImage, LineSettings, Stroke, StrokePoint, find_strokes};
pub use profile::{Profile, ProfileSettings, build_profile};
