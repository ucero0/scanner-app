//! Turns laser mode on and off (stories D-04 and D-05).
//!
//! The order of commands comes from Revo Scan's log. The scanner sends no
//! reply to them, so only the video shows whether they worked.
//!
//! Opening the stereo camera also lights the laser by itself, even without
//! these commands (seen on 2026-12-21).

use std::thread;
use std::time::Duration;

use device_api::{CommandError, DepthSize, FullFieldBrightness, LaserSetup, ScannerLight, Surface};

use super::protocol::register_command;
use super::settings::{PAUSE_DEPTH, RESUME_DEPTH, RegisterWrite, Setting, TAKE_SHOT};
use crate::usb::{HidLink, Link};

/// Revo Scan leaves about this much time between commands.
const PAUSE: Duration = Duration::from_millis(150);
/// Pausing or resuming depth video takes longer: Revo Scan waits 0.5 to 0.65
/// seconds. Counted in [`PAUSE`].
const DEPTH_VIDEO_PAUSES: u32 = 5;

/// The laser brightness to start with. Revo Scan uses 193 for dark objects,
/// but 255 showed more of a black profile with every pattern (story D-07).
pub(super) fn laser_brightness(surface: Surface) -> u32 {
    match surface {
        Surface::Normal => 44,
        Surface::Dark => 255,
        Surface::Shiny => 90,
    }
}

/// Camera settings that belong together.
struct CameraLevels {
    /// 16 means 1x.
    gain: u32,
    exposure: u32,
    level_b07: u32,
}

/// What Revo Scan uses with cross lines on a MetroY Ultra (its logs of November
/// and December 2026). It has other values for single and parallel lines, but
/// they were not better (story D-07).
fn camera_levels(surface: Surface) -> CameraLevels {
    let (gain, exposure, level_b07) = match surface {
        Surface::Normal => (0x10, 200, 42),
        Surface::Dark => (0x20, 1_000, 4),
        Surface::Shiny => (0x10, 800, 10),
    };
    CameraLevels {
        gain,
        exposure,
        level_b07,
    }
}

/// The steps of the "Exposure" setting in Revo Scan, which changes the gain and
/// never the exposure. Read from its log while pressing the buttons on
/// 2026-12-23. Steps 1 and 2 both have a gain of 1x and differ only in `0x488`.
fn brightness_settings(brightness: FullFieldBrightness) -> [Setting; 3] {
    let (gain, level_b07) = match brightness.step() {
        ..=2 => (0x10, 14),
        3 => (0x18, 9),
        4 => (0x20, 6),
        5 => (0x28, 5),
        6 => (0x30, 4),
        7 => (0x38, 3),
        8 => (0x40, 3),
        9 => (0x48, 2),
        10.. => (0x50, 1),
    };
    [
        Setting::ReturnScan(brightness.step() > 1),
        Setting::Gain(gain),
        Setting::LevelB07(level_b07),
    ]
}

/// The light of the MetroY Ultra. Dropping it turns the light off.
pub(super) struct Light(Guard<HidLink>);

impl Light {
    pub fn start_laser(link: HidLink, setup: LaserSetup) -> Result<Self, CommandError> {
        Guard::start(link, on_sequence(setup), PAUSE).map(Self)
    }

    pub fn start_full_field(
        link: HidLink,
        size: DepthSize,
        brightness: FullFieldBrightness,
    ) -> Result<Self, CommandError> {
        Guard::start(link, full_field_sequence(size, brightness), PAUSE).map(Self)
    }

    pub fn without_setup(link: HidLink) -> Self {
        Self(Guard {
            link,
            pause: PAUSE,
            sent: Vec::new(),
        })
    }
}

impl ScannerLight for Light {
    fn set_power(&mut self, is_on: bool) -> Result<(), CommandError> {
        self.0.apply(Setting::LaserPower(is_on))
    }

    /// Probably the blue light around the cameras.
    fn set_lamp(&mut self, is_on: bool) -> Result<(), CommandError> {
        self.0.apply(Setting::SwitchB01(is_on))
    }

