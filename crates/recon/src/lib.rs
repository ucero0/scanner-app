//! Turns stereo laser images into 3D points (epic 6).

mod crossed;
mod dots;
mod fit;
mod grid;
mod line;
mod local_planes;
mod many_lines;
mod profile;

pub use dots::{Dot, DotKind, erase_dots, find_dots};
pub use fit::{LineFit, PlaneFit};
pub use grid::GridFit;
pub use line::{GrayImage, LineSettings, Stroke, StrokePoint, find_strokes};
pub use local_planes::local_planes;
pub use many_lines::build_many_lines;
pub use profile::{Profile, ProfileSettings, build_profile};
