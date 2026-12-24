use std::fs::{self, File};
use std::io::{BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use device_api::{CalibrationFiles, CalibrationPart, Model, RawFrame};

use crate::{
    CALIBRATION_FOLDER, FRAMES_FILE, FRAMES_MAGIC, FrameSource, INFO_FILE, MAX_FRAME_BYTES,
    RECORD_HEADER, RecordingError, SessionInfo, VERSION,
};

/// How fast a recording plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// With the original timing.
    RealTime,
    /// As fast as frames are requested; also used to go frame by frame.
    OnRequest,
}

pub struct SessionReader {
    folder: PathBuf,
    info: SessionInfo,
    model: Model,
    frames: BufReader<File>,
    pace: Pace,
    /// When playback started, and the time of its first frame.
    started: Option<(Instant, Duration)>,
}

impl SessionReader {
    /// `find_model` gets the model's id from the recording. Older recordings
    /// don't have one.
    pub fn open(
        folder: &Path,
        pace: Pace,
        find_model: impl FnOnce(Option<&str>) -> Option<Model>,
    ) -> Result<Self, RecordingError> {
        let text = fs::read_to_string(folder.join(INFO_FILE))?;
        let info: SessionInfo =
            toml::from_str(&text).map_err(|e| RecordingError::Info(e.to_string()))?;
        if info.version != VERSION {
            return Err(RecordingError::Version(info.version));
        }
        let id = info.scanner.as_deref();
        let unknown = || RecordingError::UnknownScanner(id.unwrap_or_default().to_owned());
        let model = find_model(id).ok_or_else(unknown)?;
        let mut frames = BufReader::new(File::open(folder.join(FRAMES_FILE))?);
        let mut magic = [0; FRAMES_MAGIC.len()];
        if !fill(&mut frames, &mut magic)? || &magic != FRAMES_MAGIC {
            return Err(RecordingError::Damaged("frames.raw has the wrong header"));
        }
        Ok(Self {
            folder: folder.to_owned(),
            info,
            model,
            frames,
            pace,
            started: None,
        })
    }

    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Continues from now on after a break, without rushing to catch up.
    pub fn restart_clock(&mut self) {
        self.started = None;
    }

    /// The scanner that the frames come from.
    pub fn model(&self) -> Model {
        self.model
    }

    /// Reads calibration files that were saved with the session.
    pub fn calibration(
        &self,
        parts: &[CalibrationPart],
    ) -> Result<CalibrationFiles, RecordingError> {
        let folder = self.folder.join(CALIBRATION_FOLDER);
        self.model
            .collect_files(parts, |name| Ok(fs::read(folder.join(name))?))
    }

    fn read_record(&mut self) -> Result<Option<RawFrame>, RecordingError> {
        let mut header = [0; RECORD_HEADER];
        if !fill(&mut self.frames, &mut header)? {
            return Ok(None);
        }
        let number = |range: std::ops::Range<usize>| {
            let mut bytes = [0; 8];
            bytes[..range.len()].copy_from_slice(&header[range]);
            u64::from_le_bytes(bytes)
        };
        let length = number(16..20) as usize;
        if length > MAX_FRAME_BYTES {
            return Err(RecordingError::Damaged("impossible frame size"));
        }
        let mut data = vec![0; length];
        // A crash while recording leaves an incomplete last frame; skip it.
        if !fill(&mut self.frames, &mut data)? {
            return Ok(None);
        }
        Ok(Some(RawFrame {
            number: number(0..8),
            time: Duration::from_nanos(number(8..16)),
            data,
        }))
    }
}

impl FrameSource for SessionReader {
    fn next_frame(&mut self, _timeout: Duration) -> Result<Option<RawFrame>, RecordingError> {
        let Some(frame) = self.read_record()? else {
            return Ok(None);
        };
        if self.pace == Pace::RealTime {
            let (start, first) = *self.started.get_or_insert((Instant::now(), frame.time));
            let due = start + frame.time.saturating_sub(first);
            thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        Ok(Some(frame))
    }
}

/// Returns `false` when the file ends before the buffer is full.
fn fill(source: &mut impl Read, buffer: &mut [u8]) -> Result<bool, RecordingError> {
    match source.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e.into()),
    }
}
