//! Adjusts many scans at the same time, so that small errors don't add up from
//! one to the next (story A-06).

use nalgebra::{DMatrix, DVector, Isometry3, Point3, SymmetricEigen, Vector3, Vector6};
use rayon::prelude::*;

use crate::MIN_SUPPORT;
use crate::refine::{MAX_STEPS, RESISTS, SAMPLES, STILL, movement, pairs, some, weights};
use crate::surface::Surface;

/// Fewer spots than this for a pair of scans would let noise decide.
const MIN_SAMPLES: usize = 2_000;

/// Moves all surfaces except the first, until every one fits to all others that
/// share surface with it. `motions` must be right within about 0.3 mm.
///
/// `None` when some of them can slide along the others, like the two halves of a
/// profile. Then only noise would decide how far.
pub fn balance(surfaces: &[Surface], motions: &[Isometry3<f64>]) -> Option<Vec<Isometry3<f64>>> {
    assert_eq!(surfaces.len(), motions.len(), "one motion for each surface");
    let mut motions = motions.to_vec();
    let Some(first) = surfaces.first() else {
        return Some(motions);
    };
    let finest = SAMPLES.len() - 1;
    let center = motions[0] * first.center;
    // Shared among the others, so that many scans don't take much longer.
    let partners = surfaces.len().saturating_sub(1).max(1);
    let samples = (SAMPLES[finest] / partners).max(MIN_SAMPLES);
    let spots: Vec<_> = surfaces
        .iter()
        .map(|s| some(&s.levels[finest].spots, samples))
        .collect();
    let all = 0..surfaces.len();
    let couples: Vec<_> = all
        .clone()
        .flat_map(|moved| all.clone().map(move |fixed| (moved, fixed)))
        .filter(|(moved, fixed)| moved != fixed)
        .collect();
    for round in 0..MAX_STEPS {
        let pulls = couples.par_iter().map(|&(moved, fixed)| {
            let to_fixed = motions[fixed].inverse() * motions[moved];
            let pairs = pairs(&spots[moved], &surfaces[fixed], &to_fixed, finest);
            Pull::new(&pairs, moved, fixed, &motions[fixed], &center, first.radius)
        });
        let pulls: Vec<_> = pulls.collect();
        if round == 0 && can_slide(&pulls, surfaces.len()) {
            return None;
        }
        let Some(changes) = solve(&pulls, surfaces.len()) else {
            break;
        };
        for (motion, change) in motions.iter_mut().skip(1).zip(&changes) {
            *motion = movement(change, &center, first.radius) * *motion;
        }
        if changes.iter().all(|c| c.norm() < STILL[finest]) {
            break;
        }
    }
    Some(motions)
}

/// What the pairs between two surfaces ask for.
struct Pull {
    moved: usize,
    fixed: usize,
    matrix: nalgebra::Matrix6<f64>,
    side: Vector6<f64>,
    /// The places of the pairs from the centre, as shares of the radius, and the
    /// directions of the surface there.
    spots: Vec<(Vector3<f64>, Vector3<f64>)>,
}

impl Pull {
    fn new(
        pairs: &[crate::refine::Pair],
        moved: usize,
        fixed: usize,
        fixed_at: &Isometry3<f64>,
        center: &Point3<f64>,
        radius: f64,
    ) -> Self {
        let mut pull = Self {
            moved,
            fixed,
            matrix: nalgebra::Matrix6::zeros(),
            side: Vector6::zeros(),
            spots: Vec::with_capacity(pairs.len()),
        };
        for (pair, weight) in pairs.iter().zip(weights(pairs)) {
            let pair = pair.moved(fixed_at);
            let slope = pair.slope(center, radius);
            pull.matrix += slope * slope.transpose() * weight;
            pull.side += slope * (pair.distance * weight);
            let place = (pair.spot.position - center) / radius;
            pull.spots.push((place, pair.normal));
        }
        pull
    }
}

/// Whether hardly anything stands in the way of the easiest movement of one or more
/// surfaces against the others. The same test as for a single scan.
fn can_slide(pulls: &[Pull], count: usize) -> bool {
    let Some((matrix, _)) = equations(pulls, count) else {
        return false;
    };
    let eigen = SymmetricEigen::new(matrix);
    let easiest = eigen.eigenvectors.column(eigen.eigenvalues.imin());
    let change = |surface: usize| -> Vector6<f64> {
        let place = surface.checked_sub(1).map(|other| 6 * other);
        place.map_or_else(Vector6::zeros, |i| easiest.fixed_rows::<6>(i).into_owned())
    };
    // How each spot moves against the other surface, and how much of that goes into
    // it. Measured at the spots, because a surface can turn far from the centre.
    let slides = pulls.iter().filter(|pull| !pull.spots.is_empty());
    let slides = slides.map(|pull| {
        let change = change(pull.moved) - change(pull.fixed);
        let (turn, shift) = (change.fixed_rows::<3>(0), change.fixed_rows::<3>(3));
        let steps = pull.spots.iter().map(|(place, normal)| {
            let step = turn.cross(place) + shift;
            (step.norm_squared(), step.dot(normal).abs())
        });
        let steps: Vec<_> = steps.collect();
        let sum: f64 = steps.iter().map(|(length, _)| length).sum();
        let typical = (sum / steps.len() as f64).sqrt();
        let resists = steps.iter().filter(|(_, into)| *into > RESISTS * typical);
        (typical, resists.count(), steps.len())
    });
    let slides: Vec<_> = slides.collect();
    let largest = slides.iter().map(|slide| slide.0).fold(0.0, f64::max);
    // The others hardly move against each other.
    let moving = slides.iter().filter(|slide| slide.0 > 0.5 * largest);
    let (resisting, all) = moving.fold((0, 0), |sum, s| (sum.0 + s.1, sum.1 + s.2));
    // Surfaces that share nothing stay where they are.
    all > 0 && (resisting as f64) < MIN_SUPPORT * all as f64
}

