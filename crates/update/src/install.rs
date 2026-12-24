//! Downloads a release beside the program and puts it in its place.
//!
//! Windows can't delete a running program, but it can rename it. So the old one
//! becomes `.old` and is deleted at the next start.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use zip::ZipArchive;

use crate::verify::Hashing;
use crate::web::WebError;
use crate::{Release, UpdateError, Web, folder_error};

/// The program's name in a release. The installed one may have another.
const PROGRAM: &str = "scanner-app.exe";
/// The only other things that are replaced. Above all, never the user's work.
const TEXTS: [&str; 3] = ["README.txt", "THIRD-PARTY-LICENSES.txt", "licences"];
/// Holds the download, in the same folder as the program so that it is on the same drive.
const STAGING: &str = ".scanner-update";
/// The program has about 23 MB.
const MAX_UNPACKED: u64 = 500 << 20;

/// A checked version, unpacked and ready to take the place of the program.
#[derive(Debug)]
pub struct Staged {
    program: PathBuf,
    staging: PathBuf,
}

struct Counting<'a, W> {
    to: W,
    done: u64,
    progress: &'a dyn Fn(u64) -> bool,
}

impl<W: Write> Write for Counting<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !(self.progress)(self.done) {
            return Err(io::Error::other("cancelled"));
        }
        let written = self.to.write(bytes)?;
        self.done += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

pub(crate) fn download(
    web: &dyn Web,
    release: &Release,
    program: &Path,
    expected_hash: &str,
    progress: &dyn Fn(u64) -> bool,
) -> Result<Staged, UpdateError> {
    let folder = program.parent().unwrap_or(Path::new("."));
    let staged = Staged {
        program: program.to_owned(),
        staging: folder.join(STAGING),
    };
    let result = staged.fill(web, release, expected_hash, progress);
    if let Err(error) = result {
        staged.delete();
        return Err(if progress(0) {
            error
        } else {
            UpdateError::Cancelled
        });
    }
    Ok(staged)
}

impl Staged {
    fn fill(
        &self,
        web: &dyn Web,
        release: &Release,
        expected_hash: &str,
        progress: &dyn Fn(u64) -> bool,
    ) -> Result<(), UpdateError> {
        // From an update that was never finished.
        self.delete();
        fs::create_dir(&self.staging).map_err(folder_error(&self.staging))?;
        let path = self.staging.join("download.zip");
        let file = File::create_new(&path).map_err(folder_error(&path))?;
        let mut file = Hashing::new(Counting {
            to: file,
            done: 0,
            progress,
        });
        web.download(&release.package, release.size, &mut file)?;
        let (file, hash) = file.finish();
        file.to.sync_all().map_err(WebError::Write)?;
        if file.done != release.size || hash != expected_hash {
            return Err(UpdateError::WrongFile);
        }
        drop(file);
        self.unpack(&path)?;
        fs::remove_file(&path).map_err(folder_error(&path))
    }

    fn unpack(&self, package: &Path) -> Result<(), UpdateError> {
        let file = File::open(package).map_err(folder_error(package))?;
        let mut package = ZipArchive::new(file)?;
        let mut left = MAX_UNPACKED;
        for index in 0..package.len() {
            let entry = package.by_index(index)?;
            let Some(name) = entry.enclosed_name().and_then(|n| wanted(&n)) else {
                continue;
            };
            if entry.is_dir() {
                continue;
            }
            let to = self.staging.join(name);
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder).map_err(folder_error(folder))?;
            }
            let mut file = File::create_new(&to).map_err(folder_error(&to))?;
            left -= io::copy(&mut entry.take(left), &mut file).map_err(folder_error(&to))?;
            if left == 0 {
                return Err(UpdateError::WrongFile);
            }
            file.sync_all().map_err(folder_error(&to))?;
        }
        if !self.staging.join(PROGRAM).is_file() {
            return Err(UpdateError::MissingFile(PROGRAM));
        }
        Ok(())
    }

    /// Puts the new version in place. After an error, the old program is still
    /// there under its own name. **Only when the scan is over and the session is
    /// closed.**
    pub fn install(self) -> Result<PathBuf, UpdateError> {
        let result = self.replace();
        self.delete();
        result.map(|()| self.program)
    }

    fn replace(&self) -> Result<(), UpdateError> {
        let folder = self.program.parent().unwrap_or(Path::new("."));
        for name in TEXTS {
            let from = self.staging.join(name);
            if from.exists() {
                copy_all(&from, &folder.join(name))?;
            }
        }
        // The program comes last: everything before can fail without harm.
        let old = old_name(&self.program);
        if old.exists() {
            fs::remove_file(&old).map_err(folder_error(&old))?;
        }
        fs::rename(&self.program, &old).map_err(folder_error(&self.program))?;
        fs::rename(self.staging.join(PROGRAM), &self.program).map_err(|error| {
            if let Err(error) = fs::rename(&old, &self.program) {
                tracing::error!("{} stays under that name: {error}", old.display());
            }
            folder_error(&self.program)(error)
        })
    }

    /// For an update that is no longer wanted.
    pub fn delete(&self) {
        delete(&self.staging, |path| fs::remove_dir_all(path));
    }
}

