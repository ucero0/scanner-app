//! Fits scans of a moved object together by their shape (stories A-01 to A-03),
//! and finds the axes of the object itself (stories A-10 and A-13).

mod balance;
mod by_points;
mod faces;
mod nearest;
mod own_axes;
mod places;
mod refine;
mod rough;
mod surface;
mod symmetry;
#[cfg(test)]
mod test_shapes;

use nalgebra::Isometry3;
use thiserror::Error;

pub use balance::balance;
pub use by_points::{Match, align_by_points, choose_by_points};
pub use faces::{ChosenFace, FaceError, FaceOrigin, FaceSide, FoundFace, OnFaces, Zero, on_faces};
pub use own_axes::{Base, Evidence, OwnAxes, own_axes};
pub use places::{PossiblePlace, Stance, Standing, places};
pub use surface::Surface;
pub use symmetry::{HeightZero, Mirror, NotSymmetric, OnMirrors, Pose, SymmetryOrigin, on_mirrors};

use refine::Fit;

/// Less shared surface than this can be a coincidence.
const MIN_OVERLAP: f64 = 0.5;
/// How many of the best places are fitted in detail.
const PLACES: usize = 12;
/// Another place with this share of the best one's overlap could be right too.
const RIVAL_SHARE: f64 = 0.8;
/// At least this share of the surface must stand in the way of every small
/// movement. Otherwise only noise decides the place. The middle of an aluminium
/// profile, which can slide, reached 0.7% between two scans and 2.2% with itself.
const MIN_SUPPORT: f64 = 0.03;

/// How one scan fits to another.
#[derive(Debug, Clone, PartialEq)]
pub struct Alignment {
    /// Moves the points of the moved scan to the fixed one.
    pub motion: Isometry3<f64>,
    /// How much of the surface both scans share, from 0 to 1: the average for
    /// the two scans.
    pub overlap: f64,
    /// Typical distance between the shared surfaces, in millimetres.
    pub error: f64,
    /// The share of the surface that stands in the way of the easiest movement.
    pub support: f64,
}

impl Alignment {
    /// Whether the shape can't show the place, because it fits as well after a
    /// small movement.
    pub fn can_slide(&self) -> bool {
        self.support < MIN_SUPPORT
    }
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum AlignError {
    #[error("the scan has too few points on a surface")]
    TooFewPoints,
    #[error(
        "the scan doesn't say from where its points were seen; make it again from its recording"
    )]
    UnknownDirections,
    #[error("the scans share too little surface: {:.0}%", .0.overlap * 100.0)]
    TooLittleShared(Box<Alignment>),
    #[error("the object can slide or turn without changing its shape, so its place is not certain")]
    CanSlide(Box<Alignment>),
    #[error("the object fits in more than one place")]
    MoreThanOnePlace(Box<[Alignment; 2]>),
    #[error("the three points are too close to one line; choose them further apart")]
    ClicksInLine,
    #[error("the points don't show the same three places on both scans; choose them again")]
    ClicksDiffer,
}

/// Finds the place of `moved` on `fixed`, from any starting position.
pub fn align(moved: &Surface, fixed: &Surface) -> Result<Alignment, AlignError> {
    let mut fits: Vec<Fit> = Vec::new();
    for fit in rough::places(moved, fixed, PLACES) {
        if !fits.iter().any(|known| known.is_same_place(&fit, moved)) {
            fits.push(fit);
        }
    }
    fits.sort_by(|a, b| b.overlap().total_cmp(&a.overlap()));
    let best = fits.first().ok_or(AlignError::TooFewPoints)?;
    let result = check(best.finish(moved, fixed))?;
    match fits.get(1) {
        Some(rival) if rival.overlap() > RIVAL_SHARE * best.overlap() => {
            Err(AlignError::MoreThanOnePlace(Box::new([
                result,
                rival.finish(moved, fixed),
            ])))
        }
        _ => Ok(result),
    }
}

/// Fits `moved` exactly, when `start` is right within about 3 mm.
pub fn refine(
    moved: &Surface,
    fixed: &Surface,
    start: &Isometry3<f64>,
) -> Result<Alignment, AlignError> {
    check(Fit::new(moved, fixed, start).finish(moved, fixed))
}

/// How well `moved` fits after this movement, without moving it any further.
pub fn measure(moved: &Surface, fixed: &Surface, motion: &Isometry3<f64>) -> Alignment {
    refine::measure(moved, fixed, *motion)
}

/// How far the shape would move `moved` away from this movement, across the
/// surface and in millimetres. A tenth of the surface moves further. Movements along the surface don't count, because
/// on a shape that can slide only noise decides them.
pub fn drift(moved: &Surface, fixed: &Surface, motion: &Isometry3<f64>) -> f64 {
    let fitted = Fit::new(moved, fixed, motion).finish(moved, fixed).motion;
    let across = moved.spots.iter().map(|spot| {
        let (from, to) = (spot.moved(motion), spot.moved(&fitted));
        (to.position - from.position).dot(&from.normal).abs()
    });
    let mut across: Vec<_> = across.collect();
    across.sort_by(f64::total_cmp);
    across[across.len() * 9 / 10]
}