/// The movement of every surface but the first.
fn solve(pulls: &[Pull], count: usize) -> Option<Vec<Vector6<f64>>> {
    let (matrix, side) = equations(pulls, count)?;
    let changes = matrix.cholesky()?.solve(&side);
    let changes = (0..count - 1).map(|i| changes.fixed_rows::<6>(6 * i).into_owned());
    Some(changes.collect())
}

/// `None` when there is nothing to move.
fn equations(pulls: &[Pull], count: usize) -> Option<(DMatrix<f64>, DVector<f64>)> {
    let size = 6 * count.checked_sub(1).filter(|others| *others > 0)?;
    let mut matrix = DMatrix::<f64>::zeros(size, size);
    let mut side = DVector::<f64>::zeros(size);
    let place = |surface: usize| surface.checked_sub(1).map(|other| 6 * other);
    for pull in pulls {
        // Moving the fixed one away does the same as moving the other closer.
        let ends = [(pull.moved, 1.0), (pull.fixed, -1.0)];
        for (one, sign) in ends {
            let Some(row) = place(one) else { continue };
            let mut part = side.fixed_rows_mut::<6>(row);
            part += pull.side * sign;
            // Keeps still what the shapes do not decide.
            for i in 0..6 {
                matrix[(row + i, row + i)] += 1e-6 * pull.spots.len() as f64 + f64::MIN_POSITIVE;
            }
            for (other, other_sign) in ends {
                let Some(column) = place(other) else { continue };
                let mut part = matrix.fixed_view_mut::<6, 6>(row, column);
                part += pull.matrix * (sign * other_sign);
            }
        }
    }
    Some((matrix, side))
}

#[cfg(test)]
mod tests {
    use nalgebra::{Translation3, UnitQuaternion};

    use super::*;
    use crate::test_shapes::{Points, lump, surface};

    /// Five views around the lump. Each shares surface only with its neighbours.
    fn views() -> Vec<Surface> {
        let view = |i: usize| {
            let middle = std::f64::consts::TAU * i as f64 / 5.0;
            let toward = Vector3::new(middle.cos(), middle.sin(), 0.0);
            let points = lump().into_iter().skip(i % 2).step_by(2);
            let seen = points.filter(|(_, d)| d.dot(&toward) > 0.45);
            surface(&seen.collect::<Points>())
        };
        (0..5).map(view).collect()
    }

    fn error(motion: &Isometry3<f64>) -> f64 {
        let corners = [Vector3::x(), Vector3::y(), Vector3::z()].map(|c| Point3::from(c * 25.0));
        let errors = corners.map(|c| (motion * c - c).norm());
        errors.into_iter().fold(0.0, f64::max)
    }

    #[test]
    fn errors_that_added_up_around_the_object_go_away() {
        // Each view is a little further off than the one before.
        let start = |i: usize| {
            let i = i as f64;
            Translation3::new(0.03 * i, -0.02 * i, 0.03 * i)
                * UnitQuaternion::from_scaled_axis(Vector3::new(0.0, 0.001 * i, 0.002 * i))
        };
        let starts: Vec<_> = (0..5).map(start).collect();
        assert!(error(&starts[4]) > 0.2);
        let balanced = balance(&views(), &starts).unwrap();
        assert_eq!(balanced[0], starts[0], "the first stays");
        for (i, motion) in balanced.iter().enumerate() {
            assert!(error(motion) < 0.03, "{i}: {}", error(motion));
        }
    }

    #[test]
    fn a_single_or_a_separate_scan_stays_where_it_is() {
        assert!(balance(&[], &[]).unwrap().is_empty());
        let away = Isometry3::translation(500.0, 0.0, 0.0);
        let [one, two] = [surface(&lump()), surface(&lump())];
        let places = [Isometry3::identity(), away];
        assert_eq!(balance(&[one], &places[..1]).unwrap(), places[..1]);
        assert_eq!(balance(&[surface(&lump()), two], &places).unwrap(), places);
    }

    /// Side walls hold two scans together but not in height, also when each of
    /// them has a partner that it can't slide against.
    #[test]
    fn halves_that_can_slide_are_not_balanced() {
        let steps = |length: i32| (0..=length).map(|i| f64::from(i) * 0.4 - 10.0);
        let bar = |end: f64| {
            let mut points = Points::new();
            for (x, y) in steps(50).flat_map(|x| steps(50).map(move |y| (x, y))) {
                points.push((Point3::new(x, y, end * 20.0), Vector3::z() * end));
            }
            for (x, z) in steps(50).flat_map(|x| steps(90).map(move |z| (x, z - 8.0))) {
                for side in [-1.0, 1.0] {
                    points.push((Point3::new(x, side * 10.0, z), Vector3::y() * side));
                    points.push((Point3::new(side * 10.0, x, z), Vector3::x() * side));
                }
            }
            surface(&points)
        };
        let rest = [Isometry3::identity(); 4];
        assert!(balance(&[bar(1.0), bar(1.0), bar(1.0)], &rest[..3]).is_some());
        let halves = [bar(1.0), bar(1.0), bar(-1.0), bar(-1.0)];
        assert_eq!(balance(&halves, &rest), None);
    }
}
