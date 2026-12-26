//! Keeps a log on disk, so that problems can be examined afterwards.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use engine::library::{self, Kind};
use tracing_subscriber::EnvFilter;

pub const FOLDER: &str = "logs";
const NAME: &str = "scanner.log";
const OLD_NAME: &str = "scanner-old.log";
/// A larger log is set aside at the start, replacing the one before it.
const MAX_BYTES: u64 = 5_000_000;
/// Our own messages, and only problems from the libraries.
const FILTER: &str = "warn,app=info,engine=info,scanning=info,device=info";

/// Adds to the log in a folder beside the saved scans.
pub fn start() -> Result<()> {
    let folder = library::home(Kind::Scan).with_file_name(FOLDER);
    let file = open(&folder).with_context(|| format!("no log in {}", folder.display()))?;
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(FILTER))
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "app started");
    Ok(())
}

/// Also writes the message of a panic to the log, because a release has no
/// terminal that shows it.
pub fn keep_panics() {
    let show = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!("{panic}");
        show(panic);
    }));
}

fn open(folder: &Path) -> std::io::Result<File> {
    fs::create_dir_all(folder)?;
    let path: PathBuf = folder.join(NAME);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        fs::rename(&path, folder.join(OLD_NAME))?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn keeps_old_messages_and_sets_a_large_log_aside() {
        let folder = tempfile::tempdir().unwrap();
        let (new, old) = (folder.path().join(NAME), folder.path().join(OLD_NAME));
        writeln!(open(folder.path()).unwrap(), "one").unwrap();
        writeln!(open(folder.path()).unwrap(), "two").unwrap();
        assert_eq!(fs::read_to_string(&new).unwrap(), "one\ntwo\n");
        let large = File::create(&new).unwrap();
        large.set_len(MAX_BYTES + 1).unwrap();
        drop(large);
        open(folder.path()).unwrap();
        assert_eq!(fs::metadata(&new).unwrap().len(), 0);
        assert_eq!(fs::metadata(&old).unwrap().len(), MAX_BYTES + 1);
    }
}
