//! Merging, meshing and export (epic 10). So far only point clouds.

mod extent;
mod grid;
mod merge;
mod normals;
mod ply;

pub use extent::Extent;
pub use merge::{NO_COLOR, merge};
pub use normals::normals;
pub use ply::{
    Cloud, CloudPoint, ColoredPoint, PlyError, read_ply, write_cloud, write_colored_ply, write_ply,
};
