use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use device_api::{CalibrationFiles, Model, RawFrame};

use crate::{
    CALIBRATION_FOLDER, FRAMES_FILE, FRAMES_MAGIC, INFO_FILE, RecordingError, SessionInfo, VERSION,
};

/// Space always left free for Windows and other programs.
const RESERVED_BYTES: u64 = 10_000_000_000;
/// Checking the disk for every frame would be wasteful.
const FRAMES_PER_DISK_CHECK: u64 = 64;

pub struct SessionWriter {
    folder: PathBuf,
    frames: File,
    count: u64,
    bytes: u64,
    reserved: u64,
}

impl SessionWriter {
    /// Creates a session folder for frames of this scanner model.
    pub fn create(
        folder: &Path,
        model: Model,
        settings: Vec<String>,
        temperature: Option<f64>,
        calibration: &CalibrationFiles,
    ) -> Result<Self, RecordingError> {
        Self::with_reserve(
            folder,
            model,
            settings,
            temperature,
            calibration,
            RESERVED_BYTES,
        )
    }

    fn with_reserve(
        folder: &Path,
        model: Model,
        settings: Vec<String>,
        temperature: Option<f64>,
        calibration: &CalibrationFiles,
        reserved: u64,
    ) -> Result<Self, RecordingError> {
        if folder.join(INFO_FILE).exists() || folder.join(FRAMES_FILE).exists() {
            return Err(RecordingError::AlreadyExists);
        }
        let calibration_folder = folder.join(CALIBRATION_FOLDER);
        fs::create_dir_all(&calibration_folder)?;
        check_disk(folder, reserved)?;
        for (name, contents) in calibration.iter() {
            fs::write(calibration_folder.join(name), contents)?;
        }
        let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
        let info = SessionInfo {
            version: VERSION,
            created: since_1970.unwrap_or_default().as_secs(),
            scanner: Some(model.id().to_owned()),
            settings,
            temperature,
        };
        let text = toml::to_string(&info).map_err(|e| RecordingError::Info(e.to_string()))?;
        fs::write(folder.join(INFO_FILE), text)?;
        let mut frames = File::create_new(folder.join(FRAMES_FILE))?;
        frames.write_all(FRAMES_MAGIC)?;
        Ok(Self {
            folder: folder.to_owned(),
            frames,
            count: 0,
            bytes: FRAMES_MAGIC.len() as u64,
            reserved,
        })
    }

    pub fn write(&mut self, frame: &RawFrame) -> Result<(), RecordingError> {
        if self.count.is_multiple_of(FRAMES_PER_DISK_CHECK) {
            check_disk(&self.folder, self.reserved)?;
        }
        let length =
            u32::try_from(frame.data.len()).map_err(|_| RecordingError::Damaged("huge frame"))?;
        let mut header = Vec::with_capacity(crate::RECORD_HEADER);
        header.extend(frame.number.to_le_bytes());
        header.extend((frame.time.as_nanos() as u64).to_le_bytes());
        header.extend(length.to_le_bytes());
        self.frames.write_all(&header)?;
        self.frames.write_all(&frame.data)?;
        self.count += 1;
        self.bytes += (header.len() + frame.data.len()) as u64;
        Ok(())
    }

    pub fn frame_count(&self) -> u64 {
        self.count
    }

    /// Size of the frame file so far.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Makes sure everything has reached the disk.
    pub fn finish(self) -> Result<(), RecordingError> {
        Ok(self.frames.sync_all()?)
    }
}

fn check_disk(folder: &Path, reserved: u64) -> Result<(), RecordingError> {
    let free = fs4::available_space(folder)?;
    if free < reserved {
        return Err(RecordingError::DiskFull {
            free_gb: free / 1_000_000_000,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use device_api::other_scanner::OtherScanner;

    use super::*;

    fn create(folder: &Path, reserved: u64) -> Result<SessionWriter, RecordingError> {
        let files = CalibrationFiles::default();
        SessionWriter::with_reserve(folder, &OtherScanner, vec![], None, &files, reserved)
    }

    #[test]
    fn refuses_to_fill_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let result = create(folder.path(), u64::MAX);
        assert!(matches!(result, Err(RecordingError::DiskFull { .. })));
    }

    #[test]
    fn never_overwrites_a_recording() {
        let folder = tempfile::tempdir().unwrap();
        create(folder.path(), 0).unwrap();
        let again = create(folder.path(), 0);
        assert!(matches!(again, Err(RecordingError::AlreadyExists)));
    }
}
