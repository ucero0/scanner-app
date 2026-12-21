use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use calibration::{Rectifier, StereoCalibration};
use device::{ReadableFile, STEREO_WIDTH, StereoFrame};
use nalgebra::Point3;
use recon::{
    GrayImage, LineFit, LineSettings, PlaneFit, Profile, ProfileSettings, Stroke, build_profile,
    find_strokes,
};
use recording::{FrameSource, Pace, SessionReader};

/// The scanner writes data over the first pixels of the left image.
const HEADER_PIXELS: usize = 100;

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
    let mut raw = None;
    for _ in 0..=frame {
        raw = reader.next_frame(Duration::ZERO)?;
    }
    let raw = raw.with_context(|| format!("the recording has no frame {frame}"))?;
    let stereo = StereoFrame::new(&raw)?;

    let start = Instant::now();
    let profile = process(stereo.left(), stereo.right(), &rectifier, &settings)?;
    println!("Processed in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    print_profile(&profile);
    if profile.points.is_empty() {
        bail!("no 3D points; is the object outside the --near and --far range?");
    }
    print_extent(&profile.points);
    if let Some(plane) = PlaneFit::new(&profile.points) {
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

/// Where the laser shines, measured on the board images.
pub fn laser_sheet(folder: &Path, rectifier: &Rectifier) -> Result<PlaneFit> {
    let profiles = board_profiles(folder, rectifier)?;
    let points: Vec<_> = profiles.into_iter().flat_map(|p| p.points).collect();
    PlaneFit::new(&points).context("the board images gave no 3D points")
}

/// One profile per board position: LaserDataL0.bin with LaserDataR0.bin, etc.
fn board_profiles(folder: &Path, rectifier: &Rectifier) -> Result<Vec<Profile>> {
    let path = |side, index| folder.join(format!("LaserData{side}{index}.bin"));
    (0..)
        .take_while(|&i| path('L', i).exists())
        .map(|i| {
            let (left, right) = (fs::read(path('L', i))?, fs::read(path('R', i))?);
            process(&left, &right, rectifier, &ProfileSettings::default())
        })
        .collect()
}

pub fn load_rectifier(file: &[u8]) -> Result<Rectifier> {
    let text = std::str::from_utf8(file).context("the calibration is not text")?;
    Ok(Rectifier::new(&StereoCalibration::from_yaml(text)?)?)
}

pub fn process(
    left: &[u8],
    right: &[u8],
    rectifier: &Rectifier,
    settings: &ProfileSettings,
) -> Result<Profile> {
    let mut left = left.to_vec();
    left.iter_mut().take(HEADER_PIXELS).for_each(|p| *p = 0);
    Ok(build_profile(
        &strokes(&left)?,
        &strokes(right)?,
        rectifier,
        settings,
    ))
}

fn strokes(pixels: &[u8]) -> Result<Vec<Stroke>> {
    let image = GrayImage::new(pixels, STEREO_WIDTH).context("the image has the wrong size")?;
    Ok(find_strokes(image, &LineSettings::default()))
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
    let points: Vec<_> = points.iter().map(|&p| (p, 0)).collect();
    save_cloud(path, &points)
}

/// Saves points with the number of the frame each one came from.
pub fn save_cloud(path: &Path, points: &[(Point3<f64>, u32)]) -> Result<()> {
    let mut file = BufWriter::new(fs::File::create(path)?);
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\ncomment millimetres\nelement vertex {}\n\
         property float x\nproperty float y\nproperty float z\nproperty uint frame\nend_header\n",
        points.len()
    )?;
    for (point, frame) in points {
        for value in point.iter() {
            file.write_all(&(*value as f32).to_le_bytes())?;
        }
        file.write_all(&frame.to_le_bytes())?;
    }
    file.flush()?;
    println!("Saved {}", path.display());
    Ok(())
}
