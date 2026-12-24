//! Scans an object on the turntable in Full-field HD with colour: turn a step,
//! stop, take a shot and a photo (story H-03).

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use device::{connect, recorded_model};
use device_api::{DepthSize, FullFieldBrightness, RawFrame};
use fusion::write_colored_ply;
use scanning::{DepthCalibration, Stop, join_shots};
use tracking::MarkerSettings;
use turntable::{TurnAngle, TurnSpeed, Turntable};
use turntable_bluetooth::BluetoothLink;

use crate::calibration_folder::{self, read_file as read};
use crate::shots::{ShotCamera, read_calibration};
use crate::turntable_control;
use crate::video::{check_laser_allowed, watch_for_interrupt};

/// For the object to come to rest. Revo Scan waits 0.1 seconds.
const REST: Duration = Duration::from_millis(300);
const TABLE_INTERVAL: Duration = Duration::from_millis(50);
const RESULT: &str = "scan.ply";
/// Holds the id of the scanner's model. Folders from before 2026-12-24 don't have
/// it.
const MODEL_FILE: &str = "scanner.txt";

#[derive(clap::Args)]
pub struct TurnScanArgs {
    /// Number of stops in a full turn
    #[arg(long, default_value_t = 24, value_parser = clap::value_parser!(u32).range(8..=72))]
    stops: u32,
    /// Take only this many of the stops, for a short test
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=72))]
    only: Option<u32>,
    /// How fast the table turns. Slower is safer for objects that stand loosely
    #[arg(long, default_value_t = 60.0)]
    seconds_per_turn: f64,
}

/// Takes all shots into a new folder, then joins them.
pub fn scan(
    folder: &Path,
    args: &TurnScanArgs,
    brightness: FullFieldBrightness,
    above: f64,
    allow_laser: bool,
) -> Result<()> {
    check_laser_allowed(allow_laser)?;
    let angle = TurnAngle::new(360.0 / f64::from(args.stops))?;
    let speed = TurnSpeed::new(args.seconds_per_turn)?;
    let stops = args.only.map_or(args.stops, |only| only.min(args.stops));
    fs::create_dir(folder)
        .with_context(|| format!("could not create a new folder {}", folder.display()))?;

    let interrupted = watch_for_interrupt()?;
    let model = {
        let scanner = connect()?;
        let (_, files) = read_calibration(&*scanner)?;
        calibration_folder::write(folder, &files)?;
        scanner.model()
    };
    write(&folder.join(MODEL_FILE), model.id().as_bytes())?;
    // Before the camera, so that its light is not on while we look for the table.
    let mut table = turntable_control::connect(&|| !interrupted.load(Ordering::Relaxed))?;
    if table.is_turning() {
        bail!("the table is turning, started by another program; use `turntable stop` first");
    }
    let mut camera = ShotCamera::open(
        model,
        DepthSize::Full,
        brightness,
        true,
        interrupted.clone(),
    )?;
    let start = Instant::now();
    for stop in 0..stops {
        write(&shot_path(folder, stop), &camera.depth()?.data)?;
        write(&photo_path(folder, stop), &camera.photo()?.data)?;
        println!(
            "Stop {} of {stops} after {:.0} s",
            stop + 1,
            start.elapsed().as_secs_f64()
        );
        // Also after the last stop, so that a full turn ends where it began.
        turn(&mut table, angle, speed, &interrupted)?;
    }
    drop(camera);
    drop(table);
    join(folder, above)
}

/// Joins shots that were taken before.
pub fn join(folder: &Path, above: f64) -> Result<()> {
    let (calibration, stops) = read_shots(folder)?;
    let start = Instant::now();
    let joined = join_shots(&stops, &calibration, &MarkerSettings::default(), above)?;
    println!(
        "Placed {} of {} stops with {} markers",
        joined.placement.tracked(),
        stops.len(),
        joined.markers.len()
    );
    for (stop, error) in (1..).zip(&joined.placement.marker_errors) {
        match error {
            Some(error) => println!("Stop {stop}: markers fit within {error:.3} mm"),
            None => println!("Stop {stop}: too few known markers"),
        }
    }
    let path = folder.join(RESULT);
    let markers: Vec<_> = joined.markers.iter().map(|m| m.cast()).collect();
    write_colored_ply(&path, &joined.points, &markers)
        .with_context(|| format!("could not write {}", path.display()))?;
    println!(
        "Saved {} coloured points to {} in {:.1} s",
        joined.points.len(),
        path.display(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The shots and photos of an earlier turn-scan, with their calibration.
pub fn read_shots(folder: &Path) -> Result<(DepthCalibration, Vec<Stop>)> {
    let id = folder.join(MODEL_FILE);
    let id = id.exists().then(|| fs::read_to_string(&id)).transpose()?;
    let model =
        recorded_model(id.as_deref()).context("these shots come from an unknown scanner")?;
    let files = calibration_folder::read(folder, model, &DepthCalibration::PARTS)?;
    let calibration = DepthCalibration::new(model, &files)?;
    let stops = (0..)
        .take_while(|&stop| shot_path(folder, stop).exists())
        // A scan that was interrupted can end with a shot without its photo.
        .take_while(|&stop| photo_path(folder, stop).exists())
        .map(|stop| read_stop(folder, stop))
        .collect::<Result<Vec<_>>>()?;
    if stops.is_empty() {
        bail!("there are no shots in {}", folder.display());
    }
    Ok((calibration, stops))
}

fn turn(
    table: &mut Turntable<BluetoothLink>,
    angle: TurnAngle,
    speed: TurnSpeed,
    interrupted: &Arc<AtomicBool>,
) -> Result<()> {
    table.turn(angle, speed)?;
    while table.is_turning() {
        if interrupted.load(Ordering::Relaxed) {
            // Dropping the table stops it.
            bail!("stopped with Ctrl+C");
        }
        table.update(TABLE_INTERVAL)?;
    }
    if !table.take_turn_end().is_some_and(|end| end.is_complete) {
        bail!("the turntable stopped before the end of its step");
    }
    thread::sleep(REST);
    Ok(())
}

fn shot_path(folder: &Path, stop: u32) -> std::path::PathBuf {
    folder.join(format!("{stop:02}-shot.bin"))
}

fn photo_path(folder: &Path, stop: u32) -> std::path::PathBuf {
    folder.join(format!("{stop:02}-photo.nv12"))
}

fn read_stop(folder: &Path, stop: u32) -> Result<Stop> {
    let frame = |path: &Path| -> Result<RawFrame> {
        Ok(RawFrame {
            number: stop.into(),
            time: Duration::ZERO,
            data: read(path)?,
        })
    };
    Ok(Stop {
        shot: frame(&shot_path(folder, stop))?,
        photo: frame(&photo_path(folder, stop))?,
    })
}

fn write(path: &Path, data: &[u8]) -> Result<()> {
    fs::write(path, data).with_context(|| format!("could not write {}", path.display()))
}
