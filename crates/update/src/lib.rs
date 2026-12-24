//! New versions of the app: finds, downloads, checks and installs them (story
//! Q-05, `docs/UPDATES.md`). It follows SolidCraft's updater.
//!
//! Nothing here decides *when* that is allowed: the engine refuses it during a
//! scan. The network comes in through [`Web`].

#[cfg(any(test, feature = "fake-web"))]
pub mod fake_web;
mod install;
mod key;
mod release;
mod verify;
mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use install::{Staged, clean_up, problem_before, restart};
pub use key::PUBLIC_KEY;
pub use release::Release;
pub use semver::Version;
use thiserror::Error;
pub use web::{Web, WebError};

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error(transparent)]
    Web(#[from] WebError),
    #[error("the answer about the newest version can't be read")]
    Answer(#[source] serde_json::Error),
    #[error("version {0} has no download for this app; look at its page")]
    Incomplete(Version),
    #[error("the download is not the published file, so it was deleted; try again later")]
    WrongFile,
    #[error("the version is not signed by the makers of this app, so it was not installed")]
    WrongSignature,
    #[error("the download can't be unpacked")]
    Package(#[from] zip::result::ZipError),
    #[error("the download lacks {0}")]
    MissingFile(&'static str),
    /// Such as in `Program Files`.
    #[error("{} can't be written; download the new version from its page instead", path.display())]
    Folder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cancelled")]
    Cancelled,
}

/// What an update needs to know about this copy of the app.
#[derive(Clone)]
pub struct Updates {
    pub web: Arc<dyn Web>,
    /// The running program, which a new version replaces.
    pub program: PathBuf,
    pub version: Version,
    /// Normally [`PUBLIC_KEY`].
    pub key: Option<&'static str>,
}

impl Updates {
    /// The newest release, if it is newer than this copy. Test versions are never
    /// the newest one.
    pub fn check(&self) -> Result<Option<Release>, UpdateError> {
        let release = Release::latest(&*self.web)?;
        Ok((release.version > self.version).then_some(release))
    }

    /// Downloads a release beside the program and checks it. The program is
    /// still the old one. `progress` gets the bytes so far, and ends the download
    /// by returning false.
    pub fn download(
        &self,
        release: &Release,
        progress: &dyn Fn(u64) -> bool,
    ) -> Result<Staged, UpdateError> {
        let expected = verify::expected_hash(&*self.web, release, self.key)?;
        install::download(&*self.web, release, &self.program, &expected, progress)
    }
}

fn folder_error(path: &Path) -> impl FnOnce(std::io::Error) -> UpdateError {
    let path = path.to_owned();
    move |source| UpdateError::Folder { path, source }
}
