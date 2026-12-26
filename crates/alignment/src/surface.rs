//! A scan, prepared for fitting.

use std::collections::HashSet;

use nalgebra::{Isometry3, Point3, Vector3};
use recon::local_planes;

use crate::AlignError;
use crate::nearest::Nearest;

/// Distance between the points used for fitting, in millimetres.
pub(crate) const SPACING: f64 = 0.25;
/// Fewer points are not a surface.
const MIN_POINTS: usize = 500;

/// A place on the surface and the direction outwards.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spot {
    pub position: Point3<f64>,
    pub normal: Vector3<f64>,
}

impl Spot {
    pub fn moved(&self, motion: &Isometry3<f64>) -> Self {
        Self {
            position: motion * self.position,
            normal: motion * self.normal,
        }
    }
}

/// One detail level: evenly spread spots that can be found by place.
pub(crate) struct Level {
    pub spots: Vec<Spot>,
    pub nearest: Nearest,
    /// Spots further apart than this never belong together, in millimetres.
    pub reach: f64,
}

pub struct Surface {
    pub(crate) spots: Vec<Spot>,
    /// From coarse to fine.
    pub(crate) levels: Vec<Level>,
    pub(crate) center: Point3<f64>,
    /// Typical distance from the centre, in millimetres.
    pub(crate) radius: f64,
}

impl Surface {
    /// Each point comes with its direction to the scanner. Strays are left out.
    pub fn new(points: &[(Point3<f64>, Vector3<f64>)]) -> Result<Self, AlignError> {
        if points
            .iter()
            .any(|(_, to_scanner)| to_scanner.norm() == 0.0)
        {
            return Err(AlignError::UnknownDirections);
        }
        let points = thin(points, SPACING, |(position, _)| *position);
        let positions: Vec<_> = points.iter().map(|(position, _)| *position).collect();
        let spots: Vec<_> = points
            .iter()
            .zip(local_planes(&positions))
            .filter_map(|((position, to_scanner), plane)| {
                let plane = plane?;
                let normal = plane.normal.into_inner();
                // Onto the plane, which takes away most of the noise.
                let above = (position - plane.center).dot(&normal);
                Some(Spot {
                    position: position - normal * above,
                    normal: normal * normal.dot(to_scanner).signum(),
                })
            })
            .collect();
        if spots.len() < MIN_POINTS {
            return Err(AlignError::TooFewPoints);
        }
        Ok(Self::of(spots))
    }

    /// The same surface with every spot changed, such as in a mirror.
    pub(crate) fn changed(&self, change: impl Fn(&Spot) -> Spot) -> Self {
        Self::of(self.spots.iter().map(change).collect())
    }

    fn of(spots: Vec<Spot>) -> Self {
        let count = spots.len() as f64;
        let sum: Vector3<f64> = spots.iter().map(|s| s.position.coords).sum();
        let center = Point3::from(sum / count);
        let spread = spots.iter().map(|s| (s.position - center).norm_squared());
        let radius = (spread.sum::<f64>() / count).sqrt();
        let levels = [(1.0, 3.0), (0.5, 1.0), (SPACING, 0.4)];
        let levels = levels.map(|(spacing, reach)| {
            let spots = thin(&spots, spacing, |spot| spot.position);
            Level {
                nearest: Nearest::new(&spots, reach),
                spots,
                reach,
            }
        });
        Self {
            spots,
            levels: levels.into(),
            center,
            radius,
        }
    }
}

/// Keeps one item in every cube of this size.
pub(crate) fn thin<T: Copy>(
    items: &[T],
    spacing: f64,
    position: impl Fn(&T) -> Point3<f64>,
) -> Vec<T> {
    let mut taken = HashSet::new();
    let is_new = |item: &&T| {
        let cube = position(item).coords.map(|v| (v / spacing).floor() as i32);
        taken.insert(<[i32; 3]>::from(cube))
    };
    items.iter().filter(is_new).copied().collect()
}
