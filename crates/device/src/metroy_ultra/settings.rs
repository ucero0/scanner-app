//! The approved scanner settings (story D-03).
//!
//! Every register write goes through [`RegisterWrite::new`], which checks the
//! table below. Limits stay within what Revo Scan itself sent to a MetroY Ultra
//! (`sdk.log`, November and December 2026). `light.rs` sends them.

use std::fmt;

use device_api::{CommandError, LaserPattern};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub(super) enum SettingError {
    #[error("register {0:#x} is not approved")]
    Register(u16),
    #[error("register {register:#x} needs {expected} value(s), got {actual}")]
    Count {
        register: u16,
        expected: usize,
        actual: usize,
    },
    #[error("value {value} is outside the safe range for register {register:#x}")]
    Value { register: u16, value: u32 },
    #[error("the near distance must be smaller than the far distance")]
    DepthOrder,
}

impl From<SettingError> for CommandError {
    fn from(error: SettingError) -> Self {
        Self::NotAllowed(error.to_string())
    }
}

enum Allowed {
    Range(u32, u32),
    OneOf(&'static [u32]),
}

impl Allowed {
    fn accepts(&self, value: u32) -> bool {
        match self {
            Self::Range(low, high) => (*low..=*high).contains(&value),
            Self::OneOf(values) => values.contains(&value),
        }
    }
}

pub(super) const RESUME_DEPTH: u16 = 0x481;
pub(super) const PAUSE_DEPTH: u16 = 0x483;
pub(super) const TAKE_SHOT: u16 = 0x484;
const RETURN_SCAN: u16 = 0x488;
const LEVEL_48D: u16 = 0x48D;
const DEPTH_RANGE: u16 = 0x707;
const GAIN: u16 = 0x903;
const FRAME_TIME: u16 = 0x910;
const EXPOSURE: u16 = 0x911;
const SWITCH_B01: u16 = 0xB01;
const LASER_POWER: u16 = 0xB04;
const PROJECTOR: u16 = 0xB05;
const LEVEL_B07: u16 = 0xB07;
const LASER_BRIGHTNESS: u16 = 0xB08;
const PATTERN: u16 = 0x3001;

const ON_OFF: Allowed = Allowed::OneOf(&[0, 1]);
const GAIN_CODES: Allowed = Allowed::OneOf(&[0x10, 0x18, 0x20, 0x28, 0x30, 0x38, 0x40, 0x48, 0x50]);
const MILLIMETRES: Allowed = Allowed::Range(200, 600);

/// Adding a line here lets the app change something on the scanner. Only do it
/// with evidence that the register and its limits are safe.
///
/// The longest exposure (6000) is below the shortest frame time (7000), so an
/// exposure can never exceed its frame.
const APPROVED: &[(u16, &[Allowed])] = &[
    // The user approved these three on 2026-12-23. Revo Scan sends the first
    // two in every continuous Full-field HD start, and the third for each
    // 1600x1200 shot.
    (RESUME_DEPTH, &[Allowed::OneOf(&[1])]),
    (PAUSE_DEPTH, &[]),
    (TAKE_SHOT, &[Allowed::OneOf(&[1])]),
    (RETURN_SCAN, &[ON_OFF]),
    (LEVEL_48D, &[Allowed::Range(1, 255)]),
    (DEPTH_RANGE, &[MILLIMETRES, MILLIMETRES]),
    (GAIN, &[GAIN_CODES]),
    (FRAME_TIME, &[Allowed::Range(7_000, 60_000)]),
    (EXPOSURE, &[Allowed::Range(200, 6_000)]),
    (SWITCH_B01, &[ON_OFF]),
    (LASER_POWER, &[ON_OFF]),
    (PROJECTOR, &[ON_OFF]),
    (LEVEL_B07, &[Allowed::Range(0, 255)]),
    (LASER_BRIGHTNESS, &[Allowed::Range(49, 1_045)]),
    (PATTERN, &[Allowed::OneOf(&[7, 9, 11])]),
];

/// One checked register write. Only [`Setting::writes`] creates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RegisterWrite {
    register: u16,
    values: Vec<u32>,
}

impl RegisterWrite {
    fn new(register: u16, values: &[u32]) -> Result<Self, SettingError> {
        let (_, allowed) = APPROVED
            .iter()
            .find(|(r, _)| *r == register)
            .ok_or(SettingError::Register(register))?;
        if allowed.len() != values.len() {
            return Err(SettingError::Count {
                register,
                expected: allowed.len(),
                actual: values.len(),
            });
        }
        for (rule, &value) in allowed.iter().zip(values) {
            if !rule.accepts(value) {
                return Err(SettingError::Value { register, value });
            }
        }
        Ok(Self {
            register,
            values: values.to_vec(),
        })
    }

    pub fn register(&self) -> u16 {
        self.register
    }
}

