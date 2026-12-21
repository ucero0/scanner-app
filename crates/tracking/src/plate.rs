//! The turntable plate, found from the markers on it (story T-07).

use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use recon::PlaneFit;

/// How far the plate reaches past its outermost marker, in millimetres.
const RIM: f64 = 10.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    /// Moves points from the map to the plate: z up, zero on its surface.
    pub from_map: Isometry3<f64>,
    /// Millimetres from the centre of the markers.
    pub radius: f64,
}

impl Plate {
    /// The markers must lie on the plate. `scanner` is any place above it.
    pub fn new(markers: &[Point3<f64>], scanner: &Point3<f64>) -> Option<Self> {
        let plane = PlaneFit::new(markers)?;
        let is_up = (scanner - plane.center).dot(&plane.normal) > 0.0;
        let up = if is_up { *plane.normal } else { -*plane.normal };
        let turn = UnitQuaternion::rotation_between(&up, &Vector3::z())
            // Exactly upside down: any half turn on its side will do.
            .unwrap_or_else(|| UnitQuaternion::new(Vector3::x() * std::f64::consts::PI));
        let from_map = turn * Translation3::from(-plane.center.coords);
        let reach = markers.iter().map(|m| (m - plane.center).norm());
        Some(Self {
            from_map,
            radius: reach.fold(0.0, f64::max) + RIM,
        })
    }

    /// Whether a point, already moved to the plate, is over or under it.
    pub fn covers(&self, point: &Point3<f64>) -> bool {
        point.x.hypot(point.y) <= self.radius
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_is_measured_towards_the_scanner() {
        for axis in [Vector3::x(), Vector3::y(), Vector3::new(1.0, 2.0, 0.5)] {
            for degrees in [0.0f64, 50.0, 180.0, 230.0] {
                let turn = axis.normalize() * degrees.to_radians();
                let place = Isometry3::new(Vector3::new(5.0, -20.0, 330.0), turn);
                let flat = [(50.0, 0.0), (-50.0, 0.0), (0.0, 50.0), (0.0, -50.0)];
                let markers = flat.map(|(x, y)| place * Point3::new(x, y, 0.0));
                let scanner = place * Point3::new(30.0, 0.0, 300.0);
                let plate = Plate::new(&markers, &scanner).unwrap();
                assert!((plate.radius - 60.0).abs() < 1e-9);
                let top = plate.from_map * place * Point3::new(10.0, 0.0, 25.0);
                assert!((top.z - 25.0).abs() < 1e-9, "{top}");
                assert!(plate.covers(&top));
                let beside = plate.from_map * place * Point3::new(0.0, 61.0, 5.0);
                assert!(!plate.covers(&beside));
            }
        }
    }
}
