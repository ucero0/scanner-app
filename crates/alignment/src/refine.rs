//! Slides two surfaces together until they fit: iterative closest points, with
//! the distance to the tangent plane (story A-01).

use nalgebra::{
    Isometry3, Matrix6, SymmetricEigen, Translation3, UnitQuaternion, Vector3, Vector6,
};
use rayon::prelude::*;

use crate::Alignment;
use crate::surface::{Spot, Surface};

/// How many spots each detail level uses.
pub(crate) const SAMPLES: [usize; 3] = [2_000, 6_000, 20_000];
pub(crate) const MAX_STEPS: usize = 40;
/// Each detail level is finished when a step moves the surface less than this,
/// in millimetres.
pub(crate) const STILL: [f64; 3] = [0.03, 0.005, 1e-4];
/// Pairs further apart than this many typical distances count less and less,
/// up to not at all.
const TOLERANCE: f64 = 5.0;
/// Smallest typical distance, so that perfect data does not divide by zero.
const MIN_TYPICAL: f64 = 1e-3;
/// Surfaces closer than this are shared, in millimetres.
const SHARED: f64 = 0.3;
/// A spot resists a movement when this share of it goes into the surface. Less
/// can come from noise in the directions.
pub(crate) const RESISTS: f64 = 0.15;

/// A spot moved to the other scan, and the direction to its partner's surface.
#[derive(Clone, Copy)]
pub(crate) struct Pair {
    pub spot: Spot,
    pub normal: Vector3<f64>,
    /// How far the spot must go along the normal, in millimetres.
    pub distance: f64,
}

impl Pair {
    pub fn new(spot: Spot, other: &Spot) -> Self {
        // Between both directions. On a round surface, each tangent plane alone
        // lies outside the surface and would push the scans apart.
        let normal = (spot.normal + other.normal).normalize();
        Self {
            distance: (other.position - spot.position).dot(&normal),
            normal,
            spot,
        }
    }

    pub fn moved(&self, motion: &Isometry3<f64>) -> Self {
        Self {
            spot: self.spot.moved(motion),
            normal: motion * self.normal,
            distance: self.distance,
        }
    }

    /// How the distance changes with a turn around `center`, scaled so that 1
    /// moves the surface by about 1 mm, and with a shift.
    pub fn slope(&self, center: &nalgebra::Point3<f64>, radius: f64) -> Vector6<f64> {
        let turn = (self.spot.position - center).cross(&self.normal) / radius;
        Vector6::new(
            turn.x,
            turn.y,
            turn.z,
            self.normal.x,
            self.normal.y,
            self.normal.z,
        )
    }
}

/// The small movement that brings the pairs closest together, and its size in
/// millimetres.
pub(crate) fn step(
    pairs: &[Pair],
    center: &nalgebra::Point3<f64>,
    radius: f64,
) -> Option<(Isometry3<f64>, f64)> {
    let mut matrix = Matrix6::zeros();
    let mut side = Vector6::zeros();
    for (pair, weight) in pairs.iter().zip(weights(pairs)) {
        let slope = pair.slope(center, radius);
        matrix += slope * slope.transpose() * weight;
        side += slope * (pair.distance * weight);
    }
    // Keeps still what the shape does not decide.
    matrix += Matrix6::identity() * (1e-6 * pairs.len() as f64);
    let change = matrix.cholesky()?.solve(&side);
    Some((movement(&change, center, radius), change.norm()))
}

/// The movement that belongs to a solution for [`Pair::slope`].
pub(crate) fn movement(
    change: &Vector6<f64>,
    center: &nalgebra::Point3<f64>,
    radius: f64,
) -> Isometry3<f64> {
    let turn = Vector3::new(change[0], change[1], change[2]) / radius;
    let shift = Vector3::new(change[3], change[4], change[5]);
    Translation3::from(center.coords + shift)
        * UnitQuaternion::from_scaled_axis(turn)
        * Translation3::from(-center.coords)
}

/// How much each pair counts, from 0 to 1.
pub(crate) fn weights(pairs: &[Pair]) -> impl Iterator<Item = f64> {
    let limit = TOLERANCE * typical(pairs).unwrap_or(MIN_TYPICAL);
    pairs.iter().map(move |pair| {
        let share = (pair.distance / limit).abs().min(1.0);
        (1.0 - share * share).powi(2)
    })
}

/// The middle distance of all pairs. `None` without pairs.
fn typical(pairs: &[Pair]) -> Option<f64> {
    let mut distances: Vec<_> = pairs.iter().map(|p| p.distance.abs()).collect();
    let middle = distances.len() / 2;
    (!distances.is_empty()).then(|| {
        let (_, value, _) = distances.select_nth_unstable_by(middle, f64::total_cmp);
        value.max(MIN_TYPICAL)
    })
}

