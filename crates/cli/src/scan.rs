use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use calibration::Rectifier;
use device::{RawFrame, ReadableFile, STEREO_WIDTH, StereoFrame};
use nalgebra::{Isometry3, Point3};
use recon::{DotKind, ProfileSettings, erase_dots};
use recording::{Pace, SessionReader};
use tracking::{MarkerMap, MarkerSettings, Plate, find_pose, locate_markers};

use crate::dots::dots;
use crate::frames::process_all;
use crate::points::{cloud_point, laser_sheet, load_rectifier, print_error, process, save_cloud};

/// Points this close to the plate, in millimetres, are taken as the plate.
const PLATE_THICKNESS: f64 = 3.0;

pub struct ScanSettings {
    pub markers: MarkerSettings,
    pub laser: ProfileSettings,
    /// Points lower than this over the plate are removed, in millimetres.
    pub above: f64,
    pub keep_all: bool,
}

struct View {
    markers: Vec<Point3<f64>>,
    laser: Vec<Point3<f64>>,
}

/// Joins the laser lines of all frames into one cloud.
pub fn build_cloud(
    folder: &Path,
    mut settings: ScanSettings,
    board: Option<&Path>,
    save: &Path,
) -> Result<()> {
    let start = Instant::now();
    let mut reader = SessionReader::open(folder, Pace::OnRequest)?;
    let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
    let rectifier = load_rectifier(&file)?;
    if let Some(board) = board {
        settings.laser.sheet = Some(laser_sheet(board, &rectifier)?);
    }

    let mut views = Vec::new();
    let look = |raw: &RawFrame| view(raw, &rectifier, &settings);
    process_all(&mut reader, look, |view| {
        views.push(view);
        Ok(())
    })?;

    let mut map = views
        .iter()
        .find_map(|v| MarkerMap::start(&v.markers))
        .context("no frame shows enough markers")?;
    for view in &views {
        map.track(&view.markers);
    }
    // The map is best at the end, so every frame is placed again.
    let motions: Vec<_> = views
        .iter()
        .map(|v| find_pose(&v.markers, map.markers()).map(|p| p.motion))
        .collect();
    let tracked = motions.iter().flatten().count();
    println!("Tracked {tracked} of {} frames", views.len());
    let first = motions
        .iter()
        .flatten()
        .next()
        .context("no frame could be tracked")?;
    let scanner = Point3::from(first.translation.vector);
    let plate = Plate::new(map.markers(), &scanner).context("the markers are not on a plate")?;

    let cloud = join(&views, &motions, &plate);
    let surface: Vec<_> = cloud
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| plate.covers(p) && p.z.abs() < PLATE_THICKNESS)
        .collect();
    println!(
        "{} laser points, {} of them on the plate",
        cloud.len(),
        surface.len()
    );
    if !surface.is_empty() {
        let height = surface.iter().map(|p| p.z).sum::<f64>() / surface.len() as f64;
        println!("Average height of the plate over the markers: {height:+.3} mm");
        print_error("Distance from a flat plate", &surface, |p| {
            (p.z - height).abs()
        });
    }
    let object: Vec<_> = cloud
        .into_iter()
        .filter(|(p, _)| settings.keep_all || (plate.covers(p) && p.z >= settings.above))
        .map(|(p, frame)| cloud_point(&p, frame))
        .collect();
    println!("Done in {:.0} s", start.elapsed().as_secs_f64());
    if object.is_empty() {
        bail!("nothing on the plate; use --keep-all to save every point");
    }
    println!("Saving {} points", object.len());
    save_cloud(save, &object)
}

fn view(raw: &RawFrame, rectifier: &Rectifier, settings: &ScanSettings) -> Result<View> {
    let frame = StereoFrame::new(raw)?;
    let (mut left, mut right) = (frame.left().to_vec(), frame.right().to_vec());
    let left_dots = dots(&left, DotKind::Bright)?;
    let right_dots = dots(&right, DotKind::Bright)?;
    let markers = locate_markers(&left_dots, &right_dots, rectifier, &settings.markers);
    erase_dots(&mut left, STEREO_WIDTH, &left_dots);
    erase_dots(&mut right, STEREO_WIDTH, &right_dots);
    Ok(View {
        markers: markers.iter().map(|m| m.position).collect(),
        laser: process(&left, &right, rectifier, &settings.laser)?.points,
    })
}

/// Moves every laser point to its place on the plate, and adds the number of
/// its frame. Frames without a known
/// position are left out.
fn join(
    views: &[View],
    motions: &[Option<Isometry3<f64>>],
    plate: &Plate,
) -> Vec<(Point3<f64>, u32)> {
    let placed = (0..).zip(views.iter().zip(motions));
    placed
        .filter_map(|(frame, (view, motion))| {
            Some((frame, view, plate.from_map * motion.as_ref()?))
        })
        .flat_map(|(frame, view, motion)| view.laser.iter().map(move |p| (motion * p, frame)))
        .collect()
}
