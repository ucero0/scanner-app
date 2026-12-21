//! Reads approved files over any HID-like link, so it can be tested without a
//! scanner.

use std::time::{Duration, Instant};

use thiserror::Error;

use crate::ReadableFile;
use crate::protocol::{
    HEADER_SIZE, Kind, READ_FILE, READ_PROPERTY, REPORT_SIZE, Reply, parse_reply,
    parse_temperatures, read_request, temperature_request,
};
use crate::temperature::Temperatures;

/// The SDK allows up to 1 MB for calibration files.
const MAX_FILE_SIZE: usize = 1024 * 1024;
const MAX_STALE_REPORTS: usize = 256;

#[derive(Debug, Error)]
pub enum ReadError {
    #[error("the scanner does not have {0}")]
    NotFound(&'static str),
    #[error("the scanner refused to send {name} (status {status})")]
    Refused { name: &'static str, status: u16 },
    #[error("the scanner did not answer in time")]
    NoAnswer,
    #[error("the scanner stopped sending after {received} of {expected} bytes")]
    Incomplete { received: usize, expected: usize },
    #[error("the scanner reported an invalid file size ({0} bytes)")]
    BadLength(usize),
    #[error("the scanner sent temperatures that make no sense")]
    BadTemperatures,
    #[error("USB communication failed; is the scanner still connected? ({0})")]
    Usb(String),
}

pub(crate) trait Link {
    fn write(&self, data: &[u8]) -> Result<(), ReadError>;
    /// Returns 0 when nothing arrives before the timeout.
    fn read(&self, buffer: &mut [u8], timeout: Duration) -> Result<usize, ReadError>;
}

/// Asks for something and returns its length and the size of the first report.
fn ask(
    link: &impl Link,
    request: &[u8],
    kind: Kind,
    name: &'static str,
    report: &mut [u8],
    deadline: Instant,
) -> Result<(usize, usize), ReadError> {
    // Leftovers from an interrupted read would otherwise be taken as data.
    for _ in 0..MAX_STALE_REPORTS {
        if link.read(report, Duration::ZERO)? == 0 {
            break;
        }
    }
    link.write(request)?;
    loop {
        let count = read_before(link, report, deadline)?.ok_or(ReadError::NoAnswer)?;
        match parse_reply(&report[..count], kind) {
            Some(Reply::Found { length }) => return Ok((length, count)),
            Some(Reply::NotFound) => return Err(ReadError::NotFound(name)),
            Some(Reply::Failed(status)) => return Err(ReadError::Refused { name, status }),
            None => tracing::debug!(count, "ignored an unrelated report"),
        }
    }
}

pub(crate) fn read_temperatures(
    link: &impl Link,
    timeout: Duration,
) -> Result<Temperatures, ReadError> {
    let mut report = [0; REPORT_SIZE];
    let (length, count) = ask(
        link,
        &temperature_request(),
        READ_PROPERTY,
        "temperatures",
        &mut report,
        Instant::now() + timeout,
    )?;
    // The answer always fits in one report.
    let end = count.min(HEADER_SIZE.saturating_add(length));
    let values = parse_temperatures(&report[HEADER_SIZE..end]);
    values
        .and_then(|v| Temperatures::new(&v))
        .ok_or(ReadError::BadTemperatures)
}

pub(crate) fn read_file(
    link: &impl Link,
    file: ReadableFile,
    timeout: Duration,
) -> Result<Vec<u8>, ReadError> {
    let mut report = [0; REPORT_SIZE];
    let deadline = Instant::now() + timeout;
    let request = read_request(file);
    let name = file.file_name();
    let (length, first) = ask(link, &request, READ_FILE, name, &mut report, deadline)?;
    if length == 0 || length > MAX_FILE_SIZE {
        return Err(ReadError::BadLength(length));
    }

    let mut data = Vec::with_capacity(length + REPORT_SIZE);
    data.extend_from_slice(&report[HEADER_SIZE..first]);
    while data.len() < length {
        let count = read_before(link, &mut report, deadline)?.ok_or(ReadError::Incomplete {
            received: data.len(),
            expected: length,
        })?;
        data.extend_from_slice(&report[..count]);
    }
    data.truncate(length); // the last report is padded
    Ok(data)
}

fn read_before(
    link: &impl Link,
    buffer: &mut [u8],
    deadline: Instant,
) -> Result<Option<usize>, ReadError> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        match link.read(buffer, left)? {
            0 => continue,
            count => return Ok(Some(count)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    /// Answers a request with prepared reports.
    #[derive(Default)]
    struct FakeScanner {
        stale: RefCell<VecDeque<Vec<u8>>>,
        answer: RefCell<VecDeque<Vec<u8>>>,
        asked: RefCell<bool>,
    }

    impl Link for FakeScanner {
        fn write(&self, _: &[u8]) -> Result<(), ReadError> {
            *self.asked.borrow_mut() = true;
            Ok(())
        }
        fn read(&self, buffer: &mut [u8], _: Duration) -> Result<usize, ReadError> {
            let queue = if *self.asked.borrow() {
                &self.answer
            } else {
                &self.stale
            };
            let Some(report) = queue.borrow_mut().pop_front() else {
                return Ok(0);
            };
            buffer[..report.len()].copy_from_slice(&report);
            Ok(report.len())
        }
    }

    fn answer(status: u8, claimed: usize, body: &[u8]) -> FakeScanner {
        let mut bytes = vec![0; HEADER_SIZE];
        bytes[..4].fill(0x5A);
        bytes[5] = 0x05;
        bytes[6] = status;
        bytes[40..44].copy_from_slice(&(claimed as u32).to_le_bytes());
        bytes.extend_from_slice(body);
        let reports = bytes.chunks(REPORT_SIZE).map(|c| {
            let mut report = c.to_vec();
            report.resize(REPORT_SIZE, 0xEE); // padding must not leak into the data
            report
        });
        FakeScanner {
            answer: RefCell::new(reports.collect()),
            ..Default::default()
        }
    }

    /// A real reading from Revo Scan's log, in the layout the SDK expects.
    fn temperature_answer(kind: u32, values: &[i32], count: u32) -> FakeScanner {
        let mut body = Vec::new();
        for word in [kind, 1, count] {
            body.extend(word.to_le_bytes());
        }
        body.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        let link = answer(1, body.len(), &body);
        link.answer.borrow_mut()[0][4] = 0x06;
        link
    }

    #[test]
    fn reads_temperatures() {
        let values = [51_875, 29_066, 28_343, 29_429];
        let link = temperature_answer(0x13, &values, 4);
        let found = read_temperatures(&link, Duration::from_millis(20)).unwrap();
        assert!((found.processor - 51.875).abs() < 1e-9);
        // Revo Scan stored 28.946 for this reading.
        assert!((found.inside() - 28.946).abs() < 1e-3);
    }

    #[test]
    fn refuses_senseless_temperatures() {
        let good = [51_875, 29_066, 28_343, 29_429];
        for link in [
            temperature_answer(0x14, &good, 4),
            temperature_answer(0x13, &good, 5),
            temperature_answer(0x13, &good, u32::MAX),
            temperature_answer(0x13, &good[..1], 1),
            temperature_answer(0x13, &[], 0),
            temperature_answer(0x13, &[51_875, 29_066, 900_000, 29_429], 4),
        ] {
            let result = read_temperatures(&link, Duration::from_millis(20));
            assert!(matches!(result, Err(ReadError::BadTemperatures)));
        }
    }

    fn read(link: &FakeScanner) -> Result<Vec<u8>, ReadError> {
        let timeout = Duration::from_millis(20);
        read_file(link, ReadableFile::StereoCalibration, timeout)
    }

    #[test]
    fn reads_files_of_any_length() {
        // Around the edges of one and two reports, plus the real file sizes.
        for size in [1, 979, 980, 981, 2003, 2004, 2005, 2060, 37_930] {
            let body: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            assert_eq!(read(&answer(1, size, &body)).unwrap(), body, "size {size}");
        }
    }

    #[test]
    fn ignores_stale_and_unrelated_reports() {
        let link = answer(1, 3, b"abc");
        // A leftover that looks like a valid answer must not be used.
        let old = answer(1, 3, b"old")
            .answer
            .borrow_mut()
            .pop_front()
            .unwrap();
        link.stale.borrow_mut().push_back(old);
        link.answer.borrow_mut().push_front(vec![7; REPORT_SIZE]);
        assert_eq!(read(&link).unwrap(), b"abc");
    }

    #[test]
    fn reports_missing_and_refused_files() {
        let missing = read(&answer(7, 0, b""));
        assert!(matches!(missing, Err(ReadError::NotFound(_))));
        let refused = read(&answer(3, 0, b""));
        assert!(matches!(refused, Err(ReadError::Refused { status: 3, .. })));
    }

    #[test]
    fn times_out_when_silent_or_cut_short() {
        let silent = read(&FakeScanner::default());
        assert!(matches!(silent, Err(ReadError::NoAnswer)));
        let cut = read(&answer(1, 5000, &[1; 100]));
        assert!(matches!(
            cut,
            Err(ReadError::Incomplete { expected: 5000, .. })
        ));
    }

    #[test]
    fn rejects_impossible_sizes() {
        for size in [0, MAX_FILE_SIZE + 1, u32::MAX as usize] {
            let result = read(&answer(1, size, b""));
            assert!(matches!(result, Err(ReadError::BadLength(_))));
        }
    }
}
