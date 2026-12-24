//! Records raw sessions and replays them (stories P-01 and P-02).
//!
//! A session is a folder:
//! - `session.toml`: format version, scanner model, settings in use, and when it was made
//! - `frames.raw`: every frame, unchanged
//! - `calibration/`: the scanner's calibration files
//!
//! The shots of a turn in Full-field HD have a folder of their own kind, see
//! [`ShotWriter`].
//!
//! Live scans and recordings share [`FrameSource`], so the same code can
//! process both.

mod reader;
mod shots;
mod writer;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use device_api::{RawFrame, VideoError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use reader::{Pace, SessionReader};
pub use shots::{ShotReader, ShotWriter, Stop, turn_of_result};
pub use writer::SessionWriter;

const VERSION: u32 = 1;
const INFO_FILE: &str = "session.toml";
const FRAMES_FILE: &str = "frames.raw";
const CALIBRATION_FOLDER: &str = "calibration";
const FRAMES_MAGIC: &[u8; 8] = b"SCANREC1";
/// Frame number, time in nanoseconds and data length.
const RECORD_HEADER: usize = 8 + 8 + 4;
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum RecordingError {
    #[error("this folder already contains a recording")]
    AlreadyExists,
    #[error("recording stopped: only {free_gb} GB left on the disk")]
    DiskFull { free_gb: u64 },
    #[error("recording version {0} is not supported")]
    Version(u32),
    #[error("this recording comes from a scanner that this version does not know ({0})")]
    UnknownScanner(String),
    #[error("the recording is damaged: {0}")]
    Damaged(&'static str),
    #[error("could not create a new folder {}", path.display())]
    NewFolder { path: PathBuf, source: io::Error },
    #[error("could not use {}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("there are no shots in {}", .0.display())]
    NoShots(PathBuf),
    #[error("could not read session.toml: {0}")]
    Info(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Video(#[from] VideoError),
}

/// Contents of `session.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub version: u32,
    /// Seconds since 1970.
    pub created: u64,
    /// The scanner's model. Older recordings do not have it.
    pub scanner: Option<String>,
    /// Commands sent before recording; empty means start-up defaults.
    pub settings: Vec<String>,
    /// Inside the scanner at the start, in degrees Celsius. Older recordings
    /// do not have it.
    pub temperature: Option<f64>,
}

/// Anything that delivers frames: the scanner or a recording.
pub trait FrameSource {
    /// Returns `None` at the end of a recording.
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>, RecordingError>;
}
