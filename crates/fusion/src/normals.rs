//! Which way the surface faces at each point, to draw it with light and shade.

use nalgebra::Vector3;
use rayon::prelude::*;

use crate::grid::Grid;
use crate::merge::{Spot, average, plane};
use crate::{Cloud, CloudPoint};

/// Points are averaged in cubes of this size, in millimetres.
const CUBE: f32 = 0.25;
/// Neighbours up to this many cubes away count.
const REACH: f32 = 2.5;

/// One direction for each point, of length one. `spacing` is the distance between
/// the points if it is known to be large. Strays get the direction to the scanner,
/// which is zero when unknown.
pub fn normals(cloud: &Cloud, spacing: f32) -> Vec<Vector3<f32>> {
    let size = CUBE.max(spacing);
    let mut points: Vec<(u32, CloudPoint)> = (0..).zip(cloud.points.iter().copied()).collect();
    let grid = Grid::sort(&mut points, size, |(_, p)| p.position.coords);
    let cubes = grid.cubes();
    let mut spots: Vec<_> = cubes
        .par_iter()
        .enumerate()
        .map(|(cube, range)| {
            let inside: Vec<_> = points[range.clone()].iter().map(|(_, p)| spot(p)).collect();
            (cube, average(&inside))
        })
        .collect();
    let reach = REACH * size;
    let grid = Grid::sort(&mut spots, reach, |(_, s)| s.position);
    let found = grid.map(
        &spots,
        |(_, s)| s.position,
        |(cube, spot), near| {
            let near = near.iter().copied().flatten().map(|(_, s)| s);
            (*cube, plane(spot, near, reach).map(|(normal, _)| normal))
        },
    );
    let mut normals = vec![Vector3::zeros(); points.len()];
    for (cube, normal) in found {
        for (index, point) in &points[cubes[cube].clone()] {
            normals[*index as usize] = normal.unwrap_or(point.to_scanner);
        }
    }
    normals
}

fn spot(point: &CloudPoint) -> Spot {
    Spot {
        position: point.position.coords,
        normal: Vector3::zeros(),
        to_scanner: point.to_scanner,
        color: None,
        weight: 1.0,
        trust: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::Point3;

    use super::*;

    #[test]
    fn a_ball_faces_outwards_and_a_stray_faces_the_scanner() {
        let mut points = Vec::new();
        for i in 0..40_000 {
            // Evenly spread over the ball, in a spiral.
            let z = 1.0 - (i as f32 + 0.5) / 20_000.0;
            let around = i as f32 * 2.399_963;
            let level = (1.0 - z * z).sqrt();
            let d = Vector3::new(level * around.cos(), level * around.sin(), z);
            points.push((Point3::from(d * 10.0), d));
        }
        points.push((Point3::new(50.0, 0.0, 0.0), Vector3::y()));
        let points = points.iter().map(|(position, to_scanner)| CloudPoint {
            position: *position,
            frame: 0,
            distance: 0.0,
            to_scanner: *to_scanner,
        });
        let cloud = Cloud {
            points: points.collect(),
            colors: None,
            markers: Vec::new(),
        };
        let normals = normals(&cloud, 0.0);
        assert_eq!(normals.len(), cloud.points.len());
        for (normal, point) in normals.iter().zip(&cloud.points) {
            assert!(normal.dot(&point.to_scanner) > 0.99, "{normal}");
        }
    }
}