/// A place where the scans may fit.
#[derive(Debug, Clone)]
pub(crate) struct Fit {
    pub motion: Isometry3<f64>,
    /// Share of the moved and of the fixed scan that the other one has too.
    shared: [f64; 2],
}

impl Fit {
    /// Slides `moved` from `start` to the nearest good place, up to the middle
    /// detail level.
    pub fn new(moved: &Surface, fixed: &Surface, start: &Isometry3<f64>) -> Self {
        let mut motion = *start;
        for (level, samples) in SAMPLES.iter().enumerate().take(2) {
            motion = slide(moved, fixed, motion, level, *samples);
        }
        let back = motion.inverse();
        Self {
            shared: [shared(moved, fixed, &motion), shared(fixed, moved, &back)],
            motion,
        }
    }

    pub fn overlap(&self) -> f64 {
        f64::midpoint(self.shared[0], self.shared[1])
    }

    pub fn is_same_place(&self, other: &Self, moved: &Surface) -> bool {
        let turn = self.motion.rotation.angle_to(&other.motion.rotation);
        let shift = (self.motion * moved.center - other.motion * moved.center).norm();
        turn * moved.radius + shift < moved.levels[0].reach
    }

    /// Fits all details and measures the result.
    pub fn finish(&self, moved: &Surface, fixed: &Surface) -> Alignment {
        let finest = SAMPLES.len() - 1;
        let motion = slide(moved, fixed, self.motion, finest, SAMPLES[finest]);
        measure(moved, fixed, motion)
    }
}

pub(crate) fn measure(moved: &Surface, fixed: &Surface, motion: Isometry3<f64>) -> Alignment {
    let finest = SAMPLES.len() - 1;
    let pairs = pairs(&some(&moved.spots, SAMPLES[finest]), fixed, &motion, finest);
    let pairs: Vec<_> = pairs
        .into_iter()
        .filter(|p| p.distance.abs() < SHARED)
        .collect();
    let back = motion.inverse();
    let shares = [shared(moved, fixed, &motion), shared(fixed, moved, &back)];
    Alignment {
        motion,
        overlap: f64::midpoint(shares[0], shares[1]),
        error: typical(&pairs).unwrap_or(f64::INFINITY),
        support: support(&pairs, &(motion * moved.center), moved.radius),
    }
}

fn slide(
    moved: &Surface,
    fixed: &Surface,
    mut motion: Isometry3<f64>,
    level: usize,
    samples: usize,
) -> Isometry3<f64> {
    let spots = some(&moved.levels[level].spots, samples);
    for _ in 0..MAX_STEPS {
        let pairs = pairs(&spots, fixed, &motion, level);
        let center = motion * moved.center;
        let Some((change, size)) = step(&pairs, &center, moved.radius) else {
            break;
        };
        motion = change * motion;
        if size < STILL[level] {
            break;
        }
    }
    motion
}

pub(crate) fn pairs(
    spots: &[Spot],
    fixed: &Surface,
    motion: &Isometry3<f64>,
    level: usize,
) -> Vec<Pair> {
    let pair = |spot: &Spot| {
        let spot = spot.moved(motion);
        let other = fixed.levels[level].nearest.find(&spot)?;
        Some(Pair::new(spot, other))
    };
    spots
        .par_iter()
        .with_min_len(256)
        .filter_map(pair)
        .collect()
}

/// About this many, spread evenly over the list.
pub(crate) fn some<T: Copy>(items: &[T], count: usize) -> Vec<T> {
    let step = items.len().div_ceil(count).max(1);
    items.iter().step_by(step).copied().collect()
}

/// The share of `one` that `other` has at the same place.
fn shared(one: &Surface, other: &Surface, motion: &Isometry3<f64>) -> f64 {
    let level = 1;
    let spots = some(&one.levels[level].spots, SAMPLES[level]);
    let pairs = pairs(&spots, other, motion, level);
    let is_shared = |p: &&Pair| p.distance.abs() < SHARED;
    pairs.iter().filter(is_shared).count() as f64 / spots.len() as f64
}

/// The share of the pairs that resists the movement which meets the least
/// resistance.
fn support(pairs: &[Pair], center: &nalgebra::Point3<f64>, radius: f64) -> f64 {
    let slopes: Vec<_> = pairs.iter().map(|p| p.slope(center, radius)).collect();
    let matrix: Matrix6<f64> = slopes.iter().map(|s| s * s.transpose()).sum();
    let eigen = SymmetricEigen::new(matrix);
    let easiest = eigen.eigenvectors.column(eigen.eigenvalues.imin());
    let resists = |s: &&Vector6<f64>| s.dot(&easiest).abs() > RESISTS;
    slopes.iter().filter(resists).count() as f64 / slopes.len().max(1) as f64
}
