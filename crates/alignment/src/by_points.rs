//! Starts from three places that the user clicked on both scans, for when the
//! shape alone is not enough (story A-08).

use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use rayon::prelude::*;

use crate::refine::Fit;
use crate::surface::Surface;
use crate::{AlignError, Alignment, check_with};

/// Clicks further apart than this, in millimetres, don't show the same place.
const MAX_CLICK_ERROR: f64 = 5.0;
/// A flatter triangle, in millimetres, would let the clicks decide the turn.
const MIN_HEIGHT: f64 = 3.0;
/// The user already chose the place, so less shared surface is no coincidence.
const MIN_OVERLAP: f64 = 0.2;
/// Clicks close together leave the turn uncertain, so turns by this angle in
/// radians are tried too.
const EXTRA_TURN: f64 = 0.1;

/// Clicks may be this far off, in millimetres, to choose between known places.
const MAX_ROUGH_ERROR: f64 = 15.0;
/// The chosen place must be this much nearer than the next one.
const CLEARLY: f64 = 0.6;

/// The same place on the moved scan and on the fixed one.
pub type Match = [Point3<f64>; 2];

/// Fits `moved` to `fixed`, near where three clicked places lie on each other.
pub fn align_by_points(
    moved: &Surface,
    fixed: &Surface,
    matches: &[Match; 3],
) -> Result<Alignment, AlignError> {
    let [on_moved, on_fixed] = [0, 1].map(|scan| matches.map(|m| m[scan]));
    if height(&on_moved).min(height(&on_fixed)) < MIN_HEIGHT {
        return Err(AlignError::ClicksInLine);
    }
    let start = frame(&on_fixed) * frame(&on_moved).inverse();
    let is_near = |motion: &Isometry3<f64>| {
        let mut errors = matches.iter().map(|[from, to]| (motion * from - to).norm());
        errors.all(|error| error < MAX_CLICK_ERROR)
    };
    if !is_near(&start) {
        return Err(AlignError::ClicksDiffer);
    }
    let center = Translation3::from(middle(&on_fixed));
    let axes = [Vector3::x(), Vector3::y(), Vector3::z()];
    let turns = axes.iter().flat_map(|a| [a * EXTRA_TURN, a * -EXTRA_TURN]);
    let turns: Vec<_> = std::iter::once(Vector3::zeros()).chain(turns).collect();
    let fits = turns.par_iter().map(|turn| {
        let turn = center * UnitQuaternion::from_scaled_axis(*turn) * center.inverse();
        Fit::new(moved, fixed, &(turn * start))
    });
    let fits: Vec<_> = fits.filter(|fit| is_near(&fit.motion)).collect();
    let best = fits
        .iter()
        .max_by(|a, b| a.overlap().total_cmp(&b.overlap()))
        .ok_or(AlignError::ClicksDiffer)?;
    check_with(best.finish(moved, fixed), MIN_OVERLAP)
}

/// The place that the clicks mean, when they are too far off to start from. `None`
/// when two places are about equally near to them.
pub fn choose_by_points(places: &[Isometry3<f64>], matches: &[Match; 3]) -> Option<usize> {
    let distance = |motion: &Isometry3<f64>| -> f64 {
        matches.iter().map(|[a, b]| (motion * a - b).norm()).sum()
    };
    let mut ranked: Vec<_> = places.iter().map(distance).enumerate().collect();
    ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (index, nearest) = *ranked.first()?;
    let is_clear = ranked
        .get(1)
        .is_none_or(|(_, next)| nearest < next * CLEARLY);
    (is_clear && nearest < 3.0 * MAX_ROUGH_ERROR).then_some(index)
}

fn middle([a, b, c]: &[Point3<f64>; 3]) -> Vector3<f64> {
    (a.coords + b.coords + c.coords) / 3.0
}

/// The smallest height of the triangle.
fn height([a, b, c]: &[Point3<f64>; 3]) -> f64 {
    let longest = (b - a).norm().max((c - b).norm()).max((a - c).norm());
    let height = (b - a).cross(&(c - a)).norm() / longest;
    // Three times the same place has no height either.
    if height.is_finite() { height } else { 0.0 }
}

