use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use device::recorded_model;
use device_api::RawFrame;
use fusion::write_colored_ply;
use recording::{Pace, SessionReader};
use scanning::{
    Lines, Scan, ScanSettings, View, color_with_photos, laser_sheet, recorded_rectifier,
};

use crate::frames::process_all;
use crate::points::{print_error, save_cloud};
use crate::turn_scan::read_shots;

/// Points this close to the plate, in millimetres, are taken as the plate.
const PLATE_THICKNESS: f64 = 3.0;

/// Joins the laser lines of all frames into one cloud.
pub fn build_cloud(
    folder: &Path,
    mut settings: ScanSettings,
    board: Option<&Path>,
    photos: Option<&Path>,
    save: &Path,
) -> Result<()> {
    let start = Instant::now();
    // Read first, so that a wrong folder shows at once.
    let photos = photos.map(read_shots).transpose()?;
    let mut reader = SessionReader::open(folder, Pace::OnRequest, recorded_model)?;
    let model = reader.model();
    let rectifier = recorded_rectifier(&reader)?;
    settings.lines = Lines::of_recording(&reader)?;
    if let Some(board) = board {
        settings.laser.sheet = Some(laser_sheet(board, model, &rectifier)?);
    }

    let mut scan = Scan::default();
    let look = |raw: &RawFrame| Ok(View::new(&model.stereo_frame(raw)?, &rectifier, &settings)?);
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
    let object = finished.object(&settings);
    println!("Done in {:.0} s", start.elapsed().as_secs_f64());
    if object.is_empty() {
        bail!("nothing on the plate; use --keep-all to save every point");
    }
    let saved_markers: Vec<_> = finished.markers.iter().map(|m| m.cast()).collect();
    let Some((calibration, stops)) = photos else {
        println!("Saving {} points", object.len());
        return save_cloud(save, &object, &saved_markers);
    };
    let markers = &finished.markers;
    let colored = color_with_photos(&object, markers, &stops, &calibration, &settings.markers)?;
    println!(
        "The photos share {} of {} markers, within {:.3} mm",
        colored.shared_markers,
        markers.len(),
        colored.marker_error
    );
    println!(
        "Left out {} stray points and {} that no photo shows",
        colored.strays, colored.unseen
    );
    println!("Saving {} coloured points", colored.points.len());
    write_colored_ply(save, &colored.points, &saved_markers)
        .with_context(|| format!("could not write {}", save.display()))?;
    println!("Saved {}", save.display());
    Ok(())
}
