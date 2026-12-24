use std::io::Write;

use thiserror::Error;

/// Reads from the internet, only over HTTPS. The real one is in `update-web`.
pub trait Web: Send + Sync {
    /// The whole answer, or an error if it is longer than `limit` bytes.
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, WebError>;

    /// Writes the answer in pieces, with the same limit. A failure of `to` ends it.
    fn download(&self, url: &str, limit: u64, to: &mut dyn Write) -> Result<(), WebError>;
}

#[derive(Debug, Error)]
pub enum WebError {
    #[error("GitHub could not be reached; check the internet connection")]
    Unreachable(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("GitHub answered with error {0}; try again later")]
    Refused(u16),
    #[error("the answer is longer than expected")]
    TooLong,
    #[error("the download could not be saved")]
    Write(#[source] std::io::Error),
}
