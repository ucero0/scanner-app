//! Byte layout of the HID messages (reference section 17.1, and the SDK's
//! `hidReadFile`, `hidReadHead` and `hidExecuteCommand`).

use super::files::ReadableFile;
use super::settings::RegisterWrite;

pub(super) const REPORT_SIZE: usize = 1024;
pub(super) const HEADER_SIZE: usize = 44;
const MAGIC: [u8; 4] = [0x5A; 4];
/// Which request a report belongs to.
pub(super) type Kind = [u8; 2];
pub(super) const READ_FILE: Kind = [0x00, 0x05];
pub(super) const READ_PROPERTY: Kind = [0x06, 0x05];
/// Runs a command without a reply, as the SDK does on this scanner.
const RUN_COMMAND: [u8; 4] = [0x01, 0x01, 0x00, 0x10];
const PATH_FIELD: usize = 256;
const LENGTH_OFFSET: usize = 40;
/// Property type and sub-type of the temperatures. Revo Scan's log shows it
/// asking for exactly these about once a minute.
const TEMPERATURES: [u32; 2] = [0x13, 1];
/// The SDK sends 300 bytes, including the report ID.
const PROPERTY_REQUEST_SIZE: usize = 300;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reply {
    /// The contents start right after the header.
    Found {
        length: usize,
    },
    NotFound,
    Failed(u16),
}

/// Builds a file-read request, including the leading HID report ID (0).
pub(super) fn read_request(file: ReadableFile) -> Vec<u8> {
    let path = file.device_path().as_bytes();
    assert!(path.len() < PATH_FIELD, "path must leave room for a NUL");
    let mut out = vec![0; 1 + HEADER_SIZE + PATH_FIELD];
    let message = &mut out[1..];
    message[..4].copy_from_slice(&MAGIC);
    message[4..6].copy_from_slice(&READ_FILE);
    message[LENGTH_OFFSET..HEADER_SIZE].copy_from_slice(&(PATH_FIELD as u32).to_le_bytes());
    message[HEADER_SIZE..HEADER_SIZE + path.len()].copy_from_slice(path);
    out
}

/// Builds the request for the temperatures, including the leading HID report
/// ID (0). It only asks for values and changes nothing.
pub(super) fn temperature_request() -> Vec<u8> {
    let mut out = vec![0; PROPERTY_REQUEST_SIZE];
    let message = &mut out[1..];
    message[..4].copy_from_slice(&MAGIC);
    message[4..6].copy_from_slice(&READ_PROPERTY);
    message[LENGTH_OFFSET..HEADER_SIZE].copy_from_slice(&256u32.to_le_bytes());
    message[HEADER_SIZE..HEADER_SIZE + 4].copy_from_slice(&TEMPERATURES[0].to_le_bytes());
    message[HEADER_SIZE + 4..HEADER_SIZE + 8].copy_from_slice(&TEMPERATURES[1].to_le_bytes());
    out
}

/// Reads the values after the header, in thousandths of a degree Celsius.
/// `None` means the report holds something else.
pub(super) fn parse_temperatures(body: &[u8]) -> Option<Vec<i32>> {
    let (words, _) = body.as_chunks::<4>();
    let mut words = words.iter().map(|w| u32::from_le_bytes(*w));
    if [words.next()?, words.next()?] != TEMPERATURES {
        return None;
    }
    let count = words.next()? as usize;
    let values: Vec<_> = words.take(count).map(u32::cast_signed).collect();
    (values.len() == count).then_some(values)
}

/// Builds the command for one approved register write, including the leading
/// HID report ID (0). The scanner runs it in a shell with full rights, so the
/// text must never come from anywhere but a [`RegisterWrite`].
pub(super) fn register_command(write: &RegisterWrite) -> Vec<u8> {
    let text = format!("echo s {write} > /dev/rk_preisp\0");
    let mut out = vec![0; 1 + HEADER_SIZE];
    let message = &mut out[1..];
    message[..4].copy_from_slice(&MAGIC);
    message[4..8].copy_from_slice(&RUN_COMMAND);
    message[LENGTH_OFFSET..HEADER_SIZE].copy_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    out
}

/// Reads a reply header. `None` means the report answers something else.
pub(super) fn parse_reply(report: &[u8], kind: Kind) -> Option<Reply> {
    if report.len() < HEADER_SIZE || report[..4] != MAGIC || report[4..6] != kind {
        return None;
    }
    let length = report[LENGTH_OFFSET..HEADER_SIZE].try_into().ok()?;
    Some(match u16::from_le_bytes([report[6], report[7]]) {
        1 => Reply::Found {
            length: u32::from_le_bytes(length) as usize,
        },
        7 => Reply::NotFound,
        status => Reply::Failed(status),
    })
}

#[cfg(test)]
mod tests {
    use device_api::LaserPattern;

    use super::*;
    use crate::metroy_ultra::settings::Setting;

    #[test]
    fn request_matches_the_layout_used_by_the_sdk() {
        let request = read_request(ReadableFile::StereoCalibration);
        assert_eq!(request.len(), 0x12D);
        assert_eq!(request[0], 0, "report ID");
        assert_eq!(request[1..7], [0x5A, 0x5A, 0x5A, 0x5A, 0x00, 0x05]);
        assert_eq!(request[41..45], [0x00, 0x01, 0x00, 0x00]);
        assert_eq!(&request[45..74], b"/data/camparam/camparam.yaml\0");
        assert!(request[74..].iter().all(|&b| b == 0));
    }

    #[test]
    fn register_command_matches_the_layout_used_by_the_sdk() {
        let writes = Setting::Pattern(LaserPattern::Cross).writes().unwrap();
        let command = register_command(&writes[0]);
        let text = b"echo s 0x3001 7 > /dev/rk_preisp\0";
        assert_eq!(command.len(), 45 + text.len());
        assert_eq!(command[0], 0, "report ID");
        assert_eq!(command[1..9], [0x5A, 0x5A, 0x5A, 0x5A, 1, 1, 0, 0x10]);
        assert!(command[9..41].iter().all(|&b| b == 0));
        assert_eq!(command[41..45], (text.len() as u32).to_le_bytes());
        assert_eq!(&command[45..], text);
    }

    #[test]
    fn temperature_request_matches_the_layout_used_by_the_sdk() {
        let request = temperature_request();
        assert_eq!(request.len(), 300);
        assert_eq!(request[0], 0, "report ID");
        assert_eq!(request[1..9], [0x5A, 0x5A, 0x5A, 0x5A, 0x06, 0x05, 0, 0]);
        assert!(request[9..41].iter().all(|&b| b == 0));
        assert_eq!(request[41..45], [0x00, 0x01, 0x00, 0x00]);
        assert_eq!(request[45..53], [0x13, 0, 0, 0, 1, 0, 0, 0]);
        assert!(request[53..].iter().all(|&b| b == 0));
    }

    #[test]
    fn short_or_foreign_reports_are_ignored() {
        assert_eq!(parse_reply(&[0x5A; 10], READ_FILE), None);
        assert_eq!(parse_reply(&[0; 1024], READ_FILE), None);
        let mut other_command = vec![0; 1024];
        other_command[..4].copy_from_slice(&MAGIC);
        other_command[4..6].copy_from_slice(&[0x01, 0x01]);
        assert_eq!(parse_reply(&other_command, READ_FILE), None);
    }
}
