use std::path::Path;
use std::time::Instant;

use anyhow::{Result, bail};
use device::{RawFrame, ReadableFile};
use recording::{Pace, SessionReader};
use scanning::{Choice, Lines, Scan, ScanSettings, View, laser_sheet, load_rectifier};

use crate::frames::process_all;
use crate::points::{print_error, save_cloud};

/// Points this close to the plate, in millimetres, are taken as the plate.
const PLATE_THICKNESS: f64 = 3.0;

/// Joins the laser lines of all frames into one cloud.
pub fn build_cloud(
    folder: &Path,
    mut settings: ScanSettings,
    choice: Choice,
    board: Option<&Path>,
    save: &Path,
) -> Result<()> {
    let start = Instant::now();
    let mut reader = SessionReader::open(folder, Pace::OnRequest)?;
    let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
    let rectifier = load_rectifier(&file)?;
    settings.lines = Lines::of_recording(&reader)?;
    if let Some(board) = board {
        settings.laser.sheet = Some(laser_sheet(board, &rectifier)?);
    }

    let mut scan = Scan::default();
    let look = |raw: &RawFrame| Ok(View::new(raw, &rectifier, &settings)?);
    process_all(&mut reader, look, |view| {
        scan.add(view);
        Ok(())
    })?;
    let finished = scan.finish(&rectifier)?;
    println!(
        "Tracked {} of {} frames",
        finished.tracked,
        scan.views().len()
    );

    let surface: Vec<_> = finished
        .points
        .iter()
        .map(|p| p.position)
        .filter(|p| finished.plate.covers(p) && p.z.abs() < PLATE_THICKNESS)
        .collect();
    println!(
        "{} laser points, {} of them on the plate",
        finished.points.len(),
        surface.len()
    );
    if !surface.is_empty() {
        let height = surface.iter().map(|p| p.z).sum::<f64>() / surface.len() as f64;
        println!("Average height of the plate over the markers: {height:+.3} mm");
        print_error("Distance from a flat plate", &surface, |p| {
            (p.z - height).abs()
        });
    }
    let object = finished.object(&settings, choice);
    println!("Done in {:.0} s", start.elapsed().as_secs_f64());
    if object.is_empty() {
        bail!("nothing on the plate; use --keep-all to save every point");
    }
    println!("Saving {} points", object.len());
    save_cloud(save, &object)
}
