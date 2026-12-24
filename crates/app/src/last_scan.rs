//! The scan settings of the last start, kept in a file for the next one (story
//! U-13).

use std::path::Path;

use anyhow::Result;
use device_api::{FullFieldBrightness, LaserPattern, Surface};
use engine::{Command, Method, ScanChoices, ScanCommand, ScanLevels, Session, TurntableCommand};
use scanning::DistanceRange;
use serde::{Deserialize, Serialize};
use turntable::TurnSpeed;

use crate::hd_panel::HdPanel;
use crate::settings_file;

pub const NAME: &str = "scan.toml";
/// Goes up when older files can't be read as they are any more.
const VERSION: u32 = 1;

/// The names in the file, which stay the same when the code changes.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Surface")]
enum SavedSurface {
    Normal,
    Dark,
    Shiny,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "LaserPattern")]
enum SavedPattern {
    Cross,
    Single,
    Parallel,
}

/// Not checked yet: anyone can edit the file. [`Self::commands`] does it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastScan {
    version: u32,
    /// The model that the brightness and the distances are for.
    scanner: String,
    #[serde(with = "SavedSurface")]
    object: Surface,
    #[serde(with = "SavedPattern")]
    laser: LaserPattern,
    /// Instead of the laser.
    is_hd_turn: bool,
    laser_brightness: u32,
    hd_brightness: u8,
    nearest_mm: f64,
    farthest_mm: f64,
    hd_stops: u32,
    uses_turntable: bool,
    seconds_per_turn: f64,
}

