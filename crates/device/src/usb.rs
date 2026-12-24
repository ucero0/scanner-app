//! Finds USB devices, and exchanges messages with one over HID.

use std::ffi::CString;
use std::time::Duration;

use device_api::{ConnectError, FoundScanner, ReadError, UsbId};
use hidapi::{HidApi, HidDevice};

/// A HID device that has not been opened.
#[derive(Debug, Clone)]
pub(crate) struct UsbDevice {
    pub id: UsbId,
    pub serial: String,
    pub path: CString,
}

/// Sends no command to any of them.
pub(crate) fn list_devices() -> Result<Vec<UsbDevice>, ConnectError> {
    let api = HidApi::new().map_err(|e| ConnectError::Search(e.to_string()))?;
    let device = |d: &hidapi::DeviceInfo| UsbDevice {
        id: UsbId {
            vendor: d.vendor_id(),
            product: d.product_id(),
        },
        serial: d.serial_number().unwrap_or_default().to_owned(),
        path: d.path().to_owned(),
    };
    Ok(api.device_list().map(device).collect())
}

/// Exchanges messages with a scanner. Tests have their own.
pub(crate) trait Link {
    fn write(&self, data: &[u8]) -> Result<(), ReadError>;
    /// Returns 0 when nothing arrives before the timeout.
    fn read(&self, buffer: &mut [u8], timeout: Duration) -> Result<usize, ReadError>;
}

pub(crate) struct HidLink(HidDevice);

impl HidLink {
    pub fn open(found: &FoundScanner) -> Result<Self, ConnectError> {
        let opened = HidApi::new().and_then(|api| api.open_path(&found.path));
        opened
            .map(Self)
            .map_err(|e| ConnectError::Open(e.to_string()))
    }
}

impl Link for HidLink {
    fn write(&self, data: &[u8]) -> Result<(), ReadError> {
        self.0.write(data).map(drop).map_err(usb)
    }

    fn read(&self, buffer: &mut [u8], timeout: Duration) -> Result<usize, ReadError> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        self.0.read_timeout(buffer, ms).map_err(usb)
    }
}

fn usb(error: hidapi::HidError) -> ReadError {
    ReadError::Usb(error.to_string())
}
