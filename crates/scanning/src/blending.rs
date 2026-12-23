//! Joins points that several views see at the same place (story H-03).

use std::collections::HashMap;

use fusion::ColoredPoint;
use nalgebra::{Point3, Vector3};

/// Size of the small cubes that hold one point each, in millimetres. A little
/// more than the distance between two depth pixels.
const CUBE: f64 = 0.2;

#[derive(Default)]
struct Sum {
    position: Vector3<f64>,
    color: [u32; 3],
    to_scanner: Vector3<f32>,
    count: u32,
}

/// Averages the position and colour of all points in a cube.
#[derive(Default)]
pub(crate) struct Blender {
    cubes: HashMap<[i32; 3], Sum>,
}

impl Blender {
    pub fn add(&mut self, position: &Point3<f64>, color: [u8; 3], to_scanner: &Vector3<f32>) {
        let cube = position.coords.map(|value| (value / CUBE).floor() as i32);
        let sum = self.cubes.entry(cube.into()).or_default();
        sum.position += position.coords;
        sum.to_scanner += to_scanner;
        for (total, value) in sum.color.iter_mut().zip(color) {
            *total += u32::from(value);
        }
        sum.count += 1;
    }

    /// In a fixed order, so that the same scan always gives the same file.
    pub fn finish(self) -> Vec<ColoredPoint> {
        let mut cubes: Vec<_> = self.cubes.into_iter().collect();
        cubes.sort_unstable_by_key(|(cube, _)| *cube);
        let point = |(_, sum): ([i32; 3], Sum)| ColoredPoint {
            position: Point3::from(sum.position / f64::from(sum.count)).cast(),
            color: sum.color.map(|total| (total / sum.count) as u8),
            to_scanner: sum.to_scanner.try_normalize(1e-3).unwrap_or_default(),
        };
        cubes.into_iter().map(point).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_points_in_one_cube_and_keeps_others_apart() {
        let mut blender = Blender::default();
        blender.add(&Point3::new(5.0, 0.1, 0.1), [9, 9, 9], &Vector3::x());
        blender.add(&Point3::new(0.02, 0.1, 0.1), [100, 0, 255], &Vector3::x());
        blender.add(&Point3::new(0.06, 0.1, 0.1), [200, 0, 255], &Vector3::y());
        let points = blender.finish();
        assert_eq!(points.len(), 2);
        assert!((points[0].position.x - 0.04).abs() < 1e-6);
        assert_eq!(points[0].color, [150, 0, 255]);
        assert_eq!(points[1].color, [9, 9, 9]);
        let between = Vector3::new(1.0, 1.0, 0.0).normalize();
        assert!((points[0].to_scanner - between).norm() < 1e-6);
    }
}
