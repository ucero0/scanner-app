//! Finds USB devices, and exchanges messages with one over HID.

use std::ffi::CString;
use std::time::Duration;

use hidapi::{HidApi, HidDevice};

use crate::{ConnectError, Model, ReadError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UsbId {
    pub vendor: u16,
    pub product: u16,
}

/// A HID device that has not been opened.
#[derive(Debug, Clone)]
pub(crate) struct UsbDevice {
    pub id: UsbId,
    pub serial: String,
    pub path: CString,
}

/// A connected scanner that has not been opened.
pub struct FoundScanner {
    pub model: Model,
    pub(crate) device: UsbDevice,
}

impl FoundScanner {
    pub fn serial(&self) -> &str {
        &self.device.serial
    }
}

/// Sends no command to any of them.
pub(crate) fn list_devices() -> Result<Vec<UsbDevice>, ConnectError> {
    let api = HidApi::new().map_err(ConnectError::Search)?;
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
    pub fn open(device: &UsbDevice) -> Result<Self, ConnectError> {
        let opened = HidApi::new().and_then(|api| api.open_path(&device.path));
        opened.map(Self).map_err(ConnectError::Open)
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
