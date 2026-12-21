use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use calibration::Rectifier;
use device::{ReadableFile, STEREO_WIDTH, StereoFrame};
use nalgebra::{Point2, Point3};
use recon::{DotKind, GrayImage, GridFit, find_dots};
use recording::{FrameSource, Pace, SessionReader};

use crate::points::load_rectifier;

/// Matching dots may be this many rows apart after rectification.
const ROW_TOLERANCE: f64 = 2.0;
/// Accepted distance from the scanner in millimetres.
const BOARD_DEPTH: RangeInclusive<f64> = 150.0..=600.0;
/// Long enough to measure well with calipers.
const SPACES: f64 = 8.0;

struct Matches {
    points: Vec<Point3<f64>>,
    row_errors: Vec<f64>,
    ambiguous: usize,
}

pub fn measure(folder: &Path, calibration: &Path) -> Result<()> {
    let file = calibration.join(ReadableFile::StereoCalibration.file_name());
    let file = fs::read(&file).with_context(|| format!("could not read {}", file.display()))?;
    let rectifier = load_rectifier(&file)?;
    let (mut rows, mut columns, mut row_errors) = (Vec::new(), Vec::new(), Vec::new());
    for index in 0.. {
        let path = |side| folder.join(format!("IRData{side}{index}.bin"));
        if !path('L').exists() {
            break;
        }
        let matches = match_dots(
            &dots(&read(&path('L'))?, DotKind::Dark)?,
            &dots(&read(&path('R'))?, DotKind::Dark)?,
            &rectifier,
            &BOARD_DEPTH,
        );
        print!(
            "Position {index}: {} dots, {} ambiguous",
            matches.points.len(),
            matches.ambiguous
        );
        row_errors.extend(matches.row_errors);
        let Some(grid) = GridFit::new(&matches.points) else {
            println!(", no grid found");
            continue;
        };
        let distance =
            matches.points.iter().map(|p| p.z).sum::<f64>() / matches.points.len() as f64;
        println!(
            ", {distance:.0} mm away; spacing {:.4} by {:.4} mm, {} in grid, error {:.3} mm",
            grid.along_rows.norm(),
            grid.along_columns.norm(),
            grid.errors.len(),
            root_mean_square(&grid.errors),
        );
        rows.push(grid.along_rows.norm());
        columns.push(grid.along_columns.norm());
    }
    if rows.is_empty() {
        bail!("no dot grid found in {}", folder.display());
    }
    print_spacing("Along image rows", &rows);
    print_spacing("Along image columns", &columns);
    println!(
        "Row error of matching dots: average {:+.3}, typical {:.3} pixels ({} dots)",
        mean(&row_errors),
        root_mean_square(&row_errors),
        row_errors.len()
    );
    Ok(())
}

/// Measures a flat grid of reflective markers in every frame of a recording.
pub fn measure_markers(folder: &Path, depth: &RangeInclusive<f64>) -> Result<()> {
    let mut reader = SessionReader::open(folder, Pace::OnRequest)?;
    let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
    let rectifier = load_rectifier(&file)?;
    let (mut rows, mut columns, mut row_errors) = (Vec::new(), Vec::new(), Vec::new());
    let (mut fit_errors, mut fewest, mut most) = (Vec::new(), usize::MAX, 0);
    while let Some(raw) = reader.next_frame(Duration::ZERO)? {
        let frame = StereoFrame::new(&raw)?;
        let left = dots(frame.left(), DotKind::Bright)?;
        let right = dots(frame.right(), DotKind::Bright)?;
        let matches = match_dots(&left, &right, &rectifier, depth);
        let Some(grid) = GridFit::new(&matches.points) else {
            continue;
        };
        fewest = fewest.min(grid.errors.len());
        most = most.max(grid.errors.len());
        rows.push(grid.along_rows.norm());
        columns.push(grid.along_columns.norm());
        fit_errors.extend(grid.errors);
        row_errors.extend(matches.row_errors);
    }
    if rows.is_empty() {
        bail!("no marker grid found; is it inside the --near and --far range?");
    }
    println!(
        "{} frames, {fewest} to {most} markers in the grid",
        rows.len()
    );
    print_spacing("Along image rows", &rows);
    print_spacing("Along image columns", &columns);
    println!(
        "Distance from a perfect flat grid: typical {:.3} mm",
        root_mean_square(&fit_errors)
    );
    println!(
        "Row error of matching markers: average {:+.3}, typical {:.3} pixels",
        mean(&row_errors),
        root_mean_square(&row_errors)
    );
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("could not read {}", path.display()))
}

fn dots(pixels: &[u8], kind: DotKind) -> Result<Vec<Point2<f64>>> {
    let image = GrayImage::new(pixels, STEREO_WIDTH).context("the image has the wrong size")?;
    Ok(find_dots(image, kind))
}

fn match_dots(
    left: &[Point2<f64>],
    right: &[Point2<f64>],
    rectifier: &Rectifier,
    range: &RangeInclusive<f64>,
) -> Matches {
    let right: Vec<_> = right.iter().map(|&p| rectifier.right(p)).collect();
    let mut matches = Matches {
        points: Vec::new(),
        row_errors: Vec::new(),
        ambiguous: 0,
    };
    for left in left.iter().map(|&p| rectifier.left(p)) {
        let mut partners = right.iter().filter(|r| {
            let depth = rectifier.depth(left.x, r.x);
            (r.y - left.y).abs() <= ROW_TOLERANCE && depth.is_some_and(|d| range.contains(&d))
        });
        match (partners.next(), partners.next()) {
            (Some(partner), None) => {
                matches
                    .points
                    .extend(rectifier.triangulate(left, partner.x));
                matches.row_errors.push(partner.y - left.y);
            }
            (Some(_), Some(_)) => matches.ambiguous += 1,
            (None, _) => {}
        }
    }
    matches
}

fn print_spacing(label: &str, spacings: &[f64]) {
    let average = mean(spacings);
    let deviations: Vec<_> = spacings.iter().map(|s| s - average).collect();
    println!(
        "{label}: {average:.4} mm (varies by {:.4}); {SPACES} spaces = {:.2} mm",
        root_mean_square(&deviations),
        average * SPACES
    );
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn root_mean_square(values: &[f64]) -> f64 {
    (values.iter().map(|v| v * v).sum::<f64>() / values.len() as f64).sqrt()
}
