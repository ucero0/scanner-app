use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use device::{ReadableFile, StereoFrame};
use fusion::{CloudPoint, write_ply};
use nalgebra::{Point3, Vector3};
use recon::{LineFit, PlaneFit, Profile, ProfileSettings};
use recording::{FrameSource, Pace, SessionReader};
use scanning::{Lines, board_profiles, laser_profile, laser_sheet, load_rectifier};

pub fn from_recording(
    folder: &Path,
    frame: usize,
    mut settings: ProfileSettings,
    board: Option<&Path>,
    save: Option<&Path>,
) -> Result<()> {
    let mut reader = SessionReader::open(folder, Pace::OnRequest)?;
    let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
    let rectifier = load_rectifier(&file)?;
    if let Some(board) = board {
        settings.sheet = Some(laser_sheet(board, &rectifier)?);
    }
    let lines = Lines::of_recording(&reader)?;
    let mut raw = None;
    for _ in 0..=frame {
        raw = reader.next_frame(Duration::ZERO)?;
    }
    let raw = raw.with_context(|| format!("the recording has no frame {frame}"))?;
    let stereo = StereoFrame::new(&raw)?;

    let start = Instant::now();
    let lines = lines.in_frame(stereo.direction());
    let profile = laser_profile(stereo.left(), stereo.right(), &rectifier, lines, &settings)?;
    println!("Processed in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    print_profile(&profile);
    if profile.points.is_empty() {
        bail!("no 3D points; is the object outside the --near and --far range?");
    }
    print_extent(&profile.points);
    if lines.is_none()
        && let Some(plane) = PlaneFit::new(&profile.points)
    {
        // One laser line is a flat sheet of light, whatever it hits.
        print_error("Distance from one flat sheet", &profile.points, |p| {
            plane.distance(p)
        });
    }
    save_points(save, &profile.points)
}

pub fn from_board(folder: &Path, calibration: &Path, save: Option<&Path>) -> Result<()> {
    let file = calibration.join(ReadableFile::StereoCalibration.file_name());
    let file = fs::read(&file).with_context(|| format!("could not read {}", file.display()))?;
    let rectifier = load_rectifier(&file)?;
    let positions = board_profiles(folder, &rectifier)?;
    for (index, profile) in positions.iter().enumerate() {
        print!("Position {index}: ");
        print_profile(profile);
        if let Some(line) = LineFit::new(&profile.points) {
            print_error("  Distance from a straight line", &profile.points, |p| {
                line.distance(p)
            });
        }
    }
    let all: Vec<_> = positions.into_iter().flat_map(|p| p.points).collect();
    if all.is_empty() {
        bail!("no 3D points found in {}", folder.display());
    }
    println!("All positions: {} points", all.len());
    print_extent(&all);
    if let Some(plane) = PlaneFit::new(&all) {
        print_error("Distance from one flat sheet", &all, |p| plane.distance(p));
    }
    save_points(save, &all)
}

fn print_profile(profile: &Profile) {
    println!(
        "{} points, {} ambiguous, {} without a match",
        profile.points.len(),
        profile.ambiguous,
        profile.unmatched
    );
}

fn print_extent(points: &[Point3<f64>]) {
    for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
        let values = points.iter().map(|p| p[axis]);
        let low = values.clone().fold(f64::INFINITY, f64::min);
        let high = values.fold(f64::NEG_INFINITY, f64::max);
        println!("  {name}: {low:.1} to {high:.1} mm");
    }
}

pub fn print_error(label: &str, points: &[Point3<f64>], distance: impl Fn(&Point3<f64>) -> f64) {
    let mut errors: Vec<f64> = points.iter().map(distance).collect();
    errors.sort_by(f64::total_cmp);
    let Some(largest) = errors.last() else {
        return;
    };
    let mean_square = errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64;
    println!(
        "{label}: typical {:.3} mm, 95% within {:.3} mm, largest {largest:.3} mm",
        mean_square.sqrt(),
        errors[errors.len() * 95 / 100],
    );
}

fn save_points(path: Option<&Path>, points: &[Point3<f64>]) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    let points: Vec<_> = points
        .iter()
        .map(|p| CloudPoint {
            position: p.cast(),
            frame: 0,
            distance: 0.0,
            to_scanner: Vector3::zeros(),
        })
        .collect();
    save_cloud(path, &points, &[])
}

pub fn save_cloud(path: &Path, points: &[CloudPoint], markers: &[Point3<f32>]) -> Result<()> {
    write_ply(path, points, markers)
        .with_context(|| format!("could not write {}", path.display()))?;
    println!("Saved {}", path.display());
    Ok(())
}
