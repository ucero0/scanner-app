//! Scans an object on the turntable in Full-field HD with colour: take a shot
//! and a photo, turn a step, stop, and so on (story H-03).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use device_api::{DepthSize, Scanners};
use nalgebra::Point3;
use recording::{ShotWriter, Stop};
use scanning::{
    Control, DepthCalibration, ScanError, ShotCamera, ShotPreview, Shots, Standby, Watcher,
};
use turntable::{Connect, Link, TurnSpeed, Turntable};

use crate::joining::JoinNews;
use crate::{EngineError, HdTurn};

/// For the object to come to rest. Revo Scan waits 0.1 seconds.
const REST: Duration = Duration::from_millis(300);
const TABLE_INTERVAL: Duration = Duration::from_millis(50);

/// What the shots need from outside.
pub(crate) struct Devices {
    pub scanners: Arc<dyn Scanners>,
    /// Has the scanner between scans, and must let it go first.
    pub standby: Arc<Standby>,
    /// A paused laser scan that this turn belongs to. It has the scanner too.
    pub laser_scan: Option<Arc<Control>>,
    /// Markers from earlier parts of the same scan, as shown on screen.
    pub known: Vec<Point3<f64>>,
    pub connect_table: Connect,
    pub speed: TurnSpeed,
}

/// Saves the shots of all stops in a new folder. **Turns the light on and moves
/// the table.** Both are off again when it returns, whatever happened.
pub(crate) fn take(
    turn: &HdTurn,
    devices: &Devices,
    watcher: Watcher,
    report: &(dyn Fn(JoinNews) + Sync),
) -> Result<(), EngineError> {
    // Before anything starts, so that a bad folder never costs a scan.
    let writer = ShotWriter::create(&turn.folder)?;
    if let Some(scan) = &devices.laser_scan {
        scan.let_go_of_camera();
    }
    devices.standby.release();
    let model = devices.scanners.connected_model();
    let model = model.map_err(ScanError::from)?;
    let (calibration, files) = DepthCalibration::read(&*devices.scanners, model)?;
    writer.write_scanner(model, &files)?;
    // Before the camera, so that its light is not on while we look for the table.
    report(JoinNews::LookingForTable);
    let table = Turntable::new((devices.connect_table)(watcher.is_wanted)?)?;
    report(JoinNews::TableConnected {
        version: table.firmware().to_owned(),
    });
    if table.is_turning() {
        return Err(EngineError::TableTurning);
    }
    thread::scope(|scope| {
        // The preview has its own thread, so that the turn never waits for it.
        let (stops, taken) = channel();
        let preview = (turn.above, devices.known.clone());
        scope.spawn(move || show_stops(&taken, &calibration, preview, report));
        // These are dropped before the scope waits for that thread: first the
        // light goes off, then the table stops.
        let mut table = table;
        let mut camera = ShotCamera::open(
            devices.scanners.clone(),
            model,
            DepthSize::Full,
            turn.brightness,
            true,
            watcher,
        )?;
        let keep = |number, stop: Stop| {
            writer.write_shot(number, &stop.shot)?;
            writer.write_photo(number, &stop.photo)?;
            report(JoinNews::StopTaken {
                number: number + 1,
                of: turn.stops,
            });
            // Without a preview, the turn still goes on.
            _ = stops.send(stop);
            Ok(())
        };
        take_stops(
            turn,
            devices.speed,
            &mut camera,
            &mut table,
            keep,
            watcher.is_wanted,
        )
    })
}

/// Reports what is known after every stop, until the turn has ended.
fn show_stops(
    taken: &Receiver<Stop>,
    calibration: &DepthCalibration,
    (above, known): (f64, Vec<Point3<f64>>),
    report: &dyn Fn(JoinNews),
) {
    let mut preview = ShotPreview::new(calibration, above, known);
    for stop in taken {
        match preview.add(&stop) {
            Ok(update) => report(JoinNews::StopSeen(Box::new(update))),
            // Joining the saved shots will tell the user.
            Err(error) => tracing::warn!(%error, "a stop can't be shown"),
        }
    }
}