    fn set_brightness(&mut self, level: u32) -> Result<(), CommandError> {
        self.0.apply(Setting::LaserBrightness(level))
    }

    fn take_shot(&mut self) -> Result<(), CommandError> {
        self.0.apply(Setting::TakeShot)
    }

    fn sent(&self) -> Vec<String> {
        self.0.sent.iter().map(ToString::to_string).collect()
    }
}

struct Guard<L: Link> {
    link: L,
    pause: Duration,
    sent: Vec<RegisterWrite>,
}

impl<L: Link> Guard<L> {
    fn start(
        link: L,
        settings: impl IntoIterator<Item = Setting>,
        pause: Duration,
    ) -> Result<Self, CommandError> {
        // The guard exists before the first command, so a failure halfway
        // still turns the laser off.
        let mut guard = Self {
            link,
            pause,
            sent: Vec::new(),
        };
        for setting in settings {
            guard.apply(setting)?;
        }
        Ok(guard)
    }

    fn apply(&mut self, setting: Setting) -> Result<(), CommandError> {
        let pauses = match setting {
            Setting::PauseDepth | Setting::ResumeDepth => DEPTH_VIDEO_PAUSES,
            _ => 1,
        };
        for write in setting.writes()? {
            tracing::info!(%write, "sending setting");
            self.link.write(&register_command(&write))?;
            self.sent.push(write);
            thread::sleep(self.pause * pauses);
        }
        Ok(())
    }
}

impl<L: Link> Drop for Guard<L> {
    fn drop(&mut self) {
        // As Revo Scan ends depth video: it continues after the last shot, and
        // is paused right before the camera closes. Closing it while it ran may
        // have made the scanner hang at the next laser start (story D-06).
        let is_video = |w: &&RegisterWrite| DEPTH_VIDEO.contains(&w.register());
        let end: &[_] = match self.sent.iter().rfind(is_video) {
            None => &[],
            Some(last) if last.register() == RESUME_DEPTH => &[Setting::PauseDepth],
            Some(_) => &[Setting::ResumeDepth, Setting::PauseDepth],
        };
        // Each command is tried even if the one before it failed.
        for setting in OFF_SEQUENCE.into_iter().chain(end.iter().copied()) {
            if let Err(error) = self.apply(setting) {
                tracing::error!(%error, ?setting, "could not turn the laser off");
            }
        }
    }
}

fn on_sequence(setup: LaserSetup) -> [Setting; 14] {
    let levels = camera_levels(setup.surface);
    [
        Setting::DepthRange {
            near: 200,
            far: 600,
        },
        Setting::Pattern(setup.pattern),
        Setting::SwitchB01(false),
        Setting::Projector(false),
        Setting::ReturnScan(false),
        Setting::Gain(levels.gain),
        Setting::LevelB07(levels.level_b07),
        Setting::SwitchB01(true),
        Setting::LaserPower(true),
        Setting::Timing {
            frame_time: 7_000,
            exposure: levels.exposure,
        },
        Setting::Level48D(255),
        Setting::LaserBrightness(setup.brightness),
        Setting::LevelB07(levels.level_b07),
        Setting::LaserPower(true),
    ]
}

/// The part of Revo Scan's Full-field HD start that uses approved
/// registers. It also sends `0x904`, `0x702`, `0xa05`, `0x705` and `0xa04`.
/// At 1600x1200 a first shot takes the place of resuming the video, and the
/// exposure is twice as long.
fn full_field_sequence(
    size: DepthSize,
    brightness: FullFieldBrightness,
) -> impl Iterator<Item = Setting> {
    let (go_on, exposure) = match size {
        DepthSize::Full => (Setting::TakeShot, 6_000),
        DepthSize::Small => (Setting::ResumeDepth, 3_000),
    };
    let start = [
        Setting::DepthRange {
            near: 200,
            far: 600,
        },
        Setting::PauseDepth,
        go_on,
        Setting::SwitchB01(false),
        Setting::Projector(false),
        Setting::SwitchB01(true),
        Setting::Timing {
            frame_time: 7_000,
            exposure,
        },
    ];
    let end = [
        Setting::DepthRange {
            near: 200,
            far: 400,
        },
        Setting::LaserPower(true),
    ];
    start
        .into_iter()
        .chain(brightness_settings(brightness))
        .chain(end)
}

