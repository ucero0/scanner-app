//! Read-only tests that need a connected scanner. Run them with:
//! `cargo test -p device --test hardware -- --ignored --test-threads=1`

use device::connect;
use device_api::CalibrationPart;

#[test]
#[ignore = "needs a connected scanner"]
fn reads_the_same_files_repeatedly() {
    let scanner = connect().unwrap();
    assert!(!scanner.serial().is_empty());
    let read = |part| {
        let files = scanner.read_calibration(&[part]).unwrap();
        files.into_iter().collect::<Vec<_>>()
    };
    for part in [
        CalibrationPart::Stereo,
        CalibrationPart::LaserLines,
        CalibrationPart::Color,
    ] {
        let first = read(part);
        assert!(first.iter().all(|(_, data)| !data.is_empty()));
        for _ in 0..5 {
            assert_eq!(read(part), first);
        }
    }
}
