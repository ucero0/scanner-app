use std::ffi::CString;

use crate::Model;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UsbId {
    pub vendor: u16,
    pub product: u16,
}

/// A connected scanner that has not been opened.
pub struct FoundScanner {
    pub model: Model,
    pub serial: String,
    /// Where its command channel is found again to open it.
    pub path: CString,
}
