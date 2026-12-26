//! Invented objects, seen from outside all around.

use std::f64::consts::TAU;

use nalgebra::{Isometry3, Point3, Vector3};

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

/// Distance between made-up points, in millimetres.
const STEP: f64 = 0.3;

fn noise(seed: usize) -> f64 {
    ((seed * 7919) % 61) as f64 * 1e-3 - 0.03
}

/// A flat piece from a corner along two sides, facing `a` x `b`.
fn sheet(points: &mut Points, corner: Vector3<f64>, a: Vector3<f64>, b: Vector3<f64>) {
    let normal = a.cross(&b).normalize();
    let steps = |side: &Vector3<f64>| (side.norm() / STEP).ceil() as usize;
    let (rows, columns) = (steps(&a), steps(&b));
    for i in 0..=rows {
        for j in 0..=columns {
            let place = corner + a * (i as f64 / rows as f64) + b * (j as f64 / columns as f64);
            let place = place + normal * noise(i * columns + j);
            points.push((Point3::from(place), normal));
        }
    }
}

/// A block around z, standing on zero.
pub(crate) fn block(length: f64, width: f64, height: f64, has_bottom: bool) -> Points {
    let (x, y, z) = (
        Vector3::x() * length,
        Vector3::y() * width,
        Vector3::z() * height,
    );
    let low = -(x + y) / 2.0;
    let mut points = Points::new();
    sheet(&mut points, low + z, x, y);
    sheet(&mut points, low, x, z);
    sheet(&mut points, low, z, y);
    sheet(&mut points, low + y, z, x);
    sheet(&mut points, low + x, y, z);
    if has_bottom {
        sheet(&mut points, low, y, x);
    }
    points
}

/// Round around z, standing on zero.
pub(crate) fn rod(radius: f64, height: f64, has_ends: bool) -> Points {
    let mut points = Points::new();
    let around = (TAU * radius / STEP) as usize;
    for i in 0..around {
        let angle = i as f64 / around as f64 * TAU;
        let normal = Vector3::new(angle.cos(), angle.sin(), 0.0);
        for j in 0..=(height / STEP) as usize {
            let place = normal * (radius + noise(i * 211 + j));
            points.push((
                Point3::from(place + Vector3::z() * (j as f64 * STEP)),
                normal,
            ));
        }
    }
    let steps = (radius / STEP) as i32;
    for (i, j) in (-steps..=steps).flat_map(|i| (-steps..=steps).map(move |j| (i, j))) {
        let place = Vector3::new(f64::from(i), f64::from(j), 0.0) * STEP;
        if has_ends && place.norm() < radius {
            points.push((Point3::from(place), -Vector3::z()));
            points.push((Point3::from(place + Vector3::z() * height), Vector3::z()));
        }
    }
    points
}

pub(crate) fn moved(points: &Points, motion: &Isometry3<f64>) -> Points {
    let moved = points.iter().map(|(p, d)| (motion * p, motion * d));
    moved.collect()
}

pub(crate) fn poses() -> [Isometry3<f64>; 4] {
    let pose =
        |turn: [f64; 3]| Isometry3::new(Vector3::new(40.0, -15.0, 60.0), Vector3::from(turn));
    [
        pose([0.0, 0.0, 0.4]),
        pose([0.7, -0.3, 1.1]),
        pose([2.9, 0.5, -0.2]),
        pose([0.0, 1.6, 0.9]),
    ]
}
