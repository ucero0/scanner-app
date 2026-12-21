#![allow(clippy::unwrap_used)]

use std::fs::OpenOptions;
use std::path::Path;
use std::time::{Duration, Instant};

use device::RawFrame;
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
    let calibration: [(&str, &[u8]); 1] = [("camparam.yaml", b"test")];
    let mut writer =
        SessionWriter::create(folder, vec!["0x3001 9".into()], Some(28.9), &calibration).unwrap();
    for frame in frames() {
        writer.write(&frame).unwrap();
    }
    assert_eq!(writer.frame_count(), 3);
    writer.finish().unwrap();
}

fn play(folder: &Path, pace: Pace) -> Vec<RawFrame> {
    let mut reader = SessionReader::open(folder, pace).unwrap();
    let next = || reader.next_frame(Duration::ZERO).unwrap();
    std::iter::from_fn(next).collect()
}

#[test]
fn replays_exactly_what_was_recorded() {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    assert_eq!(play(folder.path(), Pace::OnRequest), frames());
    let reader = SessionReader::open(folder.path(), Pace::OnRequest).unwrap();
    assert_eq!(reader.info().settings, ["0x3001 9"]);
    assert_eq!(reader.info().temperature, Some(28.9));
    assert_eq!(reader.calibration_file("camparam.yaml").unwrap(), b"test");
}

#[test]
fn recordings_without_a_temperature_still_open() {
    let folder = tempfile::tempdir().unwrap();
    record(folder.path());
    let path = folder.path().join("session.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("temperature = 28.9\n", "")).unwrap();
    let reader = SessionReader::open(folder.path(), Pace::OnRequest).unwrap();
    assert_eq!(reader.info().temperature, None);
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
    let result = SessionReader::open(folder.path(), Pace::OnRequest);
    assert!(matches!(result, Err(RecordingError::Damaged(_))));
}
