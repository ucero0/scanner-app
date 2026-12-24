//! Controls Revopoint's dual-axis turntable (story T-10). The connection comes
//! in through [`Link`]; the `turntable-bluetooth` crate has the real one.
//!
//! The protocol comes from <https://github.com/ucero0/revoturntable>
//! (`spec/protocol.yaml`, version 1.1.0), which was tested on firmware
//! `HW.V0.02,SW.V3.28`.
//!
//! Only the listed commands can be sent, never free text. Continuous turning is
//! left out on purpose: it would go on forever if the connection broke.

mod command;
mod remote;
mod reply;
#[cfg(any(test, feature = "simulator"))]
pub mod simulator;
mod table;

use std::time::Duration;

use thiserror::Error;

pub use command::{OutOfRange, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};
pub use remote::{FinishedTurn, Remote, State, Status};
pub use table::{Connect, Link, TurnEnd, Turntable};

#[derive(Debug, Error)]
pub enum TurntableError {
    #[error(
        "the turntable was not found; check that it and Bluetooth are switched on, and that no \
         other program such as Revo Scan is connected to it"
    )]
    NotFound,
    #[error("the connection to the turntable was lost")]
    Lost,
    #[error("the turntable did not answer for {0:?}; switch it off and on, then connect again")]
    NoAnswer(Duration),
    #[error("the turntable gave an unexpected answer: {0}")]
    Unexpected(String),
    #[error("the turntable did not reach its position in time; check that nothing blocks it")]
    Blocked,
    #[error("the turntable refused the command: {0}")]
    Refused(&'static str),
    #[error("the turntable is still moving; stop it or wait")]
    Busy,
    #[error("connecting was cancelled")]
    Cancelled,
    /// With the reason that Windows gives.
    #[error("Windows Bluetooth error: {0}")]
    System(String),
}

impl TurntableError {
    /// Whether the turntable can still be used after this error.
    fn is_harmless(&self) -> bool {
        matches!(self, Self::Refused(_) | Self::Busy)
    }
}
