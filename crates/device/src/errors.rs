use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConnectError {
    /// With the names of the scanners that were looked for.
    #[error("no {0} found; check the USB cable and that the scanner is on")]
    NotConnected(String),
    #[error("the scanner is in use by {0}; close it and try again")]
    InUse(String),
    #[error("found the scanner but could not open it: {0}")]
    Open(hidapi::HidError),
    #[error("could not search USB devices: {0}")]
    Search(hidapi::HidError),
    #[error("could not check for other scanning programs: {0}")]
    ProcessCheck(#[from] windows::core::Error),
}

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

#[derive(Debug, Error)]
pub enum CommandError {
    /// Refused by this app, before anything was sent.
    #[error("{0}")]
    NotAllowed(String),
    #[error(transparent)]
    Link(#[from] ReadError),
}