fn take_stops<L: Link>(
    turn: &HdTurn,
    speed: TurnSpeed,
    camera: &mut impl Shots,
    table: &mut Turntable<L>,
    keep: impl Fn(u32, Stop) -> Result<(), EngineError>,
    is_wanted: &dyn Fn() -> bool,
) -> Result<(), EngineError> {
    for number in 0..turn.stops {
        let shot = camera.depth()?;
        let photo = camera.photo()?;
        keep(number, Stop { shot, photo })?;
        // Also after the last stop, so that a full turn ends where it began.
        table.turn(turn.step, speed)?;
        while table.is_turning() {
            if !is_wanted() {
                // Dropping the table stops it.
                return Err(ScanError::Cancelled.into());
            }
            table.update(TABLE_INTERVAL)?;
        }
        if !table.take_turn_end().is_some_and(|end| end.is_complete) {
            return Err(EngineError::StepNotFinished);
        }
        thread::sleep(REST);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use device_api::other_scanner::{NoScanners, recorded_model};
    use device_api::{FullFieldBrightness, RawFrame};
    use recording::ShotReader;
    use turntable::simulator::{Simulator, Switches};
    use turntable::{TurnAngle, TurntableError};

    use super::*;

    /// Checks at every picture that the table stands still.
    struct Camera<'a> {
        table: Switches,
        turns: usize,
        taken: &'a Cell<usize>,
    }

    impl Camera<'_> {
        fn picture(&self) -> RawFrame {
            self.taken.set(self.taken.get() + 1);
            RawFrame {
                number: 0,
                time: Duration::ZERO,
                data: vec![self.taken.get() as u8],
            }
        }
    }

    fn turns(table: &Switches) -> usize {
        let sent = table.sent();
        sent.iter().filter(|m| m.contains("TURNANGLE=")).count()
    }

    impl Shots for Camera<'_> {
        fn depth(&mut self) -> Result<RawFrame, ScanError> {
            assert_eq!(turns(&self.table), self.turns, "one turn after each stop");
            self.turns += 1;
            Ok(self.picture())
        }

        fn photo(&mut self) -> Result<RawFrame, ScanError> {
            Ok(self.picture())
        }
    }

    fn hd_turn(folder: std::path::PathBuf) -> HdTurn {
        HdTurn {
            folder,
            step: TurnAngle::new(120.0).unwrap(),
            stops: 3,
            brightness: FullFieldBrightness::new(1).unwrap(),
            above: 1.0,
        }
    }

    #[test]
    fn every_stop_is_saved_before_the_table_turns_on() {
        for wanted_pictures in [6, 3] {
            let place = tempfile::tempdir().unwrap();
            let turn = hd_turn(place.path().join("turn"));
            let writer = ShotWriter::create(&turn.folder).unwrap();
            let (simulator, switches) = Simulator::new();
            let mut table = Turntable::new(simulator).unwrap();
            let taken = Cell::new(0);
            let mut camera = Camera {
                table: switches.clone(),
                turns: 0,
                taken: &taken,
            };
            let kept = RefCell::new(Vec::new());
            let result = take_stops(
                &turn,
                TurnSpeed::default(),
                &mut camera,
                &mut table,
                |number, stop| {
                    kept.borrow_mut().push(number);
                    writer.write_shot(number, &stop.shot)?;
                    Ok(writer.write_photo(number, &stop.photo)?)
                },
                &|| taken.get() <= wanted_pictures,
            );
            drop(table);
            let stops = ShotReader::open(&turn.folder, recorded_model)
                .unwrap()
                .stops()
                .unwrap();
            let is_complete = wanted_pictures == 6;
            assert_eq!(stops.len(), if is_complete { 3 } else { 2 });
            assert_eq!(stops[1].photo.data, [4]);
            assert_eq!(kept.borrow().len(), stops.len());
            assert_eq!(turns(&switches), stops.len());
            if is_complete {
                result.unwrap();
            } else {
                let error = result.unwrap_err();
                assert!(matches!(error, EngineError::Scan(ScanError::Cancelled)));
                assert!(switches.sent().iter().any(|m| m.contains("STOP")));
            }
        }
    }

    #[test]
    fn nothing_starts_without_a_new_folder_or_a_scanner() {
        let place = tempfile::tempdir().unwrap();
        let scanners: Arc<dyn Scanners> = Arc::new(NoScanners);
        let devices = Devices {
            standby: Arc::new(Standby::new(scanners.clone(), |_| {})),
            scanners,
            laser_scan: None,
            known: Vec::new(),
            connect_table: |_| -> Result<_, TurntableError> { panic!("too early") },
            speed: TurnSpeed::default(),
        };
        let watcher = Watcher {
            is_wanted: &|| true,
            report: &|_| {},
        };
        let take = |folder| take(&hd_turn(folder), &devices, watcher, &|_| {}).unwrap_err();
        assert!(matches!(
            take(place.path().to_owned()),
            EngineError::Recording(_)
        ));
        let error = take(place.path().join("new"));
        assert!(matches!(error, EngineError::Scan(ScanError::Connect(_))));
    }
}
