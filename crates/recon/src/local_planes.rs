//! Fits a small plane to the surface around every point of a cloud.

use std::collections::HashMap;

use nalgebra::Point3;
use rayon::prelude::*;

use crate::PlaneFit;

/// Points this close together count as one flat piece, in millimetres.
const REACH: f64 = 0.8;
/// Points with fewer others around them are strays.
const MIN_POINTS: usize = 8;

type Cube = [i32; 3];

/// The normals can point to either side. `None` for strays.
pub fn local_planes(points: &[Point3<f64>]) -> Vec<Option<PlaneFit>> {
    let mut cubes: HashMap<Cube, Vec<Point3<f64>>> = HashMap::new();
    for point in points {
        cubes.entry(cube(point)).or_default().push(*point);
    }
    let plane = |point: &Point3<f64>| {
        let near: Vec<_> = around(cube(point))
            .filter_map(|cube| cubes.get(&cube))
            .flatten()
            .filter(|other| (*other - point).norm() < REACH)
            .copied()
            .collect();
        if near.len() < MIN_POINTS {
            return None;
        }
        PlaneFit::new(&near)
    };
    points.par_iter().map(plane).collect()
}

fn cube(point: &Point3<f64>) -> Cube {
    point.coords.map(|v| (v / REACH).floor() as i32).into()
}

/// A cube and the 26 that touch it.
fn around([x, y, z]: Cube) -> impl Iterator<Item = Cube> {
    let steps = || -1..=1;
    steps()
        .flat_map(move |i| steps().flat_map(move |j| steps().map(move |k| [x + i, y + j, z + k])))
}

#[cfg(test)]
mod tests {
    use nalgebra::Vector3;

    use super::*;

    #[test]
    fn a_flat_piece_faces_one_way_and_a_stray_none() {
        // Tilted by 45 degrees around y, across cube edges and zero.
        let mut points: Vec<_> = (0..100)
            .map(|i| (f64::from(i % 10) * 0.2 - 1.0, f64::from(i / 10) * 0.2 - 1.0))
            .map(|(x, y)| Point3::new(x, y, x))
            .collect();
        points.push(Point3::new(0.0, 0.0, 9.0));
        let planes = local_planes(&points);
        let expected = Vector3::new(-1.0, 0.0, 1.0).normalize();
        for plane in &planes[..100] {
            assert!(plane.as_ref().unwrap().normal.dot(&expected).abs() > 0.999_999);
        }
        assert_eq!(planes[100], None);
    }
}
