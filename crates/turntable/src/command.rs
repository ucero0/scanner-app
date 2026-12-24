//! Everything this app may send to the turntable, with checked values.

use std::fmt;
use std::ops::RangeInclusive;

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
#[error("{name} must be from {} to {}, not {value}", .limits.start(), .limits.end())]
pub struct OutOfRange {
    name: &'static str,
    value: f64,
    limits: RangeInclusive<f64>,
}

/// The turntable takes at most two decimals.
fn checked(name: &'static str, value: f64, limits: RangeInclusive<f64>) -> Result<f64, OutOfRange> {
    // Adding 0 turns -0 into 0.
    let rounded = (value * 100.0).round() / 100.0 + 0.0;
    // This also refuses "not a number".
    if limits.contains(&rounded) {
        Ok(rounded)
    } else {
        Err(OutOfRange {
            name,
            value,
            limits,
        })
    }
}

/// Seconds for one full turn, so a smaller number is faster.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnSpeed(f64);

impl TurnSpeed {
    /// The turntable refuses anything else.
    pub const LIMITS: RangeInclusive<f64> = 17.4..=9999.0;

    pub fn new(seconds_per_turn: f64) -> Result<Self, OutOfRange> {
        checked("the seconds per turn", seconds_per_turn, Self::LIMITS).map(Self)
    }

    pub fn seconds_per_turn(self) -> f64 {
        self.0
    }
}

impl Default for TurnSpeed {
    /// Slow enough for many laser lines per degree, and in Revo Scan's range.
    fn default() -> Self {
        Self(60.0)
    }
}

/// Seconds for 360 degrees of tilting, as for [`TurnSpeed`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltSpeed(f64);

impl TiltSpeed {
    /// The turntable refuses less than 40. More than Revo Scan's 90 works, but
    /// would be too slow to see from the angle when the table stands still.
    pub const LIMITS: RangeInclusive<f64> = 40.0..=90.0;

    pub fn new(seconds_per_turn: f64) -> Result<Self, OutOfRange> {
        checked("the tilt speed", seconds_per_turn, Self::LIMITS).map(Self)
    }

    pub fn seconds_per_turn(self) -> f64 {
        self.0
    }
}

/// How far to turn from here, in degrees. Positive is clockwise, seen from above
/// (watched on the real table on 2026-12-23).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnAngle(f64);

impl TurnAngle {
    /// One full turn either way, as far as it was tested.
    pub const LIMITS: RangeInclusive<f64> = -360.0..=360.0;

    pub fn new(degrees: f64) -> Result<Self, OutOfRange> {
        checked("the turn angle", degrees, Self::LIMITS).map(Self)
    }

    pub fn degrees(self) -> f64 {
        self.0
    }
}

/// The tilt to go to, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltAngle(f64);

impl TiltAngle {
    /// The turntable refuses anything else.
    pub const LIMITS: RangeInclusive<f64> = -30.0..=30.0;

    pub fn new(degrees: f64) -> Result<Self, OutOfRange> {
        checked("the tilt", degrees, Self::LIMITS).map(Self)
    }

    pub fn degrees(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Command {
    SetTurnSpeed(TurnSpeed),
    Turn(TurnAngle),
    StopTurn,
    SetTiltSpeed(TiltSpeed),
    Tilt(TiltAngle),
    /// To the turntable's own level position, which reads 0.4 to 0.9 degrees.
    Level,
    StopTilt,
    AskVersion,
    AskTurnAngle,
    AskTilt,
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetTurnSpeed(speed) => write!(f, "+CT,TURNSPEED={};", speed.0),
            Self::Turn(angle) => write!(f, "+CT,TURNANGLE={};", angle.0),
            Self::StopTurn => f.write_str("+CT,STOP;"),
            Self::SetTiltSpeed(speed) => write!(f, "+CR,TILTSPEED={};", speed.0),
            Self::Tilt(angle) => write!(f, "+CR,TILTVALUE={};", angle.0),
            Self::Level => f.write_str("+CR,TOZERO;"),
            Self::StopTilt => f.write_str("+CR,STOP;"),
            Self::AskVersion => f.write_str("+QR,VERSION;"),
            Self::AskTurnAngle => f.write_str("+QT,CHANGEANGLE;"),
            Self::AskTilt => f.write_str("+QR,TILTVALUE;"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_match_the_protocol() {
        let turn = |degrees| Command::Turn(TurnAngle::new(degrees).unwrap()).to_string();
        assert_eq!(turn(10.0), "+CT,TURNANGLE=10;");
        assert_eq!(turn(-26.784), "+CT,TURNANGLE=-26.78;");
        assert_eq!(turn(-0.001), "+CT,TURNANGLE=0;");
        let speed = Command::SetTurnSpeed(TurnSpeed::new(17.4).unwrap());
        assert_eq!(speed.to_string(), "+CT,TURNSPEED=17.4;");
        let tilt = Command::Tilt(TiltAngle::new(-30.0).unwrap());
        assert_eq!(tilt.to_string(), "+CR,TILTVALUE=-30;");
        let speed = Command::SetTiltSpeed(TiltSpeed::new(40.0).unwrap());
        assert_eq!(speed.to_string(), "+CR,TILTSPEED=40;");
        assert_eq!(Command::StopTurn.to_string(), "+CT,STOP;");
        assert_eq!(Command::StopTilt.to_string(), "+CR,STOP;");
        assert_eq!(Command::Level.to_string(), "+CR,TOZERO;");
        assert_eq!(Command::AskVersion.to_string(), "+QR,VERSION;");
        assert_eq!(Command::AskTurnAngle.to_string(), "+QT,CHANGEANGLE;");
        assert_eq!(Command::AskTilt.to_string(), "+QR,TILTVALUE;");
    }

    #[test]
    fn values_outside_the_limits_are_refused() {
        for bad in [17.39, 9999.01, f64::NAN, f64::INFINITY] {
            assert!(TurnSpeed::new(bad).is_err(), "{bad}");
        }
        for bad in [39.99, 90.01, f64::NAN] {
            assert!(TiltSpeed::new(bad).is_err(), "{bad}");
        }
        for bad in [-30.01, 30.01, f64::NAN] {
            assert!(TiltAngle::new(bad).is_err(), "{bad}");
        }
        for bad in [-360.01, 360.01, f64::NEG_INFINITY] {
            assert!(TurnAngle::new(bad).is_err(), "{bad}");
        }
        let error = TiltAngle::new(45.0).unwrap_err().to_string();
        assert_eq!(error, "the tilt must be from -30 to 30, not 45");
    }
}
