//! Direct access to 3D scanners over USB. Implements the traits of
//! `device-api`.
//!
//! Everything about one scanner model is in its own folder, and [`MODELS`]
//! lists them all.
//!
//! A command channel can have full rights on the scanner. Each model therefore
//! only reads approved files and sends approved settings, and keeps its commands
//! private. This crate must never accept free-form paths or shell text.

mod metroy_ultra;
mod models;
mod programs;
mod usb;
mod video;

pub use models::{
    MODELS, connect, connect_to, connected_model, default_model, find_scanners, not_connected,
    recorded_model,
};
pub use video::{VideoStream, video_formats};
