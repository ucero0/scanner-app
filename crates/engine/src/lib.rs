//! What a user can do, and in which order it happens (story S-05). The window
//! and the command line only show it. This crate must never depend on an
//! interface library or on real hardware: both come in from the main program.

mod controller;
mod errors;
#[cfg(test)]
mod fake_scanner;
mod job;
pub mod library;
mod notice;
mod part_desk;
mod table;
mod table_scan;

use std::sync::Arc;

pub use controller::{Controller, Phase};
pub use errors::EngineError;
pub use job::{Message, Source};
pub use notice::Notice;
pub use part_desk::{Body, Desk, NewScan, News, Task};
pub use table::Table;
pub use table_scan::FULL_TURN;

/// Tells the program that there is news to ask for. It is called from any
/// thread, so it must not wait for anything.
pub type Wake = Arc<dyn Fn() + Send + Sync>;