impl fmt::Display for RegisterWrite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.register)?;
        self.values.iter().try_for_each(|v| write!(f, " {v}"))
    }
}

/// The meanings come from CloudClean's notes; Revo Scan sent all three values.
fn pattern_code(pattern: LaserPattern) -> u32 {
    match pattern {
        LaserPattern::Cross => 7,
        LaserPattern::Single => 9,
        LaserPattern::Parallel => 11,
    }
}

/// The last pattern chosen by commands that were saved as text.
pub(super) fn sent_pattern(sent: &[String]) -> Option<LaserPattern> {
    let is_choice = |pattern: LaserPattern, command: &str| {
        command == format!("{PATTERN:#x} {}", pattern_code(pattern))
    };
    let mut newest_first = sent.iter().rev();
    newest_first.find_map(|c| LaserPattern::ALL.into_iter().find(|&p| is_choice(p, c)))
}

/// A setting the app may change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    /// Working distance in millimetres.
    DepthRange {
        near: u32,
        far: u32,
    },
    Pattern(LaserPattern),
    LaserPower(bool),
    /// The laser brightness as Revo Scan shows it, from 1 to 255.
    LaserBrightness(u32),
    /// Part of the start-up sequence; meaning not confirmed. Revo Scan sends
    /// 255 or 200, whatever brightness the user chose.
    Level48D(u32),
    /// Sensor gain code, where 16 means 1x.
    Gain(u32),
    /// Always sent together: changing only the frame time stalls the video.
    Timing {
        frame_time: u32,
        exposure: u32,
    },
    Projector(bool),
    ReturnScan(bool),
    /// Holds back Full-field HD video, also right before its camera closes. It
    /// doesn't hold back the laser video that is opened next.
    PauseDepth,
    ResumeDepth,
    /// Asks for one Full-field HD frame while the video is paused.
    TakeShot,
    /// Part of the start-up sequence; meaning not confirmed.
    SwitchB01(bool),
    /// Probably the light for the markers: Revo Scan lowers it when it raises
    /// exposure or gain.
    LevelB07(u32),
}

impl Setting {
    /// The checked register writes for this setting, in sending order.
    pub fn writes(self) -> Result<Vec<RegisterWrite>, SettingError> {
        let one = |register, value| RegisterWrite::new(register, &[value]).map(|w| vec![w]);
        match self {
            Self::DepthRange { near, far } => {
                let write = RegisterWrite::new(DEPTH_RANGE, &[near, far])?;
                if near >= far {
                    return Err(SettingError::DepthOrder);
                }
                Ok(vec![write])
            }
            Self::Pattern(pattern) => one(PATTERN, pattern_code(pattern)),
            Self::LaserPower(on) => one(LASER_POWER, on.into()),
            Self::LaserBrightness(level) => {
                let code = brightness_code(level).ok_or(SettingError::Value {
                    register: LASER_BRIGHTNESS,
                    value: level,
                })?;
                one(LASER_BRIGHTNESS, code)
            }
            Self::Level48D(level) => one(LEVEL_48D, level),
            Self::Gain(code) => one(GAIN, code),
            Self::Timing {
                frame_time,
                exposure,
            } => Ok(vec![
                RegisterWrite::new(FRAME_TIME, &[frame_time])?,
                RegisterWrite::new(EXPOSURE, &[exposure])?,
            ]),
            Self::Projector(on) => one(PROJECTOR, on.into()),
            Self::ReturnScan(on) => one(RETURN_SCAN, on.into()),
            Self::PauseDepth => RegisterWrite::new(PAUSE_DEPTH, &[]).map(|w| vec![w]),
            Self::ResumeDepth => one(RESUME_DEPTH, 1),
            Self::TakeShot => one(TAKE_SHOT, 1),
            Self::SwitchB01(on) => one(SWITCH_B01, on.into()),
            Self::LevelB07(level) => one(LEVEL_B07, level),
        }
    }
}

/// Laser brightness goes from 1 to this, as in Revo Scan.
pub(super) const BRIGHTEST: u32 = 255;

