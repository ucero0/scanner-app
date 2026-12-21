use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use calibration::Rectifier;
use device::{ReadableFile, STEREO_WIDTH, StereoFrame};
use nalgebra::Point3;
use recon::{Dot, DotKind, GrayImage, GridFit, find_dots};
use recording::{FrameSource, Pace, SessionReader};
use tracking::{MarkerSettings, locate_markers};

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
}

/// Board measurements from several images.
#[derive(Default)]
struct BoardSpacing {
    rows: Vec<f64>,
    columns: Vec<f64>,
    row_errors: Vec<f64>,
    fit_errors: Vec<f64>,
    distances: Vec<f64>,
}

impl BoardSpacing {
    /// Returns whether the images show a grid.
    fn add(&mut self, left: &[u8], right: &[u8], rectifier: &Rectifier) -> Result<bool> {
        let left = dots(left, DotKind::Dark)?;
        let right = dots(right, DotKind::Dark)?;
        let matches = match_dots(&left, &right, rectifier);
        let Some(grid) = GridFit::new(&matches.points) else {
            return Ok(false);
        };
        self.rows.push(grid.along_rows.norm());
        self.columns.push(grid.along_columns.norm());
        self.row_errors.extend(matches.row_errors);
        self.fit_errors.extend(grid.errors);
        self.distances.extend(matches.points.iter().map(|p| p.z));
        Ok(true)
    }

    fn print(&self) {
        println!("Distance to the board: {:.0} mm", mean(&self.distances));
        print_spacing("Along image rows", &self.rows);
        print_spacing("Along image columns", &self.columns);
        println!(
            "Distance from a perfect flat grid: typical {:.3} mm",
            root_mean_square(&self.fit_errors)
        );
        println!(
            "Row error of matching dots: average {:+.3}, typical {:.3} pixels ({} dots)",
            mean(&self.row_errors),
            root_mean_square(&self.row_errors),
            self.row_errors.len()
        );
    }
}

/// Measures the board in a recording, or in a folder of Revo Scan's images.
pub fn measure(folder: &Path, calibration: &Path) -> Result<()> {
    let mut board = BoardSpacing::default();
    let mut images = 0;
    let mut without_grid = Vec::new();
    if folder.join("session.toml").exists() {
        let mut reader = SessionReader::open(folder, Pace::OnRequest)?;
        let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
        let rectifier = load_rectifier(&file)?;
        while let Some(raw) = reader.next_frame(Duration::ZERO)? {
            let frame = StereoFrame::new(&raw)?;
            if !board.add(frame.left(), frame.right(), &rectifier)? {
                without_grid.push(images);
            }
            images += 1;
        }
    } else {
        let file = read(&calibration.join(ReadableFile::StereoCalibration.file_name()))?;
        let rectifier = load_rectifier(&file)?;
        let path = |side, index| folder.join(format!("IRData{side}{index}.bin"));
        while path('L', images).exists() {
            let (left, right) = (read(&path('L', images))?, read(&path('R', images))?);
            if !board.add(&left, &right, &rectifier)? {
                without_grid.push(images);
            }
            images += 1;
        }
    }
    if without_grid.len() == images {
        bail!(
            "no dot grid found in the {images} image pairs of {}",
            folder.display()
        );
    }
    println!(
        "Grid found in {} of {images} image pairs",
        images - without_grid.len()
    );
    if !without_grid.is_empty() {
        println!("Image pairs without a grid: {without_grid:?}");
    }
    board.print();
    Ok(())
}

