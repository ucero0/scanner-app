//! Small text files beside the log that keep what the user chose between starts
//! (stories U-11 and U-13).

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use engine::library::{self, Kind};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::log_file;

/// In the folder of the log, beside the saved scans.
pub fn place(name: &str) -> PathBuf {
    library::home(Kind::Scan)
        .with_file_name(log_file::FOLDER)
        .join(name)
}

/// `None` when there is no file yet, or when it can't be read. The app starts
/// without it, so a problem only goes to the log.
pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!("{}: {error}", path.display());
            return None;
        }
    };
    toml::from_str(&text)
        .inspect_err(|error| tracing::warn!("{}: {error}", path.display()))
        .ok()
}

/// Writes a second file first and then puts it in the place of the old one, so
/// that a crash leaves one of the two complete.
pub fn write(path: &Path, settings: &impl Serialize) -> Result<()> {
    let text = toml::to_string(settings)?;
    replace(path, &text).with_context(|| format!("could not write {}", path.display()))
}

fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("toml.new");
    let mut file = File::create(&new)?;
    file.write_all(text.as_bytes())?;
    // Otherwise a power cut could leave the new name with nothing in it.
    file.sync_all()?;
    drop(file);
    fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    type Settings = BTreeMap<String, u32>;

    #[test]
    fn a_file_is_replaced_whole_and_nothing_is_left_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("logs").join("a.toml");
        assert_eq!(read::<Settings>(&path), None, "not there yet");
        for value in [1, 2] {
            let settings = Settings::from([("value".to_owned(), value)]);
            write(&path, &settings).unwrap();
            assert_eq!(read(&path), Some(settings));
        }
        let files = fs::read_dir(path.parent().unwrap()).unwrap();
        assert_eq!(files.count(), 1);
    }

    #[test]
    fn an_unfinished_write_leaves_the_old_file_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.toml");
        let settings = Settings::from([("value".to_owned(), 1)]);
        write(&path, &settings).unwrap();
        // As after a crash in the middle.
        fs::write(folder.path().join("a.toml.new"), "val").unwrap();
        assert_eq!(read(&path), Some(settings.clone()));
        write(&path, &settings).unwrap();
        assert_eq!(read(&path), Some(settings));
    }

    #[test]
    fn a_damaged_file_counts_as_none() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.toml");
        for damaged in [&b"value = "[..], b"value = \"text\"", b"\xff\xfe\0"] {
            fs::write(&path, damaged).unwrap();
            assert_eq!(read::<Settings>(&path), None);
        }
    }
}
