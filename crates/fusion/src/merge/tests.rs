use nalgebra::{Translation3, UnitQuaternion};

use super::*;
use crate::CloudPoint;

const SPACING: f32 = 0.2;

/// Repeatable noise with a normal distribution and a spread of 1.
struct Noise(u64);

impl Noise {
    fn even(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / f64::from(1_u32 << 31)
    }

    fn next(&mut self) -> f64 {
        (0..12).map(|_| self.even()).sum::<f64>() - 6.0
    }
}

fn cloud(points: impl IntoIterator<Item = (Vector3<f64>, Vector3<f64>)>) -> Cloud {
    let point = |(position, to_scanner): (Vector3<f64>, Vector3<f64>)| CloudPoint {
        position: Point3::from(position).cast(),
        frame: 0,
        distance: 0.0,
        to_scanner: to_scanner.cast(),
    };
    Cloud {
        points: points.into_iter().map(point).collect(),
        colors: None,
        markers: Vec::new(),
    }
}

fn ball(radius: f64, noise: f64, seed: u64) -> Cloud {
    let mut random = Noise(seed);
    let count = (radius * radius * 1500.0) as usize;
    cloud((0..count).map(|_| {
        let d = Vector3::new(random.next(), random.next(), random.next()).normalize();
        (d * (radius + noise * random.next()), d)
    }))
}

/// The top and one side of a block, which meet at x = 0 and z = 0.
fn edge(noise: f64, seed: u64) -> Cloud {
    let mut random = Noise(seed);
    let to_scanner = Vector3::new(1.0, 0.0, 1.0).normalize();
    cloud((0..40_000).map(|i| {
        let (depth, y) = (random.even() * 6.0, random.even() * 12.0);
        let off = noise * random.next();
        let place = if i % 2 == 0 {
            Vector3::new(-depth, y, off)
        } else {
            Vector3::new(off, y, -depth)
        };
        (place, to_scanner)
    }))
}

fn rest(cloud: Cloud) -> (Cloud, Isometry3<f64>) {
    (cloud, Isometry3::identity())
}

fn mean_and_spread(values: &[f64]) -> (f64, f64) {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let squares = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>();
    (mean, (squares / values.len() as f64).sqrt())
}

#[test]
fn a_noisy_ball_gets_smooth_and_keeps_its_size() {
    for radius in [5.0, 12.0] {
        let points = merge(
            &[rest(ball(radius, 0.05, 1)), rest(ball(radius, 0.05, 2))],
            SPACING,
        );
        let distances: Vec<_> = points
            .iter()
            .map(|p| p.position.coords.cast::<f64>().norm())
            .collect();
        let (mean, spread) = mean_and_spread(&distances);
        assert!((mean - radius).abs() < 0.004, "{radius}: {mean}");
        assert!(spread < 0.012, "{radius}: {spread}");
    }
}

#[test]
fn points_are_spread_evenly() {
    let points = merge(
        &[rest(ball(8.0, 0.05, 1)), rest(ball(8.0, 0.05, 2))],
        SPACING,
    );
    let nearest = |p: &ColoredPoint| {
        let others = points.iter().map(|o| (o.position - p.position).norm());
        others.filter(|d| *d > 0.0).fold(f32::MAX, f32::min)
    };
    let mut nearest: Vec<_> = points.iter().step_by(20).map(nearest).collect();
    nearest.sort_by(f32::total_cmp);
    let at = |share: usize| nearest[nearest.len() * share / 100];
    assert!(
        at(2) > 0.8 * SPACING && at(98) < 1.5 * SPACING,
        "{} {}",
        at(2),
        at(98)
    );
}

#[test]
fn an_edge_stays_sharp() {
    let points = merge(&[rest(edge(0.04, 1)), rest(edge(0.04, 2))], SPACING);
    // Away from the borders of the pieces.
    let inside = points
        .iter()
        .map(|p| p.position)
        .filter(|p| p.y > 1.0 && p.y < 11.0);
    let distance = |p: Point3<f32>| f64::from(p.x.max(p.z));
    let distances: Vec<_> = inside.clone().map(distance).collect();
    let (mean, spread) = mean_and_spread(&distances);
    assert!(mean.abs() < 0.01 && spread < 0.02, "{mean} {spread}");
    // How close the points come to the corner itself.
    let corner = inside.map(|p| p.x + p.z).fold(f32::MIN, f32::max);
    assert!(corner > -0.15, "{corner}");
}

#[test]
fn a_noisy_scan_counts_less() {
    let flat = |height: f64, noise: f64, seed| {
        let mut random = Noise(seed);
        cloud((0..20_000).map(|_| {
            let (x, y) = (random.even() * 10.0, random.even() * 10.0);
            (
                Vector3::new(x, y, height + noise * random.next()),
                Vector3::z(),
            )
        }))
    };
    let points = merge(
        &[rest(flat(0.0, 0.02, 1)), rest(flat(0.05, 0.08, 2))],
        SPACING,
    );
    let heights: Vec<_> = points.iter().map(|p| f64::from(p.position.z)).collect();
    let (mean, _) = mean_and_spread(&heights);
    assert!(mean < 0.012, "{mean}");
}

#[test]
fn a_scan_that_is_a_little_off_makes_no_second_layer() {
    for spacing in [0.1, SPACING] {
        let good = ball(6.0, 0.02, 1);
        let off = ball(6.25, 0.06, 2);
        let points = merge(&[rest(off), rest(good)], spacing);
        let distances = points.iter().map(|p| p.position.coords.norm());
        let farthest = distances.fold(0.0, f32::max);
        assert!(farthest < 6.1, "{spacing}: {farthest}");
    }
}

#[test]
fn moves_scans_and_takes_colors_only_from_those_that_have_some() {
    let motion = Translation3::new(3.0, 0.0, -2.0) * UnitQuaternion::from_scaled_axis(Vector3::x());
    let mut colored = ball(5.0, 0.0, 1);
    for p in &mut colored.points {
        p.position = motion.inverse().cast() * p.position;
        p.to_scanner = motion.inverse().cast::<f32>() * p.to_scanner;
    }
    colored.colors = Some(vec![[10, 200, 30]; colored.points.len()]);
    let points = merge(&[rest(ball(5.0, 0.0, 2)), (colored, motion)], SPACING);
    for point in &points {
        assert!((point.position.coords.norm() - 5.0).abs() < 0.01);
        assert_eq!(point.color, [10, 200, 30]);
        assert!(point.to_scanner.dot(&point.position.coords) > 4.9);
    }
    let plain = merge(&[rest(ball(5.0, 0.0, 2))], SPACING);
    assert!(plain.iter().all(|p| p.color == NO_COLOR));
}

#[test]
fn strays_are_left_out() {
    let mut scan = ball(5.0, 0.02, 1);
    let clean = merge(&[rest(scan.clone())], SPACING).len();
    let stray = scan.points[0];
    for i in 0..40 {
        // A small separate piece, and single points.
        let place = |x: f32, y: f32| CloudPoint {
            position: Point3::new(x, y, 9.0),
            ..stray
        };
        scan.points
            .push(place(0.1 * (i % 6) as f32, 0.1 * (i / 6) as f32));
        scan.points.push(place(9.0 + i as f32, 0.0));
    }
    assert_eq!(merge(&[rest(scan)], SPACING).len(), clean);
    assert!(merge(&[], SPACING).is_empty());
    assert!(merge(&[rest(cloud([]))], SPACING).is_empty());
}
