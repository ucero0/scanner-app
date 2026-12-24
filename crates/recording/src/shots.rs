//! Keeps the shots of a full turn in Full-field HD (story H-03).
//!
//! A turn is a folder:
//! - the scanner's calibration files, and `scanner.txt` with its model
//! - `00-shot.bin`, `00-photo.nv12`, `01-shot.bin` and so on: every stop,
//!   unchanged
//! - `scan.ply`: the joined shots

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use device_api::{CalibrationFiles, CalibrationPart, Model, RawFrame};

use crate::RecordingError;

/// Holds the id of the scanner's model. Folders from before 2026-12-24 don't have
/// it.
const MODEL_FILE: &str = "scanner.txt";
const RESULT_FILE: &str = "scan.ply";

/// One stop of the turntable.
#[derive(Debug, PartialEq)]
pub struct Stop {
    pub shot: RawFrame,
    pub photo: RawFrame,
}

pub struct ShotWriter {
    folder: PathBuf,
}

impl ShotWriter {
    /// Refuses a folder that exists, because it may hold an earlier turn.
    pub fn create(folder: &Path) -> Result<Self, RecordingError> {
        let parent = folder.parent().map_or(Ok(()), fs::create_dir_all);
        let created = parent.and_then(|()| fs::create_dir(folder));
        created.map_err(|source| RecordingError::NewFolder {
            path: folder.to_owned(),
            source,
        })?;
        Ok(Self {
            folder: folder.to_owned(),
        })
    }

    pub fn write_scanner(
        &self,
        model: Model,
        calibration: &CalibrationFiles,
    ) -> Result<(), RecordingError> {
        for (name, data) in calibration.iter() {
            write(&self.folder.join(name), data)?;
        }
        write(&self.folder.join(MODEL_FILE), model.id().as_bytes())
    }

    /// `stop` counts from 0.
    pub fn write_shot(&self, stop: u32, shot: &RawFrame) -> Result<(), RecordingError> {
        write(&shot_path(&self.folder, stop), &shot.data)
    }

    pub fn write_photo(&self, stop: u32, photo: &RawFrame) -> Result<(), RecordingError> {
        write(&photo_path(&self.folder, stop), &photo.data)
    }
}

pub struct ShotReader {
    folder: PathBuf,
    model: Model,
}

impl ShotReader {
    /// `find_model` gets the model's id from the folder. Older ones don't have
    /// one.
    pub fn open(
        folder: &Path,
        find_model: impl FnOnce(Option<&str>) -> Option<Model>,
    ) -> Result<Self, RecordingError> {
        let path = folder.join(MODEL_FILE);
        let id = path.exists().then(|| fs::read_to_string(&path)).transpose();
        let id = id.map_err(|source| RecordingError::File { path, source })?;
        let unknown = || RecordingError::UnknownScanner(id.clone().unwrap_or_default());
        Ok(Self {
            folder: folder.to_owned(),
            model: find_model(id.as_deref()).ok_or_else(unknown)?,
        })
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn calibration(
        &self,
        parts: &[CalibrationPart],
    ) -> Result<CalibrationFiles, RecordingError> {
        self.model
            .collect_files(parts, |name| read(&self.folder.join(name)))
    }

    /// All complete stops. A turn that was interrupted can end with a shot
    /// without its photo, which is left out.
    pub fn stops(&self) -> Result<Vec<Stop>, RecordingError> {
        let frame = |stop: u32, path: &Path| -> Result<_, RecordingError> {
            Ok(RawFrame {
                number: stop.into(),
                time: Duration::ZERO,
                data: read(path)?,
            })
        };
        let stops = (0..)
            .map(|stop| {
                let shot = shot_path(&self.folder, stop);
                (stop, shot, photo_path(&self.folder, stop))
            })
            .take_while(|(_, shot, photo)| shot.exists() && photo.exists())
            .map(|(stop, shot, photo)| {
                Ok(Stop {
                    shot: frame(stop, &shot)?,
                    photo: frame(stop, &photo)?,
                })
            })
            .collect::<Result<Vec<_>, RecordingError>>()?;
        if stops.is_empty() {
            return Err(RecordingError::NoShots(self.folder.clone()));
        }
        Ok(stops)
    }

    /// Where the joined shots belong.
    pub fn result_path(&self) -> PathBuf {
        self.folder.join(RESULT_FILE)
    }
}

/// The folder of the turn whose joined shots are in this file. `None` for any
/// other file.
pub fn turn_of_result(path: &Path) -> Option<&Path> {
    let folder = path.parent()?;
    let is_result = path.file_name()? == RESULT_FILE && shot_path(folder, 0).is_file();
    is_result.then_some(folder)
}

fn shot_path(folder: &Path, stop: u32) -> PathBuf {
    folder.join(format!("{stop:02}-shot.bin"))
}

fn photo_path(folder: &Path, stop: u32) -> PathBuf {
    folder.join(format!("{stop:02}-photo.nv12"))
}

fn read(path: &Path) -> Result<Vec<u8>, RecordingError> {
    fs::read(path).map_err(|source| RecordingError::File {
        path: path.to_owned(),
        source,
    })
}

fn write(path: &Path, data: &[u8]) -> Result<(), RecordingError> {
    fs::write(path, data).map_err(|source| RecordingError::File {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use device_api::ScannerModel;
    use device_api::other_scanner::{OtherScanner, recorded_model};

    use super::*;

    fn frame(stop: u32, value: u8) -> RawFrame {
        RawFrame {
            number: stop.into(),
            time: Duration::ZERO,
            data: vec![value; 10],
        }
    }

    #[test]
    fn a_turn_comes_back_without_its_unfinished_stop() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("turn");
        let writer = ShotWriter::create(&folder).unwrap();
        let files = CalibrationFiles::from_iter([("cameras.txt", b"test".to_vec())]);
        writer.write_scanner(&OtherScanner, &files).unwrap();
        let open = || ShotReader::open(&folder, recorded_model).unwrap();
        assert!(matches!(open().stops(), Err(RecordingError::NoShots(_))));

        for stop in 0..3 {
            writer.write_shot(stop, &frame(stop, 1)).unwrap();
            if stop < 2 {
                writer.write_photo(stop, &frame(stop, 2)).unwrap();
            }
        }
        let expected = [0, 1].map(|stop| Stop {
            shot: frame(stop, 1),
            photo: frame(stop, 2),
        });
        assert_eq!(open().stops().unwrap(), expected);
        let read = open().calibration(&[CalibrationPart::Stereo]).unwrap();
        assert_eq!(read.get("cameras.txt").unwrap(), b"test");
        assert_eq!(open().model().id(), OtherScanner.id());
        assert_eq!(open().result_path(), folder.join("scan.ply"));

        let again = ShotWriter::create(&folder);
        assert!(matches!(again, Err(RecordingError::NewFolder { .. })));
    }

    #[test]
    fn an_older_turn_opens_but_not_one_of_an_unknown_scanner() {
        let folder = tempfile::tempdir().unwrap();
        assert!(ShotReader::open(folder.path(), recorded_model).is_ok());
        fs::write(folder.path().join(MODEL_FILE), "strange").unwrap();
        let result = ShotReader::open(folder.path(), recorded_model);
        assert!(matches!(result, Err(RecordingError::UnknownScanner(id)) if id == "strange"));
    }
}