/// A place and direction that belong to the triangle.
fn frame(places: &[Point3<f64>; 3]) -> Isometry3<f64> {
    let [a, b, c] = places;
    let middle = Point3::from(middle(places));
    let normal = (b - a).cross(&(c - a));
    Isometry3::face_towards(&middle, &(middle + normal), &(a - middle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::align;
    use crate::test_shapes::{Points, lump, surface, twofold, vase};

    fn away() -> Isometry3<f64> {
        Translation3::new(60.0, -20.0, 35.0)
            * UnitQuaternion::from_scaled_axis(Vector3::new(1.9, -0.8, 0.6))
    }

    fn after(points: &Points, motion: &Isometry3<f64>) -> Points {
        let points = points.iter();
        points.map(|(p, d)| (motion * p, motion * d)).collect()
    }

    /// Clicks on three places of the object, each up to 1.5 mm off.
    fn clicks(points: &Points, motion: &Isometry3<f64>) -> [Match; 3] {
        let slips = [[0.9, -0.8, 0.7], [-0.8, 0.9, 0.6], [0.6, 0.8, -0.9]];
        let places = [points.len() / 3, points.len() / 2, points.len() * 3 / 4];
        std::array::from_fn(|i| {
            let place = points[places[i] + 40 * i].0;
            [motion * place + Vector3::from(slips[i]), place]
        })
    }

    fn error(found: &Alignment, truth: &Isometry3<f64>) -> f64 {
        let corners = [Vector3::x(), Vector3::y(), Vector3::z()].map(|c| Point3::from(c * 25.0));
        let errors = corners.map(|c| (found.motion * (truth * c) - c).norm());
        errors.into_iter().fold(0.0, f64::max)
    }

    #[test]
    fn clicks_decide_between_two_places() {
        let object = twofold();
        let moved = surface(&after(&object, &away()));
        let fixed = surface(&object);
        assert!(matches!(
            align(&moved, &fixed),
            Err(AlignError::MoreThanOnePlace(_))
        ));
        let found = align_by_points(&moved, &fixed, &clicks(&object, &away())).unwrap();
        assert!(error(&found, &away()) < 0.02, "{found:?}");
    }

    #[test]
    fn rough_clicks_choose_between_known_places() {
        let half_turn = Isometry3::rotation(Vector3::z() * std::f64::consts::PI);
        let places = [half_turn, Isometry3::identity()];
        let corners = [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [-10.0, 0.0, 20.0]];
        let off = |by: f64| corners.map(|c| [c.into(), Point3::from(c) + Vector3::x() * by]);
        assert_eq!(choose_by_points(&places, &off(6.0)), Some(1));
        assert_eq!(choose_by_points(&places, &off(40.0)), None, "too far off");
        let between = corners.map(|c| [c.into(), Point3::new(0.0, 0.0, c[2])]);
        assert_eq!(
            choose_by_points(&places, &between),
            None,
            "both are as near"
        );
    }

    #[test]
    fn little_shared_surface_is_enough_with_clicks() {
        let object = lump();
        let part = |keep: &dyn Fn(f64) -> bool| -> Points {
            object.iter().filter(|(p, _)| keep(p.z)).copied().collect()
        };
        let upper = part(&|z| z > -4.0);
        let lower = part(&|z| z < 5.0);
        let moved = surface(&after(&upper, &away()));
        let fixed = surface(&lower);
        assert!(align(&moved, &fixed).is_err());
        let shared = part(&|z| (-4.0..5.0).contains(&z));
        let found = align_by_points(&moved, &fixed, &clicks(&shared, &away())).unwrap();
        assert!(error(&found, &away()) < 0.05, "{found:?}");
        assert!(found.overlap < 0.5, "{found:?}");
    }

    #[test]
    fn useless_clicks_are_refused() {
        let object = lump();
        let (moved, fixed) = (surface(&after(&object, &away())), surface(&object));
        let good = clicks(&object, &away());
        let same = [good[0]; 3];
        let result = align_by_points(&moved, &fixed, &same);
        assert_eq!(result, Err(AlignError::ClicksInLine));
        let swapped = [good[0], [good[1][0], good[2][1]], [good[2][0], good[1][1]]];
        let result = align_by_points(&moved, &fixed, &swapped);
        assert_eq!(result, Err(AlignError::ClicksDiffer));
    }

    #[test]
    fn clicks_do_not_hide_that_a_shape_can_turn() {
        let object = vase();
        let moved = surface(&after(&object, &away()));
        let result = align_by_points(&moved, &surface(&object), &clicks(&object, &away()));
        assert!(matches!(result, Err(AlignError::CanSlide(_))), "{result:?}");
    }
}
