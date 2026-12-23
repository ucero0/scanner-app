//! Finds saved scans and recordings on disk.

use std::fs;
use std::path::{Path, PathBuf};

use scanning::Choice;
use std::time::SystemTime;

/// Board images inside a copy of Revo Scan's calibration. They show where the
/// single line shines.
const LASER_IMAGES: &str = "laserPlane/imgD3";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Scan,
    Recording,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        let is_scan = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ply"));
        if is_scan {
            return Some(Self::Scan);
        }
        let is_recording = path.join("session.toml").is_file();
        is_recording.then_some(Self::Recording)
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Scan => "scans",
            Self::Recording => "recordings",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    changed: SystemTime,
}

/// The folder next to the program, or in a folder above it.
pub fn find_folder(kind: Kind) -> Option<PathBuf> {
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    starts.iter().flatten().find_map(|start| {
        let mut folders = start.ancestors().map(|a| a.join(kind.folder()));
        folders.find(|f| f.is_dir())
    })
}

/// Everything of one kind, newest first. Files that can't be examined are left
/// out.
pub fn list(folder: &Path, kind: Kind) -> std::io::Result<Vec<Entry>> {
    let mut entries: Vec<_> = fs::read_dir(folder)?
        .flatten()
        .filter(|entry| Kind::of(&entry.path()) == Some(kind))
        .filter_map(|entry| {
            let path = entry.path();
            Some(Entry {
                name: path.file_stem()?.to_string_lossy().into_owned(),
                changed: entry.metadata().ok()?.modified().ok()?,
                path,
            })
        })
        .collect();
    entries.sort_by(|a, b| b.changed.cmp(&a.changed).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

/// Added to the name of a file that has only the closest points.
const CLOSEST: &str = "-closest";

/// Where to save a scan: with all points, or with only the closest ones.
pub fn scan_file(folder: &Path, name: &str, choice: Choice) -> PathBuf {
    let ending = match choice {
        Choice::All => "",
        Choice::Closest => CLOSEST,
    };
    folder.join(format!("{name}{ending}.ply"))
}

/// The name, or the name with the first number that no saved scan uses. Both
/// files must be free, so that they can share the name.
pub fn free_name(folder: &Path, name: &str) -> String {
    let numbered = (2..).map(|number| format!("{name}-{number}"));
    let is_free = |name: &String| {
        [Choice::All, Choice::Closest]
            .iter()
            .all(|&choice| !scan_file(folder, name, choice).exists())
    };
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(is_free)
        .expect("the numbers never end")
}

/// The laser images among the recordings. Their folder names contain the date,
/// so the last one is the newest.
pub fn laser_images(recordings: &Path) -> Option<PathBuf> {
    let neighbours = fs::read_dir(recordings).ok()?.flatten();
    let images = neighbours.map(|entry| entry.path().join(LASER_IMAGES));
    images.filter(|path| path.is_dir()).max()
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
        let names: Vec<_> = list(folder.path(), Kind::Scan)
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["new", "old"]);
        assert!(list(&folder.path().join("missing"), Kind::Scan).is_err());
    }

    #[test]
    fn recordings_and_their_laser_images_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        for name in ["first", "calibration-1/laserPlane/imgD3", "empty"] {
            fs::create_dir_all(place(name)).unwrap();
        }
        fs::write(place("first/session.toml"), "").unwrap();
        let found = list(folder.path(), Kind::Recording).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, place("first"));
        let images = laser_images(folder.path()).unwrap();
        assert!(images.starts_with(place("calibration-1")));
    }
}