/// Deletes what an earlier update left beside the program. The old program may
/// still be ending; then the next start deletes it.
pub fn clean_up(program: &Path) {
    delete(&old_name(program), |path| fs::remove_file(path));
    let folder = program.parent().unwrap_or(Path::new("."));
    delete(&folder.join(STAGING), |path| fs::remove_dir_all(path));
}

/// Carries a problem from the program that tried the update to the next one.
const PROBLEM: &str = "SCANNER_UPDATE_PROBLEM";

/// Starts the program anew, in the same folder as now. `problem` is why it is not
/// the new version.
pub fn restart(program: &Path, problem: Option<&str>) -> io::Result<()> {
    let mut command = Command::new(program);
    match problem {
        Some(problem) => command.env(PROBLEM, problem),
        None => command.env_remove(PROBLEM),
    };
    command.spawn().map(|_| ())
}

/// Why the last update failed, if this program was started after one.
pub fn problem_before() -> Option<String> {
    std::env::var(PROBLEM).ok()
}

fn delete(path: &Path, delete: impl FnOnce(&Path) -> io::Result<()>) {
    match delete(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::info!("{} is still there: {error}", path.display()),
    }
}

fn old_name(program: &Path) -> PathBuf {
    let mut name = program.as_os_str().to_owned();
    name.push(".old");
    name.into()
}

/// The path without the folder that holds everything in the package, if it is one
/// of the things that are replaced.
fn wanted(name: &Path) -> Option<PathBuf> {
    let mut parts = name.components();
    parts.next()?;
    let name = parts.as_path();
    let Some(Component::Normal(first)) = name.components().next() else {
        return None;
    };
    let is_wanted = name == Path::new(PROGRAM) || TEXTS.iter().any(|text| first == *text);
    is_wanted.then(|| name.to_owned())
}

