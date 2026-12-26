//! Finds saved scans, recordings and parts on disk.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use device_api::Model;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Scan,
    Recording,
    Part,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        let is_scan = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ply"));
        if is_scan {
            return Some(Self::Scan);
        }
        if path.join("session.toml").is_file() {
            return Some(Self::Recording);
        }
        part::is_part(path).then_some(Self::Part)
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Scan => "scans",
            Self::Recording => "recordings",
            Self::Part => "projects",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    changed: SystemTime,
}

/// Beside an installed program, with the path of the work folder that the user
/// chose. `packaging/installer.iss` writes it.
const WORK_FOLDER: &str = "work-folder.txt";

/// `None` for a program that was not installed.
fn work_folder(program: &Path) -> Option<PathBuf> {
    let file = program.with_file_name(WORK_FOLDER);
    let text = fs::read_to_string(&file)
        .inspect_err(|error| {
            if error.kind() != ErrorKind::NotFound {
                tracing::warn!("{}: {error}", file.display());
            }
        })
        .ok()?;
    let folder = PathBuf::from(text.trim());
    folder.is_absolute().then_some(folder)
}

fn installed_work_folder() -> Option<PathBuf> {
    work_folder(&std::env::current_exe().ok()?)
}

/// In the work folder of an installed program. Otherwise the folder next to the
/// program, or in a folder above it.
pub fn find_folder(kind: Kind) -> Option<PathBuf> {
    if let Some(work) = installed_work_folder() {
        return Some(work.join(kind.folder())).filter(|f| f.is_dir());
    }
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    starts.iter().flatten().find_map(|start| {
        let mut folders = start.ancestors().map(|a| a.join(kind.folder()));
        folders.find(|f| f.is_dir())
    })
}

/// Where new things of this kind are saved. A new folder goes beside the scans.
pub fn home(kind: Kind) -> PathBuf {
    if let Some(work) = installed_work_folder() {
        return work.join(kind.folder());
    }
    find_folder(kind).unwrap_or_else(|| {
        let scans = find_folder(Kind::Scan);
        scans.unwrap_or_default().with_file_name(kind.folder())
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

/// A PLY file that does not exist yet: name.ply, name-2.ply and so on.
pub fn free_name(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(format!("{name}.ply"));
    let others = (2..).map(|i: u32| folder.join(format!("{name}-{i}.ply")));
    let mut names = std::iter::once(first.clone()).chain(others);
    names.find(|path| !path.exists()).unwrap_or(first)
}

/// A folder that does not exist yet, for a part or for a turn in HD: part-1,
/// part-2 or hd-1, hd-2 and so on.
pub fn free_folder(folder: &Path, kind: Kind) -> PathBuf {
    let name = if kind == Kind::Part { "part" } else { "hd" };
    let mut number = 1;
    loop {
        let free = folder.join(format!("{name}-{number}"));
        if !free.exists() {
            return free;
        }
        number += 1;
    }
}

/// The board images among the recordings that show where the single line shines.
/// Their folder names contain the date, so the last one is the newest.
pub fn laser_images(recordings: &Path, model: Model) -> Option<PathBuf> {
    let neighbours = fs::read_dir(recordings).ok()?.flatten();
    let images = neighbours.map(|entry| entry.path().join(model.single_line_images()));
    images.filter(|path| path.is_dir()).max()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use device_api::other_scanner::OtherScanner;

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
    fn an_installed_program_has_the_work_folder_that_was_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("scanner-app.exe");
        let write = |text: &str| fs::write(folder.path().join(WORK_FOLDER), text).unwrap();
        assert_eq!(work_folder(&program), None);
        let work = folder.path().join("Wörk folder");
        write(&format!("{}\r\n", work.display()));
        assert_eq!(work_folder(&program), Some(work));
        for wrong in ["", "scans"] {
            write(wrong);
            assert_eq!(work_folder(&program), None);
        }
    }

    #[test]
    fn a_new_part_never_gets_the_folder_of_another_one() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(
            free_folder(folder.path(), Kind::Part),
            folder.path().join("part-1")
        );
        for name in ["part-1", "part-3"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        assert_eq!(
            free_folder(folder.path(), Kind::Part),
            folder.path().join("part-2")
        );
    }

    #[test]
    fn recordings_and_their_laser_images_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        for name in ["first", "calibration-1/board", "empty"] {
            fs::create_dir_all(place(name)).unwrap();
        }
        fs::write(place("first/session.toml"), "").unwrap();
        let found = list(folder.path(), Kind::Recording).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, place("first"));
        let images = laser_images(folder.path(), &OtherScanner).unwrap();
        assert!(images.starts_with(place("calibration-1")));
    }
}
