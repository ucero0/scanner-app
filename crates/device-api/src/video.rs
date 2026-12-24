//! Video as a camera sends it.

use std::time::Duration;

use thiserror::Error;

use crate::UsbId;

#[derive(Debug, Error)]
pub enum VideoError {
    #[error("the scanner's camera was not found; check the USB cable")]
    NotFound,
    #[error("the scanner is in use by {0}; close it and try again")]
    InUse(String),
    #[error("the camera does not offer the requested format")]
    UnsupportedFormat,
    #[error("no video arrived for {0:?}")]
    Stalled(Duration),
    #[error("the video stopped; was the scanner disconnected?")]
    Ended,
    #[error("an image arrived incomplete; check the USB cable")]
    Incomplete,
    /// With the reason that Windows gives.
    #[error("Windows camera error: {0}")]
    System(String),
}

/// Which camera of which device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoCamera {
    /// For the user.
    pub name: &'static str,
    pub usb_id: UsbId,
    /// The camera's USB interface in the device.
    pub interface: u8,
    /// Other programs that may be using it, by the start of their name in small
    /// letters.
    pub rivals: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoFormat {
    /// Four-letter code, such as YUY2 or MJPG.
    pub encoding: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
}

/// One frame, byte for byte as the scanner sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    /// Counts every frame received, so gaps show where frames were dropped.
    pub number: u64,
    /// Time given by Windows, relative to an arbitrary start.
    pub time: Duration,
    pub data: Vec<u8>,
}
