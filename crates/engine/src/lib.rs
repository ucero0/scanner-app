//! What a user can do, and in which order it happens (story S-05). The window
//! and the command line only show it. This crate must never depend on an
//! interface library or on real hardware: both come in from the main program.

mod errors;
pub mod library;
mod notice;
mod part_desk;

use std::sync::Arc;

pub use errors::EngineError;
pub use notice::Notice;
pub use part_desk::{Body, Desk, NewScan, News, Task};

/// Tells the program that there is news to ask for. It is called from any
/// thread, so it must not wait for anything.
pub type Wake = Arc<dyn Fn() + Send + Sync>;
