//! Best-fitting lines and planes, to measure how accurate points are.

use nalgebra::{Matrix3, Point3, SymmetricEigen, Unit, Vector3};

#[derive(Debug, Clone, PartialEq)]
pub struct PlaneFit {
    pub center: Point3<f64>,
    pub normal: Unit<Vector3<f64>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineFit {
    pub center: Point3<f64>,
    pub direction: Unit<Vector3<f64>>,
}

impl PlaneFit {
    /// `None` with fewer than three points.
    pub fn new(points: &[Point3<f64>]) -> Option<Self> {
        let (center, axes) = principal_axes(points, 3)?;
        Some(Self {
            center,
            normal: axes[0],
        })
    }

    pub fn distance(&self, point: &Point3<f64>) -> f64 {
        (point - self.center).dot(&self.normal).abs()
    }
}

impl LineFit {
    /// `None` with fewer than two points.
    pub fn new(points: &[Point3<f64>]) -> Option<Self> {
        let (center, axes) = principal_axes(points, 2)?;
        Some(Self {
            center,
            direction: axes[2],
        })
    }

    pub fn distance(&self, point: &Point3<f64>) -> f64 {
        (point - self.center).cross(&self.direction).norm()
    }
}

type Axes = [Unit<Vector3<f64>>; 3];

/// Centre and directions, from the least to the most spread out.
fn principal_axes(points: &[Point3<f64>], minimum: usize) -> Option<(Point3<f64>, Axes)> {
    if points.len() < minimum {
        return None;
    }
    let sum: Vector3<f64> = points.iter().map(|p| p.coords).sum();
    let center = Point3::from(sum / points.len() as f64);
    let spread: Matrix3<f64> = points
        .iter()
        .map(|p| (p - center) * (p - center).transpose())
        .sum();
    let eigen = SymmetricEigen::new(spread);
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| eigen.eigenvalues[a].total_cmp(&eigen.eigenvalues[b]));
    let axes = order.map(|i| Unit::new_normalize(eigen.eigenvectors.column(i).into_owned()));
    Some((center, axes))
}

#[cfg(test)]
mod tests {
    use approx::assert_relative_eq;

    use super::*;

    #[test]
    fn measures_distance_from_a_tilted_plane() {
        let grid = (0..100).map(|i| (f64::from(i % 10), f64::from(i / 10)));
        let points: Vec<_> = grid
            .map(|(x, y)| Point3::new(x, y, 300.0 + 0.5 * x - 0.2 * y))
            .collect();
        let plane = PlaneFit::new(&points).unwrap();
        let farthest = points.iter().map(|p| plane.distance(p)).fold(0.0, f64::max);
        assert!(farthest < 1e-9);
        let off = points[0] + plane.normal.into_inner() * 2.0;
        assert_relative_eq!(plane.distance(&off), 2.0, epsilon = 1e-9);
        assert_eq!(PlaneFit::new(&points[..2]), None);
    }

    #[test]
    fn measures_distance_from_a_line() {
        let points: Vec<_> = (0..20)
            .map(|i| Point3::new(1.0, f64::from(i), 300.0))
            .collect();
        let line = LineFit::new(&points).unwrap();
        assert_relative_eq!(
            line.distance(&Point3::new(4.0, 7.0, 304.0)),
            5.0,
            epsilon = 1e-9
        );
        assert_eq!(LineFit::new(&points[..1]), None);
    }
}
