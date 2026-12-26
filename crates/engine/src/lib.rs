//! What a user can do, and in which order it happens (story S-05). The window
//! and the command line only show it. This crate must never depend on an
//! interface library or on real hardware: both come in from the main program.

mod command;
mod controller;
mod errors;
#[cfg(test)]
mod fake_scanner;
mod hd_turn;
mod job;
mod joining;
pub mod library;
mod notice;
mod part_desk;
mod session;
mod table;
mod table_scan;
mod updater;

use std::sync::Arc;

pub use command::{
    Command, Effect, HdTurn, Method, PartCommand, RecordingToJoin, Refusal, ScanChoices,
    ScanCommand, ScanLevels, TurntableCommand, UpdateCommand,
};
pub use controller::{Controller, Phase};
pub use errors::EngineError;
pub use job::Source;
pub use joining::JoinNews;
pub use notice::Notice;
pub use part_desk::{Body, Desk, NewScan, News, Turned};
pub use session::{Adding, Event, Session};
pub use table::Table;
pub use table_scan::FULL_TURN;
pub use updater::{UpdatePhase, Updater};

/// Tells the program that there is news to ask for. It is called from any
/// thread, so it must not wait for anything.
pub type Wake = Arc<dyn Fn() + Send + Sync>;
