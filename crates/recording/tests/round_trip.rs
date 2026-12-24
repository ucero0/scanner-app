#![allow(clippy::unwrap_used)]

use std::fs::OpenOptions;
use std::path::Path;
use std::time::{Duration, Instant};

use device_api::other_scanner::OtherScanner;
use device_api::{CalibrationFiles, CalibrationPart, RawFrame, ScannerModel};
use recording::{FrameSource, Pace, RecordingError, SessionReader, SessionWriter};

fn frames() -> Vec<RawFrame> {
    // Numbers 0, 1, 3: the gap stands for a dropped frame.
    [0u64, 1, 3]
        .map(|number| RawFrame {
            number,
            time: Duration::from_millis(500 + number * 40),
            data: (0..1000 + number).map(|i| (i * 7) as u8).collect(),
        })
        .to_vec()
}

fn record(folder: &Path) {
    let calibration = CalibrationFiles::from_iter([("cameras.txt", b"test".to_vec())]);
    let settings = vec!["0x3001 9".into()];
    let model = &OtherScanner;
    let mut writer =
        SessionWriter::create(folder, model, settings, Some(28.9), &calibration).unwrap();
    for frame in frames() {
        writer.write(&frame).unwrap();
    }
    assert_eq!(writer.frame_count(), 3);
    writer.finish().unwrap();
}

/// Stands in for the list of scanners. Recordings without a name are from the
/// made-up scanner too.
fn open(folder: &Path, pace: Pace) -> Result<SessionReader, RecordingError> {
    SessionReader::open(folder, pace, |id| {
        let is_known = id.is_none_or(|id| id == OtherScanner.id());
        is_known.then_some(&OtherScanner)
    })
}

fn play(folder: &Path, pace: Pace) -> Vec<RawFrame> {
    let mut reader = open(folder, pace).unwrap();
    let next = || reader.next_frame(Duration::ZERO).unwrap();
    std::iter::from_fn(next).collect()
}

#[test]
fn replays_exactly_what_was_recorded() {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    assert_eq!(play(folder.path(), Pace::OnRequest), frames());
    let reader = open(folder.path(), Pace::OnRequest).unwrap();
    assert_eq!(reader.info().settings, ["0x3001 9"]);
    assert_eq!(reader.info().temperature, Some(28.9));
    assert_eq!(reader.model().id(), OtherScanner.id());
    let files = reader.calibration(&[CalibrationPart::Stereo]).unwrap();
    assert_eq!(files.get("cameras.txt").unwrap(), b"test");
    assert!(reader.calibration(&[CalibrationPart::LaserLines]).is_err());
}

/// Replaces one line of `session.toml`, then opens the session.
fn open_changed(line: &str, by: &str) -> Result<SessionReader, RecordingError> {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    let path = folder.path().join("session.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(line), "{text}");
    std::fs::write(&path, text.replace(line, by)).unwrap();
    open(folder.path(), Pace::OnRequest)
}

#[test]
fn older_recordings_still_open() {
    let reader = open_changed("temperature = 28.9\n", "").unwrap();
    assert_eq!(reader.info().temperature, None);
    let reader = open_changed("scanner = \"other\"\n", "").unwrap();
    assert_eq!(reader.model().id(), OtherScanner.id());
}

#[test]
fn a_recording_of_an_unknown_scanner_is_refused() {
    let result = open_changed("\"other\"", "\"another-one\"");
    assert!(matches!(result, Err(RecordingError::UnknownScanner(id)) if id == "another-one"));
}

#[test]
fn real_time_keeps_the_original_timing() {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    let start = Instant::now();
    assert_eq!(play(folder.path(), Pace::RealTime).len(), 3);
    assert!(start.elapsed() >= Duration::from_millis(120));
}

#[test]
fn an_interrupted_recording_keeps_its_complete_frames() {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    let path = folder.path().join("frames.raw");
    let file = OpenOptions::new().write(true).open(path).unwrap();
    let full = file.metadata().unwrap().len();
    // Cut inside the last frame's data, then inside its header.
    for cut in [1, 1003 + 5] {
        file.set_len(full - cut).unwrap();
        assert_eq!(play(folder.path(), Pace::OnRequest), frames()[..2]);
    }
}

#[test]
fn rejects_files_that_are_not_recordings() {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    std::fs::write(folder.path().join("frames.raw"), b"something else").unwrap();
    let result = open(folder.path(), Pace::OnRequest);
    assert!(matches!(result, Err(RecordingError::Damaged(_))));
}
