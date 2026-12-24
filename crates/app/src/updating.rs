//! The update around the window: before it opens and after it is closed (story
//! Q-05).

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use anyhow::{Context, Result, anyhow};
use update::{PUBLIC_KEY, Staged, UpdateError, Updates, Version, Web};

/// Set by `packaging/package.ps1`. A program built by hand never asks for updates.
const IS_RELEASE: bool = option_env!("SCANNER_RELEASE").is_some();

/// What a release needs to replace itself. Also deletes the program before the
/// last update.
pub fn updates(web: Arc<dyn Web>) -> Option<Updates> {
    if !IS_RELEASE {
        return None;
    }
    let program = std::env::current_exe()
        .inspect_err(|error| tracing::warn!("no updates: {error}"))
        .ok()?;
    let version = Version::parse(env!("CARGO_PKG_VERSION"))
        .inspect_err(|error| tracing::warn!("no updates: {error}"))
        .ok()?;
    update::clean_up(&program);
    Some(Updates {
        web,
        program,
        version,
        key: PUBLIC_KEY,
    })
}

/// Why the update failed that this program was started after.
pub fn problem_before() -> Option<anyhow::Error> {
    let problem = update::problem_before()?;
    Some(anyhow!("The update failed: {problem}"))
}

/// Installs what the user chose, and starts the app again. **Waits for the end of
/// the session**, which holds the other end of the channel: then the laser is off,
/// the table stands still and everything is saved.
pub fn finish(installs: &Receiver<Staged>) -> Result<()> {
    let Some(staged) = installs.iter().last() else {
        return Ok(());
    };
    let program = std::env::current_exe().context("the program was not found")?;
    restart(&program, staged.install())
}

/// After a failure, the old program is back in its place and tells why.
fn restart(program: &Path, result: Result<std::path::PathBuf, UpdateError>) -> Result<()> {
    let problem = result.err().map(|error| {
        tracing::error!("the update failed: {error}");
        error.to_string()
    });
    if problem.is_none() {
        tracing::info!("updated, starting again");
    }
    update::restart(program, problem.as_deref()).context("the app could not be started again")
}
