//! Finds saved scans on disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const FOLDER: &str = "scans";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedScan {
    pub path: PathBuf,
    pub name: String,
    changed: SystemTime,
}

/// The `scans` folder next to the program or in a folder above it.
pub fn find_folder() -> Option<PathBuf> {
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    starts.iter().flatten().find_map(|start| {
        let folders = start.ancestors().map(|a| a.join(FOLDER));
        folders.into_iter().find(|f| f.is_dir())
    })
}

/// Saved scans, newest first. Files that can't be examined are left out.
pub fn list(folder: &Path) -> std::io::Result<Vec<SavedScan>> {
    let mut scans: Vec<_> = fs::read_dir(folder)?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let is_scan = path.extension()?.eq_ignore_ascii_case("ply");
            is_scan.then_some(SavedScan {
                name: path.file_stem()?.to_string_lossy().into_owned(),
                changed: entry.metadata().ok()?.modified().ok()?,
                path,
            })
        })
        .collect();
    scans.sort_by(|a, b| b.changed.cmp(&a.changed).then_with(|| a.name.cmp(&b.name)));
    Ok(scans)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn lists_only_scans_with_the_newest_first() {
        let folder = tempfile::tempdir().unwrap();
        for (name, age) in [("old.ply", 100), ("new.PLY", 5), ("picture.png", 1)] {
            let file = fs::File::create(folder.path().join(name)).unwrap();
            let time = SystemTime::now() - Duration::from_secs(age);
            file.set_modified(time).unwrap();
        }
        let names: Vec<_> = list(folder.path())
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["new", "old"]);
        assert!(list(&folder.path().join("missing")).is_err());
    }
}