impl LastScan {
    /// What is chosen now. `laser` is the last pattern, for a turn in HD.
    pub fn new(session: &Session, hd: &HdPanel, laser: LaserPattern) -> Self {
        let (scan, table) = (session.scan(), session.table());
        let (laser, is_hd_turn) = match scan.method() {
            Method::Laser(pattern) => (pattern, hd.waits_for_table),
            Method::HdTurn => (laser, true),
        };
        Self {
            version: VERSION,
            scanner: scan.model().id().to_owned(),
            object: scan.surface(),
            laser,
            is_hd_turn,
            laser_brightness: scan.laser_brightness(),
            hd_brightness: scan.hd_brightness().step(),
            nearest_mm: scan.range().near(),
            farthest_mm: scan.range().far(),
            hd_stops: hd.stops(),
            uses_turntable: table.is_used(),
            seconds_per_turn: table.turn_speed().seconds_per_turn(),
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        let last: Self = settings_file::read(path)?;
        if last.version != VERSION {
            tracing::warn!("{}: unknown version {}", path.display(), last.version);
            return None;
        }
        Some(last)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        settings_file::write(path, self)
    }

    pub fn laser(&self) -> LaserPattern {
        self.laser
    }

    pub fn restore_hd(&self, hd: &mut HdPanel) {
        hd.set_stops(self.hd_stops);
        hd.waits_for_table = self.is_hd_turn;
    }

    /// Brings the choices back. **Connects the turntable if it was in use.**
    /// Nothing moves and no light goes on.
    pub fn commands(&self, scanner: &str) -> Vec<Command> {
        let choices = ScanChoices {
            surface: self.object,
            pattern: self.laser,
            levels: (self.scanner == scanner).then(|| self.levels()).flatten(),
        };
        let mut commands = vec![ScanCommand::Restore(choices).into()];
        match TurnSpeed::new(self.seconds_per_turn) {
            Ok(speed) => commands.push(TurntableCommand::SetTurnSpeed(speed).into()),
            Err(error) => tracing::warn!("{NAME}: {error}"),
        }
        if self.uses_turntable {
            commands.push(TurntableCommand::Use(true).into());
        }
        commands
    }

    fn levels(&self) -> Option<ScanLevels> {
        let hd_brightness = FullFieldBrightness::new(self.hd_brightness);
        let are_numbers = self.nearest_mm.is_finite() && self.farthest_mm.is_finite();
        let (Some(hd_brightness), true) = (hd_brightness, are_numbers) else {
            tracing::warn!("{NAME}: the brightness or the distances are not possible");
            return None;
        };
        Some(ScanLevels {
            laser_brightness: self.laser_brightness,
            hd_brightness,
            range: DistanceRange::new(self.nearest_mm, self.farthest_mm),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use device_api::other_scanner::NoScanners;
    use engine::HdTurn;
    use turntable::simulator::Simulator;

    use super::*;

    fn session() -> Session {
        Session::new(Arc::new(|| {}), Arc::new(NoScanners), |_| {
            Ok(Box::new(Simulator::new().0))
        })
    }

    fn start_with(last: &LastScan) -> (Session, HdPanel) {
        let (mut session, mut hd) = (session(), HdPanel::new());
        last.restore_hd(&mut hd);
        for command in last.commands(session.scan().model().id()) {
            session.execute(command).unwrap();
        }
        (session, hd)
    }

    fn usual() -> LastScan {
        LastScan::new(&session(), &HdPanel::new(), LaserPattern::Single)
    }

    fn chosen() -> LastScan {
        LastScan {
            object: Surface::Dark,
            laser: LaserPattern::Parallel,
            is_hd_turn: true,
            laser_brightness: 7,
            hd_brightness: 4,
            nearest_mm: 200.0,
            farthest_mm: 320.0,
            hd_stops: 36,
            uses_turntable: true,
            seconds_per_turn: 30.0,
            ..usual()
        }
    }

    #[test]
    fn the_next_start_has_the_choices_of_the_last_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(NAME);
        assert_eq!(LastScan::load(&path), None);
        for last in [usual(), chosen()] {
            last.save(&path).unwrap();
            let read = LastScan::load(&path).unwrap();
            assert_eq!(read, last);
            let (session, hd) = start_with(&read);
            assert_eq!(LastScan::new(&session, &hd, LaserPattern::Single), last);
        }
    }

    #[test]
    fn the_table_connects_only_if_it_was_in_use_and_does_not_move() {
        let (session, _) = start_with(&usual());
        assert!(session.table().status().is_none());

        let (session, _) = start_with(&chosen());
        let start = Instant::now();
        while !session.table().is_connected() {
            assert!(start.elapsed() < Duration::from_secs(20), "no connection");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!session.table().is_moving());
        let hd_turn = ScanCommand::SetMethod(Method::HdTurn).into();
        assert!(session.check(&hd_turn).is_ok());
    }

    #[test]
    fn restoring_lights_no_laser_and_moves_nothing() {
        let session = session();
        for command in chosen().commands(session.scan().model().id()) {
            assert_eq!(session.effect(&command), engine::Effect::default());
        }
    }

    #[test]
    fn another_scanner_gets_its_usual_brightness_and_distances() {
        let other = LastScan {
            scanner: "unknown".to_owned(),
            ..chosen()
        };
        let (session, _) = start_with(&other);
        let scan = session.scan();
        assert_eq!(scan.surface(), Surface::Dark);
        assert_eq!(
            scan.laser_brightness(),
            scan.model().brightness(Surface::Dark)
        );
        assert_eq!(scan.range(), DistanceRange::working(scan.model()));
    }

    #[test]
    fn impossible_values_are_corrected_or_left_out() {
        let edited = LastScan {
            laser_brightness: u32::MAX,
            nearest_mm: -5.0,
            farthest_mm: 1e9,
            hd_stops: 100_000,
            seconds_per_turn: 0.1,
            ..chosen()
        };
        let (session, hd) = start_with(&edited);
        let scan = session.scan();
        assert_eq!(scan.laser_brightness(), scan.model().brightest());
        assert_eq!(scan.range().near(), *DistanceRange::LIMITS.start());
        assert_eq!(scan.range().far(), *DistanceRange::LIMITS.end());
        assert_eq!(hd.stops(), *HdTurn::STOPS.end());
        assert_eq!(session.table().turn_speed(), TurnSpeed::default());

        let not_numbers = LastScan {
            nearest_mm: f64::NAN,
            seconds_per_turn: f64::INFINITY,
            ..chosen()
        };
        let too_bright = LastScan {
            hd_brightness: 11,
            ..chosen()
        };
        for edited in [not_numbers, too_bright] {
            let (session, _) = start_with(&edited);
            let scan = session.scan();
            assert_eq!(scan.range(), DistanceRange::working(scan.model()));
        }
    }

    #[test]
    fn a_file_of_a_newer_version_is_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(NAME);
        let newer = LastScan {
            version: VERSION + 1,
            ..chosen()
        };
        newer.save(&path).unwrap();
        assert_eq!(LastScan::load(&path), None);
    }
}
