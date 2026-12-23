//! Invented objects, seen from outside all around.

use nalgebra::{Point3, Vector3};

use crate::Surface;

pub(crate) type Points = Vec<(Point3<f64>, Vector3<f64>)>;

/// About 0.35 mm between points, with a scatter of up to 0.03 mm.
fn from_shape(shape: impl Fn(f64, f64) -> Vector3<f64>) -> Points {
    let mut points = Points::new();
    for row in 0..220 {
        let polar = (f64::from(row) + 0.5) / 220.0 * std::f64::consts::PI;
        let count = (440.0 * polar.sin()).ceil() as i32;
        for column in 0..count {
            let around = f64::from(column) / f64::from(count) * std::f64::consts::TAU;
            let noise = f64::from((row * 7919 + column * 104_729) % 61 - 30) * 1e-3;
            let place = shape(polar, around);
            points.push((
                Point3::from(place + place.normalize() * noise),
                place.normalize(),
            ));
        }
    }
    points
}

fn direction(polar: f64, around: f64) -> Vector3<f64> {
    Vector3::new(
        polar.sin() * around.cos(),
        polar.sin() * around.sin(),
        polar.cos(),
    )
}

/// An uneven lump that looks different from every side.
pub(crate) fn lump() -> Points {
    from_shape(|polar, around| {
        let d = direction(polar, around);
        let bumps = 2.5 * (3.0 * d.x + 1.0).sin() * (2.0 * d.y).cos()
            + 2.0 * (4.0 * d.z + 2.0 * d.x).sin()
            + 1.5 * (5.0 * d.y + 0.5).sin();
        d * (22.0 + bumps)
    })
}

/// Looks the same after a half turn around z, and only then.
pub(crate) fn twofold() -> Points {
    from_shape(|polar, around| {
        let d = direction(polar, around);
        let bumps = 6.0 * (2.0 * around).cos() * polar.sin().powi(2)
            + 2.0 * (3.0 * d.z + 0.7).sin()
            + 1.5 * (2.0 * around + 3.0 * d.z).sin() * polar.sin().powi(2);
        d * (22.0 + bumps)
    })
}

/// A vase, which can turn around z.
pub(crate) fn vase() -> Points {
    from_shape(|polar, around| {
        let d = direction(polar, around);
        d * (22.0 + 3.0 * (4.0 * d.z + 0.5).sin())
    })
}

pub(crate) fn surface(points: &Points) -> Surface {
    Surface::new(points).unwrap()
}
