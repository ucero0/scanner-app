//! Finds the nearest spot of the other scan.

use std::collections::HashMap;

use nalgebra::Point3;

use crate::surface::Spot;

/// Spots that face further apart than about 45 degrees never match. This keeps
/// both sides of a thin wall apart.
pub(crate) const SAME_WAY: f64 = 0.7;

type Cube = [i32; 3];

pub(crate) struct Nearest {
    cubes: HashMap<Cube, Vec<Spot>>,
    reach: f64,
}

impl Nearest {
    pub fn new(spots: &[Spot], reach: f64) -> Self {
        let mut cubes: HashMap<Cube, Vec<Spot>> = HashMap::new();
        for spot in spots {
            let cube = spot.position.coords.map(|v| (v / reach).floor() as i32);
            cubes.entry(cube.into()).or_default().push(*spot);
        }
        Self { cubes, reach }
    }

    /// The nearest spot within reach that faces the same way.
    pub fn find(&self, spot: &Spot) -> Option<&Spot> {
        let mut best = None;
        let mut limit = self.reach * self.reach;
        for cube in self.cubes_near(&spot.position) {
            for other in self.cubes.get(&cube).into_iter().flatten() {
                let distance = (other.position - spot.position).norm_squared();
                if distance < limit && other.normal.dot(&spot.normal) > SAME_WAY {
                    limit = distance;
                    best = Some(other);
                }
            }
        }
        best
    }

    fn cubes_near(&self, position: &Point3<f64>) -> impl Iterator<Item = Cube> {
        let [x, y, z] = position
            .coords
            .map(|v| (v / self.reach).floor() as i32)
            .into();
        let steps = || -1..=1;
        steps().flat_map(move |i| {
            steps().flat_map(move |j| steps().map(move |k| [x + i, y + j, z + k]))
        })
    }
}
