//! Read-only tests that need a connected scanner. Run them with:
//! `cargo test -p device --test hardware -- --ignored --test-threads=1`

use device::{ReadableFile, Scanner};

#[test]
#[ignore = "needs a connected scanner"]
fn reads_the_same_files_repeatedly() {
    let scanner = Scanner::connect().unwrap();
    assert_eq!(scanner.serial().len(), 17);
    let color = ReadableFile::COLOR_CALIBRATION;
    for file in ReadableFile::CALIBRATION.into_iter().chain(color) {
        let first = scanner.read_file(file).unwrap();
        assert!(!first.is_empty());
        for _ in 0..5 {
            assert_eq!(scanner.read_file(file).unwrap(), first);
        }
    }
}