/// Turns 1 to 255 into 49 to 1045 in even steps. This gives every pair of
/// brightness and command in Revo Scan's logs.
fn brightness_code(level: u32) -> Option<u32> {
    let steps = (1..=BRIGHTEST).contains(&level).then(|| level - 1)?;
    Some(49 + (steps * 996 + 127) / 254)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth(near: u32, far: u32) -> Setting {
        Setting::DepthRange { near, far }
    }

    fn timing(frame_time: u32, exposure: u32) -> Setting {
        Setting::Timing {
            frame_time,
            exposure,
        }
    }

    fn text(settings: &[Setting]) -> Vec<String> {
        let writes = settings.iter().flat_map(|s| s.writes().unwrap());
        writes.map(|w| w.to_string()).collect()
    }

    #[test]
    fn every_other_register_is_rejected() {
        let approved = [
            0x481, 0x483, 0x484, 0x488, 0x48D, 0x707, 0x903, 0x910, 0x911, 0xB01, 0xB04, 0xB05,
            0xB07, 0xB08, 0x3001,
        ];
        for register in 0..=u16::MAX {
            for values in [&[][..], &[1], &[200, 300], &[1, 2, 3]] {
                let result = RegisterWrite::new(register, values);
                let refused = result == Err(SettingError::Register(register));
                assert_eq!(refused, !approved.contains(&register), "{register:#x}");
            }
        }
    }

    #[test]
    fn values_outside_the_limits_are_rejected() {
        let bad = [
            depth(199, 400),
            depth(200, 601),
            Setting::LaserBrightness(0),
            Setting::LaserBrightness(256),
            Setting::Gain(0x0F),
            Setting::Gain(0x11),
            Setting::Gain(0x58),
            timing(6_999, 200),
            timing(60_001, 200),
            timing(7_000, 199),
            timing(7_000, 6_001),
            Setting::LevelB07(256),
            Setting::LaserBrightness(u32::MAX),
            Setting::Level48D(0),
            Setting::Level48D(256),
        ];
        for setting in bad {
            let result = setting.writes();
            assert!(
                matches!(result, Err(SettingError::Value { .. })),
                "{setting:?}"
            );
        }
        assert_eq!(depth(400, 400).writes(), Err(SettingError::DepthOrder));
        assert_eq!(depth(500, 300).writes(), Err(SettingError::DepthOrder));
    }

    #[test]
    fn wrong_number_of_values_is_rejected() {
        for (register, values) in [
            (DEPTH_RANGE, &[200][..]),
            (LASER_POWER, &[1, 1]),
            (GAIN, &[]),
            (PAUSE_DEPTH, &[0]),
            (RESUME_DEPTH, &[]),
            (TAKE_SHOT, &[]),
        ] {
            let result = RegisterWrite::new(register, values);
            assert!(matches!(result, Err(SettingError::Count { .. })));
        }
    }

    #[test]
    fn depth_video_can_only_pause_resume_and_shoot() {
        assert_eq!(
            text(&[Setting::PauseDepth, Setting::TakeShot, Setting::ResumeDepth]),
            ["0x483", "0x484 1", "0x481 1"]
        );
        for value in [0, 2, u32::MAX] {
            for register in [RESUME_DEPTH, TAKE_SHOT] {
                let result = RegisterWrite::new(register, &[value]);
                assert!(matches!(result, Err(SettingError::Value { .. })));
            }
        }
    }

    #[test]
    fn brightness_gives_the_logged_commands() {
        let logged = [
            (4, 61),
            (27, 151),
            (28, 155),
            (44, 218),
            (46, 225),
            (80, 359),
            (90, 398),
            (179, 747),
            (193, 802),
            (204, 845),
            (255, 1_045),
        ];
        for (level, code) in logged {
            let expected = format!("0xb08 {code}");
            assert_eq!(text(&[Setting::LaserBrightness(level)]), [expected]);
        }
    }

    #[test]
    fn frame_time_always_comes_with_exposure() {
        assert_eq!(text(&[timing(7_000, 200)]), ["0x910 7000", "0x911 200"]);
    }

    #[test]
    fn reproduces_the_logged_cross_line_start_up() {
        let sequence = [
            depth(200, 600),
            Setting::Pattern(LaserPattern::Cross),
            Setting::SwitchB01(false),
            Setting::Projector(false),
            Setting::ReturnScan(false),
            Setting::Gain(0x10),
            Setting::LevelB07(42),
            Setting::SwitchB01(true),
            Setting::LaserPower(true),
            timing(7_000, 200),
            Setting::Level48D(255),
            Setting::LaserBrightness(44),
            Setting::LevelB07(42),
            Setting::LaserPower(true),
        ];
        let expected = "0x707 200 600|0x3001 7|0xb01 0|0xb05 0|0x488 0|0x903 16|0xb07 42|\
                        0xb01 1|0xb04 1|0x910 7000|0x911 200|0x48d 255|0xb08 218|0xb07 42|0xb04 1";
        assert_eq!(text(&sequence).join("|"), expected);
    }

    #[test]
    fn the_pattern_is_found_in_saved_commands() {
        for pattern in LaserPattern::ALL {
            let writes = Setting::Pattern(pattern).writes().unwrap();
            let mut saved = vec!["0x3001 5".to_owned(), "0x3001 7".to_owned()];
            saved.extend(writes.iter().map(ToString::to_string));
            saved.push("0xb04 1".to_owned());
            assert_eq!(sent_pattern(&saved), Some(pattern));
        }
        assert_eq!(sent_pattern(&[]), None);
    }
}
