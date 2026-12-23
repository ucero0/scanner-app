//! Tries starting positions from all directions (story A-02). This finds every
//! place where an object fits, also those of an object that looks the same from
//! several sides.

use std::f64::consts::TAU;

use nalgebra::{Isometry3, Point3, Quaternion, Translation3, UnitQuaternion, Vector3};
use rayon::prelude::*;

use crate::nearest::SAME_WAY;
use crate::refine::{Fit, Pair, some, step};
use crate::surface::{Spot, Surface, thin};

/// Starting rotations: about 20 degrees apart.
const ROTATIONS: usize = 1_500;
/// Spots of the moved scan. More make it slower, but not more reliable.
const SPOTS: usize = 300;
const STEPS: usize = 25;
/// How many of the best places are fitted in detail.
const PLACES: usize = 12;
/// Distance between spots, as a share of the object's radius.
const SPACING: f64 = 0.12;
/// How far a spot looks for its partner at first, as a share of the radius.
const REACH: f64 = 0.8;

/// The most promising places, already fitted to about a tenth of a millimetre.
pub(crate) fn places(moved: &Surface, fixed: &Surface) -> Vec<Fit> {
    let spacing = SPACING * moved.radius;
    let spots = some(&thin(&moved.spots, spacing, |s| s.position), SPOTS);
    let field = Field::new(fixed, spacing, REACH * moved.radius);
    let mut found: Vec<_> = (0..ROTATIONS)
        .into_par_iter()
        .map(|i| {
            let start = Translation3::from(fixed.center.coords)
                * rotation(i)
                * Translation3::from(-moved.center.coords);
            slide(&spots, &field, start, moved, spacing)
        })
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut best: Vec<Isometry3<f64>> = Vec::new();
    for (motion, _) in found {
        let is_near = |other: &Isometry3<f64>| {
            let turn = motion.rotation.angle_to(&other.rotation);
            let shift = (motion * moved.center - other * moved.center).norm();
            turn * moved.radius + shift < 2.0 * spacing
        };
        if best.len() < PLACES && !best.iter().any(is_near) {
            best.push(motion);
        }
    }
    best.par_iter()
        .map(|start| Fit::new(moved, fixed, start))
        .collect()
}

/// Evenly spread rotations: a super-Fibonacci spiral (Alexa, 2022).
fn rotation(index: usize) -> UnitQuaternion<f64> {
    const PSI: f64 = 1.533_751_168_755_204_3;
    let s = index as f64 + 0.5;
    let share = s / ROTATIONS as f64;
    let (a, b) = (TAU * s / std::f64::consts::SQRT_2, TAU * s / PSI);
    let (r, q) = (share.sqrt(), (1.0 - share).sqrt());
    UnitQuaternion::new_normalize(Quaternion::new(
        q * b.cos(),
        r * a.sin(),
        r * a.cos(),
        q * b.sin(),
    ))
}

/// Slides a few spots into place. Returns the place and the share that fits.
fn slide(
    spots: &[Spot],
    field: &Field,
    mut motion: Isometry3<f64>,
    moved: &Surface,
    spacing: f64,
) -> (Isometry3<f64>, f64) {
    let pairs = |motion: &Isometry3<f64>, reach: f64| -> Vec<Pair> {
        let pair = |spot: &Spot| {
            let spot = spot.moved(motion);
            let other = field.find(&spot.position)?;
            let is_near = (other.position - spot.position).norm() < reach;
            let is_pair = is_near && other.normal.dot(&spot.normal) > SAME_WAY;
            is_pair.then(|| Pair::new(spot, other))
        };
        spots.iter().filter_map(pair).collect()
    };
    let narrow = 1.5 * spacing;
    for i in 0..STEPS {
        // Looks far at first and then closer and closer.
        let wide = REACH * moved.radius * 0.85f64.powi(i as i32);
        let pairs = pairs(&motion, wide.max(narrow));
        match step(&pairs, &(motion * moved.center), moved.radius) {
            // Fewer pairs than unknowns can throw the object anywhere.
            Some((change, size)) if pairs.len() >= 12 && size < moved.radius => {
                motion = change * motion;
            }
            _ => break,
        }
    }
    let fits = |p: &&Pair| p.distance.abs() < 0.25 * spacing;
    let count = pairs(&motion, narrow).iter().filter(fits).count();
    (motion, count as f64 / spots.len() as f64)
}

/// The nearest spot for every place in a box, looked up at once.
struct Field {
    spots: Vec<Spot>,
    nearest: Vec<u32>,
    corner: Point3<f64>,
    size: [usize; 3],
    step: f64,
}

impl Field {
    fn new(surface: &Surface, spacing: f64, margin: f64) -> Self {
        let step = 0.8 * spacing;
        let spots = thin(&surface.spots, step, |s| s.position);
        let positions = || spots.iter().map(|s| s.position.coords);
        let margin = Vector3::repeat(margin);
        let low = positions().fold(Vector3::repeat(f64::INFINITY), |a, b| a.inf(&b)) - margin;
        let high = positions().fold(Vector3::repeat(f64::NEG_INFINITY), |a, b| a.sup(&b)) + margin;
        let size: [usize; 3] = ((high - low) / step).map(|v| v.ceil() as usize + 1).into();
        let place = |i: usize| {
            let (x, y, z) = (i % size[0], i / size[0] % size[1], i / size[0] / size[1]);
            low + Vector3::new(x as f64, y as f64, z as f64) * step
        };
        let nearest = |i: usize| {
            let place = place(i);
            let distance = |s: &Spot| (s.position.coords - place).norm_squared();
            let ranked = (0u32..).zip(spots.iter().map(distance));
            ranked.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |n| n.0)
        };
        let count = size.iter().product();
        Self {
            nearest: (0..count).into_par_iter().map(nearest).collect(),
            corner: Point3::from(low),
            size,
            step,
            spots,
        }
    }

    /// `None` outside the box.
    fn find(&self, position: &Point3<f64>) -> Option<&Spot> {
        let place = (position - self.corner) / self.step;
        let [x, y, z] = place.map(|v| v.round()).into();
        let is_inside = |v: f64, size: usize| v >= 0.0 && v < size as f64;
        let [width, height, depth] = self.size;
        if !(is_inside(x, width) && is_inside(y, height) && is_inside(z, depth)) {
            return None;
        }
        let at = x as usize + width * (y as usize + height * z as usize);
        Some(&self.spots[self.nearest[at] as usize])
    }
}
