use std::error::Error as StdError;
use std::path::PathBuf;

use fusion::PlyError;
use part::PartError;
use recording::RecordingError;
use scanning::ScanError;
use thiserror::Error;
use turntable::TurntableError;
use update::UpdateError;

use crate::Refusal;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Part(#[from] PartError),
    #[error(transparent)]
    Recording(#[from] RecordingError),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Table(#[from] TurntableError),
    #[error(transparent)]
    Update(#[from] UpdateError),
    #[error("the table is turning, started by another program; stop it first")]
    TableTurning,
    #[error("the turntable stopped before the end of its step")]
    StepNotFinished,
    #[error("nothing is on the plate, so there is nothing to save")]
    NothingOnPlate,
    #[error("the calculations stopped early")]
    StoppedEarly,
    #[error(transparent)]
    Refused(#[from] Refusal),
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
    /// With all causes, as a sentence for the user.
    pub fn sentence(&self) -> String {
        let text = self.whole_text() + ".";
        let mut letters = text.chars();
        let first = letters.next().map(|l| l.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    }

    /// With all causes, to put into another text.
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