fn check(alignment: Alignment) -> Result<Alignment, AlignError> {
    check_with(alignment, MIN_OVERLAP)
}

fn check_with(alignment: Alignment, min_overlap: f64) -> Result<Alignment, AlignError> {
    if alignment.overlap < min_overlap {
        Err(AlignError::TooLittleShared(Box::new(alignment)))
    } else if alignment.can_slide() {
        Err(AlignError::CanSlide(Box::new(alignment)))
    } else {
        Ok(alignment)
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::{Point3, Translation3, UnitQuaternion, Vector3};

    use super::*;
    use crate::test_shapes::{Points, lump, surface, twofold, vase};

    fn moved(points: &Points, motion: &Isometry3<f64>) -> Points {
        points
            .iter()
            .map(|(p, d)| (motion * p, motion * d))
            .collect()
    }

    fn motion(turn: Vector3<f64>, shift: Vector3<f64>) -> Isometry3<f64> {
        Translation3::from(shift) * UnitQuaternion::from_scaled_axis(turn)
    }

    /// The largest error anywhere on an object of 25 mm radius.
    fn error(found: &Isometry3<f64>, truth: &Isometry3<f64>) -> f64 {
        let corners = [Vector3::x(), Vector3::y(), Vector3::z()];
        let corners = corners.iter().flat_map(|c| [25.0 * c, -25.0 * c]);
        let errors = corners.map(|c| (found * Point3::from(c) - truth * Point3::from(c)).norm());
        errors.fold(0.0, f64::max)
    }

    /// Other points of the same object: every second one.
    fn halves(points: &Points) -> [Points; 2] {
        [0, 1].map(|first| points.iter().skip(first).step_by(2).copied().collect())
    }

    #[test]
    fn a_nearby_scan_fits_exactly() {
        let [one, two] = halves(&lump());
        let away = motion(
            Vector3::new(0.03, -0.02, 0.04),
            Vector3::new(0.8, -0.6, 0.9),
        );
        let found = refine(
            &surface(&moved(&one, &away)),
            &surface(&two),
            &Isometry3::identity(),
        );
        let found = found.unwrap();
        assert!(error(&found.motion, &away.inverse()) < 0.02, "{found:?}");
        assert!(found.overlap > 0.95 && found.error < 0.03, "{found:?}");
    }

    #[test]
    fn a_scan_is_found_from_any_side_even_with_a_part_missing() {
        let [one, two] = halves(&lump());
        // One scan lacks its bottom and the other one a side.
        let one: Points = one.into_iter().filter(|(p, _)| p.z > -14.0).collect();
        let fixed: Points = two.into_iter().filter(|(p, _)| p.x < 12.0).collect();
        let fixed = surface(&fixed);
        for i in 0..12 {
            let i = f64::from(i);
            let axis = Vector3::new((i * 1.3).sin(), (i * 2.1).cos(), (i * 0.7).sin());
            let away = motion(
                axis.normalize() * (0.3 + 0.25 * i),
                Vector3::new(100.0 - i, 5.0 * i, -40.0),
            );
            let found = align(&surface(&moved(&one, &away)), &fixed).unwrap();
            assert!(
                error(&found.motion, &away.inverse()) < 0.02,
                "{i}: {found:?}"
            );
        }
    }

    #[test]
    fn only_a_movement_that_changes_the_surface_is_drift() {
        let turn = motion(Vector3::z() * 0.05, Vector3::zeros());
        let shift = motion(Vector3::zeros(), Vector3::x() * 0.4);
        let drift_of = |points: &Points, by: &Isometry3<f64>| {
            let [one, two] = halves(points);
            drift(&surface(&one), &surface(&two), by)
        };
        assert!(drift_of(&lump(), &Isometry3::identity()) < 0.02);
        assert!(drift_of(&lump(), &turn) > 0.2);
        // Turning a vase around its axis changes nothing, but shifting it does.
        assert!(drift_of(&vase(), &turn) < 0.05);
        assert!(drift_of(&vase(), &shift) > 0.2);
    }

    #[test]
    fn a_shape_that_can_turn_is_refused() {
        let [one, two] = halves(&vase());
        let found = align(&surface(&one), &surface(&two));
        assert!(matches!(found, Err(AlignError::CanSlide(_))), "{found:?}");
    }

    #[test]
    fn a_shape_that_fits_twice_is_refused() {
        let [one, two] = halves(&twofold());
        let found = align(&surface(&one), &surface(&two));
        assert!(
            matches!(found, Err(AlignError::MoreThanOnePlace(..))),
            "{found:?}"
        );
    }

    #[test]
    fn different_objects_are_refused() {
        let found = align(&surface(&lump()), &surface(&twofold()));
        assert!(
            matches!(found, Err(AlignError::TooLittleShared(_))),
            "{found:?}"
        );
    }

    #[test]
    fn scans_without_directions_or_surface_are_refused() {
        let mut points = lump();
        assert_eq!(
            Surface::new(&points[..100]).err(),
            Some(AlignError::TooFewPoints)
        );
        points[5].1 = Vector3::zeros();
        assert_eq!(
            Surface::new(&points).err(),
            Some(AlignError::UnknownDirections)
        );
    }
}