/// Everything that pauses or continues the depth video.
const DEPTH_VIDEO: [u16; 3] = [PAUSE_DEPTH, TAKE_SHOT, RESUME_DEPTH];

const OFF_SEQUENCE: [Setting; 3] = [
    Setting::LaserPower(false),
    Setting::SwitchB01(false),
    Setting::Projector(false),
];

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use device_api::{LaserPattern, ReadError};

    use super::*;

    const ON: &str = "0x707 200 600|0x3001 7|0xb01 0|0xb05 0|0x488 0|0x903 16|0xb07 42|0xb01 1|\
                      0xb04 1|0x910 7000|0x911 200|0x48d 255|0xb08 218|0xb07 42|0xb04 1";
    const OFF: &str = "0xb04 0|0xb01 0|0xb05 0";

    /// Records commands, and fails the one at position `fail_at`.
    struct FakeLink {
        commands: Rc<RefCell<Vec<String>>>,
        fail_at: Option<usize>,
    }

    impl Link for FakeLink {
        fn write(&self, data: &[u8]) -> Result<(), ReadError> {
            let mut commands = self.commands.borrow_mut();
            let text = String::from_utf8(data[45..data.len() - 1].to_vec()).unwrap();
            let text = text.strip_prefix("echo s ").unwrap();
            commands.push(text.strip_suffix(" > /dev/rk_preisp").unwrap().to_owned());
            if self.fail_at == Some(commands.len() - 1) {
                return Err(ReadError::Usb("test".into()));
            }
            Ok(())
        }

        fn read(&self, _: &mut [u8], _: Duration) -> Result<usize, ReadError> {
            panic!("setting commands have no reply");
        }
    }

    fn setup(pattern: LaserPattern) -> LaserSetup {
        LaserSetup::new(&crate::metroy_ultra::MetroYUltra, pattern, Surface::Normal)
    }

    fn run(pattern: LaserPattern, fail_at: Option<usize>) -> (bool, String) {
        let commands = Rc::new(RefCell::new(Vec::new()));
        let link = FakeLink {
            commands: commands.clone(),
            fail_at,
        };
        let started = Guard::start(link, on_sequence(setup(pattern)), Duration::ZERO).is_ok();
        let text = commands.borrow().join("|");
        (started, text)
    }

    #[test]
    fn follows_the_logged_order_and_turns_off_at_the_end() {
        let (started, commands) = run(LaserPattern::Cross, None);
        assert!(started);
        assert_eq!(commands, format!("{ON}|{OFF}"));
    }

    #[test]
    fn single_line_changes_only_the_pattern() {
        let (_, commands) = run(LaserPattern::Single, None);
        let expected = ON.replace("0x3001 7", "0x3001 9");
        assert_eq!(commands, format!("{expected}|{OFF}"));
    }

    #[test]
    fn full_field_starts_and_turns_off_after_any_failure() {
        const VIDEO: &str = "0x707 200 600|0x483|0x481 1|0xb01 0|0xb05 0|0xb01 1|\
                             0x910 7000|0x911 3000|0x488 0|0x903 16|0xb07 14|\
                             0x707 200 400|0xb04 1";
        let shots = VIDEO.replace("0x481 1", "0x484 1");
        let shots = shots.replace("0x911 3000", "0x911 6000");
        let brightness = FullFieldBrightness::new(1).unwrap();
        for (size, on) in [(DepthSize::Small, VIDEO), (DepthSize::Full, &shots)] {
            let on: Vec<_> = on.split('|').collect();
            for fail_at in (0..on.len()).map(Some).chain([None]) {
                let commands = Rc::new(RefCell::new(Vec::new()));
                let link = FakeLink {
                    commands: commands.clone(),
                    fail_at,
                };
                let sequence = full_field_sequence(size, brightness);
                let started = Guard::start(link, sequence, Duration::ZERO).is_ok();
                assert_eq!(started, fail_at.is_none());
                let sent = on[..fail_at.map_or(on.len(), |i| i + 1)].join("|");
                // The second command pauses. Only video resumes right after it.
                let end = match (size, fail_at.unwrap_or(on.len())) {
                    (_, 0 | 1) => "",
                    (DepthSize::Small, 3..) => "|0x483",
                    _ => "|0x481 1|0x483",
                };
                assert_eq!(commands.borrow().join("|"), format!("{sent}|{OFF}{end}"));
            }
        }
    }

    #[test]
    fn full_field_brightness_sends_what_revo_scan_sends() {
        let logged = [
            "0x488 0|0x903 16|0xb07 14",
            "0x488 1|0x903 16|0xb07 14",
            "0x488 1|0x903 24|0xb07 9",
            "0x488 1|0x903 32|0xb07 6",
            "0x488 1|0x903 40|0xb07 5",
            "0x488 1|0x903 48|0xb07 4",
            "0x488 1|0x903 56|0xb07 3",
            "0x488 1|0x903 64|0xb07 3",
            "0x488 1|0x903 72|0xb07 2",
            "0x488 1|0x903 80|0xb07 1",
        ];
        for (step, expected) in (1..).zip(logged) {
            let settings = brightness_settings(FullFieldBrightness::new(step).unwrap());
            let writes = settings.iter().flat_map(|s| s.writes().unwrap());
            let text: Vec<_> = writes.map(|w| w.to_string()).collect();
            assert_eq!(text.join("|"), expected);
        }
        for step in [0, 11, u8::MAX] {
            assert_eq!(FullFieldBrightness::new(step), None);
        }
    }

    #[test]
    fn every_surface_has_its_settings() {
        for (surface, expected) in [
            (
                Surface::Normal,
                "0x903 16|0xb07 42|0x910 7000|0x911 200|0xb08 218|0xb07 42",
            ),
            (
                Surface::Dark,
                "0x903 32|0xb07 4|0x910 7000|0x911 1000|0xb08 1045|0xb07 4",
            ),
            (
                Surface::Shiny,
                "0x903 16|0xb07 10|0x910 7000|0x911 800|0xb08 398|0xb07 10",
            ),
        ] {
            let setup = LaserSetup::new(
                &crate::metroy_ultra::MetroYUltra,
                LaserPattern::Single,
                surface,
            );
            let writes = on_sequence(setup)
                .into_iter()
                .flat_map(|s| s.writes().unwrap());
            let light = [0x903, 0x910, 0x911, 0xB07, 0xB08];
            let writes = writes.filter(|w| light.contains(&w.register()));
            let text: Vec<_> = writes.map(|w| w.to_string()).collect();
            assert_eq!(text.join("|"), expected);
        }
    }

    #[test]
    fn brightness_changes_within_limits_only() {
        let commands = Rc::new(RefCell::new(Vec::new()));
        let link = FakeLink {
            commands: commands.clone(),
            fail_at: None,
        };
        // `Light` only takes real scanners, so this tests what it calls.
        let mut guard = Guard::start(link, [], Duration::ZERO).unwrap();
        commands.borrow_mut().clear();
        guard.apply(Setting::LaserBrightness(25)).unwrap();
        assert!(guard.apply(Setting::LaserBrightness(0)).is_err());
        assert!(guard.apply(Setting::LaserBrightness(256)).is_err());
        assert_eq!(commands.borrow().join("|"), "0xb08 143");
    }

    #[test]
    fn a_failure_at_any_point_still_turns_the_laser_off() {
        for fail_at in 0..15 {
            let (started, commands) = run(LaserPattern::Cross, Some(fail_at));
            assert!(!started);
            assert!(commands.ends_with(OFF), "failed at {fail_at}: {commands}");
            assert_eq!(commands.split('|').count(), fail_at + 1 + 3);
        }
    }

    #[test]
    fn a_failed_off_command_does_not_stop_the_others() {
        let (started, commands) = run(LaserPattern::Cross, Some(15));
        assert!(started);
        assert!(commands.ends_with(OFF));
    }
}
