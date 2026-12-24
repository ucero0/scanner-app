use std::error::Error as StdError;
use std::path::PathBuf;

use fusion::PlyError;
use part::PartError;
use recording::RecordingError;
use scanning::ScanError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Part(#[from] PartError),
    #[error(transparent)]
    Recording(#[from] RecordingError),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error("there is nothing to save")]
    NothingToSave,
    #[error(transparent)]
    Save(PlyError),
    #[error("could not open {}", path.display())]
    Cloud { path: PathBuf, source: PlyError },
    /// The change is saved, so what was done must not get lost.
    #[error("{done} But the view is not up to date")]
    NotShown {
        done: String,
        source: Box<EngineError>,
    },
}

impl EngineError {
    /// With all causes, for the user.
    pub fn whole_text(&self) -> String {
        let mut text = self.to_string();
        let mut cause = self.source();
        while let Some(error) = cause {
            text.push_str(&format!(": {error}"));
            cause = error.source();
        }
        text
    }
}
