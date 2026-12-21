use std::ffi::CString;
use std::time::Duration;

use hidapi::{HidApi, HidDevice};
use thiserror::Error;

use crate::ReadableFile;
use crate::conflict::running_revopoint_app;
use crate::reader::{Link, ReadError, read_file, read_temperatures};
use crate::temperature::Temperatures;

const VENDOR_ID: u16 = 0x2207;
const PRODUCT_ID: u16 = 0x110C;
const READ_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
pub enum ConnectError {
    #[error("no MetroY Ultra found; check the USB cable and that the scanner is on")]
    NotConnected,
    #[error("the scanner is in use by {0}; close it and try again")]
    InUse(String),
    #[error("found the scanner but could not open it: {0}")]
    Open(hidapi::HidError),
    #[error("could not search USB devices: {0}")]
    Search(hidapi::HidError),
    #[error("could not check for other scanning programs: {0}")]
    ProcessCheck(#[from] windows::core::Error),
}

/// A connected scanner that has not been opened.
#[derive(Debug, Clone)]
pub struct ScannerInfo {
    pub serial: String,
    path: CString,
}

/// Lists connected scanners without sending them any command.
pub fn find_scanners() -> Result<Vec<ScannerInfo>, ConnectError> {
    let api = HidApi::new().map_err(ConnectError::Search)?;
    Ok(api
        .device_list()
        .filter(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID)
        .map(|d| ScannerInfo {
            serial: d.serial_number().unwrap_or_default().to_owned(),
            path: d.path().to_owned(),
        })
        .collect())
}

/// An open connection to the scanner's command channel.
pub struct Scanner {
    device: HidDevice,
    serial: String,
}

impl Scanner {
    /// Opens the first scanner found.
    pub fn connect() -> Result<Self, ConnectError> {
        let found = find_scanners()?;
        Self::open(found.first().ok_or(ConnectError::NotConnected)?)
    }

    pub fn open(info: &ScannerInfo) -> Result<Self, ConnectError> {
        if let Some(program) = running_revopoint_app()? {
            return Err(ConnectError::InUse(program));
        }
        let device = HidApi::new()
            .and_then(|api| api.open_path(&info.path))
            .map_err(ConnectError::Open)?;
        Ok(Self {
            device,
            serial: info.serial.clone(),
        })
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// Reads one approved file. This changes nothing on the scanner.
    pub fn read_file(&self, file: ReadableFile) -> Result<Vec<u8>, ReadError> {
        read_file(self, file, READ_TIMEOUT)
    }

    /// Reads the temperatures. This changes nothing on the scanner.
    pub fn temperatures(&self) -> Result<Temperatures, ReadError> {
        read_temperatures(self, READ_TIMEOUT)
    }
}

impl Link for Scanner {
    fn write(&self, data: &[u8]) -> Result<(), ReadError> {
        self.device.write(data).map(drop).map_err(usb)
    }

    fn read(&self, buffer: &mut [u8], timeout: Duration) -> Result<usize, ReadError> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        self.device.read_timeout(buffer, ms).map_err(usb)
    }
}

fn usb(error: hidapi::HidError) -> ReadError {
    ReadError::Usb(error.to_string())
}