fn copy_all(from: &Path, to: &Path) -> Result<(), UpdateError> {
    if from.is_file() {
        return fs::copy(from, to).map(|_| ()).map_err(folder_error(to));
    }
    fs::create_dir_all(to).map_err(folder_error(to))?;
    for entry in fs::read_dir(from).map_err(folder_error(from))? {
        let entry = entry.map_err(folder_error(from))?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use tempfile::TempDir;

    use super::*;
    use crate::fake_web::{FakeWeb, NEW_PROGRAM};
    use crate::{Updates, Version};

    /// An installed copy with the user's work.
    struct Copy {
        folder: TempDir,
        updates: Updates,
    }

    impl Copy {
        fn new(web: FakeWeb) -> Self {
            let folder = tempfile::tempdir().unwrap();
            for (name, content) in [
                ("app/my-scanner.exe", "the old program"),
                ("app/README.txt", "old text"),
                ("app/scans/mine.ply", "scan"),
                ("app/logs/window.toml", "settings"),
                ("app/projects/part-1/project.toml", "part"),
                ("app/recordings/a/session.toml", "recording"),
            ] {
                let path = folder.path().join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            }
            let updates = Updates {
                web: Arc::new(web),
                program: folder.path().join("app").join("my-scanner.exe"),
                version: Version::new(0, 1, 0),
                key: None,
            };
            Self { folder, updates }
        }

        fn download(&self) -> Result<Staged, UpdateError> {
            let release = self.updates.check().unwrap().unwrap();
            self.updates.download(&release, &|_| true)
        }

        /// All files with their contents.
        fn files(&self) -> BTreeMap<String, Vec<u8>> {
            let mut files = BTreeMap::new();
            let mut folders = vec![self.folder.path().to_owned()];
            while let Some(folder) = folders.pop() {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        folders.push(path);
                        continue;
                    }
                    let name = path.strip_prefix(self.folder.path()).unwrap();
                    let name = name.to_string_lossy().replace('\\', "/");
                    files.insert(name, fs::read(path).unwrap());
                }
            }
            files
        }
    }

    #[test]
    fn an_update_replaces_the_program_and_its_texts_and_nothing_else() {
        let copy = Copy::new(FakeWeb::new("0.2.0"));
        let mut expected = copy.files();
        let staged = copy.download().unwrap();
        assert_eq!(copy.files()["app/my-scanner.exe"], b"the old program");

        assert_eq!(staged.install().unwrap(), copy.updates.program);
        for (name, content) in [
            ("app/my-scanner.exe", NEW_PROGRAM),
            ("app/my-scanner.exe.old", b"the old program"),
            ("app/README.txt", b"new text"),
            ("app/licences/egui/LICENSE-MIT", b"new licence"),
        ] {
            expected.insert(name.to_owned(), content.to_vec());
        }
        assert_eq!(copy.files(), expected);

        clean_up(&copy.updates.program);
        expected.remove("app/my-scanner.exe.old");
        assert_eq!(copy.files(), expected);
    }

    #[test]
    fn a_wrong_download_is_deleted_and_changes_nothing() {
        let mut damaged = FakeWeb::new("0.2.0");
        damaged.damage_package();
        let mut longer = FakeWeb::new("0.2.0");
        longer.change_answer("\"size\":", "\"size\":1");
        let without_program = FakeWeb::with_files("0.2.0", &[("a/README.txt", b"text")]);
        for (web, is_expected) in [
            (
                damaged,
                (|e| matches!(e, UpdateError::WrongFile)) as fn(&_) -> bool,
            ),
            (longer, |e| matches!(e, UpdateError::WrongFile)),
            (without_program, |e| {
                matches!(e, UpdateError::MissingFile(_))
            }),
        ] {
            let copy = Copy::new(web);
            let before = copy.files();
            let error = copy.download().unwrap_err();
            assert!(is_expected(&error), "{error}");
            assert_eq!(copy.files(), before);
        }
    }

    #[test]
    fn with_a_key_an_unsigned_release_is_refused() {
        let mut copy = Copy::new(FakeWeb::new("0.2.0"));
        copy.updates.key = Some("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3");
        let result = copy.download();
        assert!(matches!(result, Err(UpdateError::WrongSignature)));
    }

    #[test]
    fn a_cancelled_download_leaves_nothing() {
        let copy = Copy::new(FakeWeb::new("0.2.0"));
        let before = copy.files();
        let release = copy.updates.check().unwrap().unwrap();
        let calls = Cell::new(0);
        let result = copy.updates.download(&release, &|_| {
            calls.set(calls.get() + 1);
            calls.get() < 5
        });
        assert!(matches!(result, Err(UpdateError::Cancelled)));
        assert_eq!(copy.files(), before);
    }

    #[test]
    fn the_old_program_stays_when_the_new_one_cannot_take_its_place() {
        let copy = Copy::new(FakeWeb::new("0.2.0"));
        let staged = copy.download().unwrap();
        fs::remove_file(staged.staging.join(PROGRAM)).unwrap();
        assert!(matches!(staged.install(), Err(UpdateError::Folder { .. })));
        assert_eq!(copy.files()["app/my-scanner.exe"], b"the old program");
        assert!(!copy.files().contains_key("app/my-scanner.exe.old"));
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_told() {
        let mut copy = Copy::new(FakeWeb::new("0.2.0"));
        copy.updates.program = copy.folder.path().join("missing").join("app.exe");
        assert!(matches!(copy.download(), Err(UpdateError::Folder { .. })));
    }

    #[test]
    fn only_a_newer_version_is_offered() {
        for (newest, is_offered) in [
            ("0.1.0", false),
            ("0.0.9", false),
            ("0.1.1", true),
            ("0.10.0", true),
        ] {
            let copy = Copy::new(FakeWeb::new(newest));
            assert_eq!(
                copy.updates.check().unwrap().is_some(),
                is_offered,
                "{newest}"
            );
        }
    }
}
