//! Fits a scan of a moved object to another one (stories A-01 to A-03).

use std::path::Path;
use std::time::Instant;

use alignment::{AlignError, Alignment, Surface};
use anyhow::{Context, Result};
use fusion::{CloudPoint, ColoredPoint, read_ply, write_colored_ply};

const FIXED_COLOR: [u8; 3] = [230, 150, 60];
const MOVED_COLOR: [u8; 3] = [70, 150, 230];

pub fn align(fixed: &Path, moved: &Path, save: Option<&Path>) -> Result<()> {
    let (fixed_points, moved_points) = (read(fixed)?, read(moved)?);
    let start = Instant::now();
    let (fixed, moved) = rayon::join(|| surface(&fixed_points), || surface(&moved_points));
    let (fixed, moved) = (fixed?, moved?);
    let prepared = start.elapsed().as_secs_f64();
    let result = alignment::align(&moved, &fixed);
    println!(
        "Prepared in {prepared:.2} s, aligned in {:.2} s",
        start.elapsed().as_secs_f64() - prepared
    );
    for place in places(&result) {
        describe(place);
    }
    if let (Some(path), Some(place)) = (save, places(&result).first()) {
        save_both(path, &fixed_points, &moved_points, place)?;
    }
    result.context("the scans were not aligned")?;
    Ok(())
}

fn read(path: &Path) -> Result<Vec<CloudPoint>> {
    let cloud = read_ply(path).with_context(|| format!("could not read {}", path.display()))?;
    Ok(cloud.points)
}

fn surface(points: &[CloudPoint]) -> Result<Surface, AlignError> {
    let points = points.iter();
    let points: Vec<_> = points
        .map(|p| (p.position.cast(), p.to_scanner.cast()))
        .collect();
    Surface::new(&points)
}

/// The places that were found, also those that were refused.
fn places(result: &Result<Alignment, AlignError>) -> &[Alignment] {
    match result {
        Ok(place) => std::slice::from_ref(place),
        Err(AlignError::TooLittleShared(place) | AlignError::CanSlide(place)) => {
            std::slice::from_ref(place)
        }
        Err(AlignError::MoreThanOnePlace(places)) => places.as_slice(),
        Err(
            AlignError::TooFewPoints
            | AlignError::UnknownDirections
            | AlignError::ClicksInLine
            | AlignError::ClicksDiffer,
        ) => &[],
    }
}

pub fn describe(place: &Alignment) {
    println!(
        "Turned by {:.2} degrees; shared surface {:.0}%, typically {:.3} mm apart; \
         held in place by {:.1}% of it",
        place.motion.rotation.angle().to_degrees(),
        place.overlap * 100.0,
        place.error,
        place.support * 100.0
    );
}

fn save_both(
    path: &Path,
    fixed: &[CloudPoint],
    moved: &[CloudPoint],
    place: &Alignment,
) -> Result<()> {
    let motion = place.motion.cast::<f32>();
    let fixed = fixed.iter().map(|p| ColoredPoint {
        position: p.position,
        color: FIXED_COLOR,
        to_scanner: p.to_scanner,
    });
    let moved = moved.iter().map(|p| ColoredPoint {
        position: motion * p.position,
        color: MOVED_COLOR,
        to_scanner: motion * p.to_scanner,
    });
    write_colored_ply(path, &fixed.chain(moved).collect::<Vec<_>>(), &[])
        .with_context(|| format!("could not write {}", path.display()))?;
    println!("Saved {}", path.display());
    Ok(())
}
