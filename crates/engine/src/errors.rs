use std::error::Error as StdError;
use std::path::PathBuf;

use fusion::PlyError;
use part::PartError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Part(#[from] PartError),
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