/// Measures the reflective markers in every frame of a recording.
pub fn measure_markers(folder: &Path, settings: &MarkerSettings) -> Result<()> {
    let mut reader = SessionReader::open(folder, Pace::OnRequest)?;
    let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
    let rectifier = load_rectifier(&file)?;
    let (mut rows, mut columns, mut fit_errors) = (Vec::new(), Vec::new(), Vec::new());
    let (mut row_errors, mut diameters) = (Vec::new(), Vec::new());
    let mut far_apart = Vec::new();
    let (mut frames, mut fewest, mut most) = (0, usize::MAX, 0);
    while let Some(raw) = reader.next_frame(Duration::ZERO)? {
        let frame = StereoFrame::new(&raw)?;
        let left = dots(frame.left(), DotKind::Bright)?;
        let right = dots(frame.right(), DotKind::Bright)?;
        let markers = locate_markers(&left, &right, &rectifier, settings);
        frames += 1;
        fewest = fewest.min(markers.len());
        most = most.max(markers.len());
        row_errors.extend(markers.iter().map(|m| m.row_error));
        diameters.extend(markers.iter().map(|m| m.diameter));
        let points: Vec<_> = markers.iter().map(|m| m.position).collect();
        if let [first, .., last] = points[..] {
            far_apart.push((last - first).norm());
        }
        if let Some(grid) = GridFit::new(&points) {
            rows.push(grid.along_rows.norm());
            columns.push(grid.along_columns.norm());
            fit_errors.extend(grid.errors);
        }
    }
    if diameters.is_empty() {
        bail!("no markers of {} mm found", settings.diameter);
    }
    println!("{frames} frames with {fewest} to {most} markers");
    println!(
        "Diameter: {:.2} mm (varies by {:.2})",
        mean(&diameters),
        spread(&diameters)
    );
    println!(
        "Row error: average {:+.3}, typical {:.3} pixels",
        mean(&row_errors),
        root_mean_square(&row_errors)
    );
    // Only comparable when every frame shows the same markers.
    if fewest == most && !far_apart.is_empty() {
        println!(
            "First to last marker: {:.3} mm (varies by {:.4})",
            mean(&far_apart),
            spread(&far_apart)
        );
    }
    if rows.is_empty() {
        println!("The markers do not form a regular grid");
        return Ok(());
    }
    println!("Regular grid in {} frames", rows.len());
    print_spacing("Along image rows", &rows);
    print_spacing("Along image columns", &columns);
    println!(
        "Distance from a perfect flat grid: typical {:.3} mm",
        root_mean_square(&fit_errors)
    );
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("could not read {}", path.display()))
}

pub fn dots(pixels: &[u8], kind: DotKind) -> Result<Vec<Dot>> {
    let image = GrayImage::new(pixels, STEREO_WIDTH).context("the image has the wrong size")?;
    Ok(find_dots(image, kind))
}

/// Dots with several possible partners, in either image, are left out.
fn match_dots(left: &[Dot], right: &[Dot], rectifier: &Rectifier) -> Matches {
    let left: Vec<_> = left.iter().map(|d| rectifier.left(d.center)).collect();
    let right: Vec<_> = right.iter().map(|d| rectifier.right(d.center)).collect();
    let mut pairs = Vec::new();
    for (l, on_left) in left.iter().enumerate() {
        for (r, on_right) in right.iter().enumerate() {
            let depth = rectifier.depth(on_left.x, on_right.x);
            if (on_right.y - on_left.y).abs() <= ROW_TOLERANCE
                && depth.is_some_and(|d| BOARD_DEPTH.contains(&d))
            {
                pairs.push((l, r));
            }
        }
    }
    let is_unique =
        |&&(l, r): &&(usize, usize)| pairs.iter().filter(|p| p.0 == l || p.1 == r).count() == 1;
    let mut matches = Matches {
        points: Vec::new(),
        row_errors: Vec::new(),
    };
    for &(l, r) in pairs.iter().filter(is_unique) {
        matches
            .points
            .extend(rectifier.triangulate(left[l], right[r].x));
        matches.row_errors.push(right[r].y - left[l].y);
    }
    matches
}

fn print_spacing(label: &str, spacings: &[f64]) {
    let average = mean(spacings);
    println!(
        "{label}: {average:.4} mm (varies by {:.4}); {SPACES} spaces = {:.2} mm",
        spread(spacings),
        average * SPACES
    );
}

/// Typical distance from the average.
fn spread(values: &[f64]) -> f64 {
    let average = mean(values);
    root_mean_square(&values.iter().map(|v| v - average).collect::<Vec<_>>())
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

pub fn root_mean_square(values: &[f64]) -> f64 {
    (values.iter().map(|v| v * v).sum::<f64>() / values.len() as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use nalgebra::{Point2, Vector2};

    use super::*;

    fn dot(x: f64, y: f64) -> Dot {
        Dot {
            center: Point2::new(x, y),
            radii: [Vector2::x() * 5.0, Vector2::y() * 5.0],
        }
    }

    #[test]
    fn dots_with_several_possible_partners_are_dropped() {
        let text = include_bytes!("../../calibration/testdata/example-camparam.yaml");
        let rectifier = load_rectifier(text).unwrap();
        let count = |left: &[f64], right: &[f64]| {
            // This example's right camera sees the same dots 5 rows lower.
            let left: Vec<_> = left.iter().map(|&x| dot(x, 600.0)).collect();
            let right: Vec<_> = right.iter().map(|&x| dot(x, 605.0)).collect();
            let matches = match_dots(&left, &right, &rectifier);
            assert_eq!(matches.points.len(), matches.row_errors.len());
            matches.points.len()
        };
        assert_eq!(count(&[800.0], &[700.0]), 1);
        assert_eq!(count(&[800.0], &[700.0, 730.0]), 0);
        assert_eq!(count(&[800.0, 830.0], &[700.0]), 0);
    }
}
