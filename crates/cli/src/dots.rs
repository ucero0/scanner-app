use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use calibration::Rectifier;
use device::{ReadableFile, STEREO_WIDTH};
use nalgebra::{Point2, Point3};
use recon::{GrayImage, GridFit, find_dots};

use crate::points::load_rectifier;

/// Matching dots may be this many rows apart after rectification.
const ROW_TOLERANCE: f64 = 2.0;
/// Accepted distance from the scanner in millimetres.
const DEPTH: std::ops::RangeInclusive<f64> = 150.0..=600.0;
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
        let matches = match_dots(&dots(&path('L'))?, &dots(&path('R'))?, &rectifier);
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

fn dots(path: &Path) -> Result<Vec<Point2<f64>>> {
    let pixels = fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    let image = GrayImage::new(&pixels, STEREO_WIDTH).context("the image has the wrong size")?;
    Ok(find_dots(image))
}

fn match_dots(left: &[Point2<f64>], right: &[Point2<f64>], rectifier: &Rectifier) -> Matches {
    let right: Vec<_> = right.iter().map(|&p| rectifier.right(p)).collect();
    let mut matches = Matches {
        points: Vec::new(),
        row_errors: Vec::new(),
        ambiguous: 0,
    };
    for left in left.iter().map(|&p| rectifier.left(p)) {
        let mut partners = right.iter().filter(|r| {
            let depth = rectifier.depth(left.x, r.x);
            (r.y - left.y).abs() <= ROW_TOLERANCE && depth.is_some_and(|d| DEPTH.contains(&d))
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
