//! Finds how the scanner moved by recognising the pattern of markers (story
//! T-03). Only distances between markers are used, so no earlier position is
//! needed.

use nalgebra::{Isometry3, Matrix3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};

/// How far a marker may be from its place in the map, in millimetres.
const TOLERANCE: f64 = 0.5;
/// Three markers can fit a wrong place by chance; a fourth confirms it.
pub const MIN_MARKERS: usize = 4;
/// Triangles smaller than this, in millimetres, give an unsteady position.
const MIN_HEIGHT: f64 = 8.0;
/// How many triangles of seen markers to try.
const TRIES: usize = 20;
/// A second place that explains this share of the markers makes both doubtful.
const RIVAL_SHARE: f64 = 0.7;

#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    /// Moves points from what the scanner sees to the map.
    pub motion: Isometry3<f64>,
    /// Seen marker and map marker, as positions in the given lists.
    pub pairs: Vec<(usize, usize)>,
    /// Typical distance between seen markers and the map, in millimetres.
    pub error: f64,
}

/// Recognises markers in the map. `None` when there are too few, or when they
/// fit in more than one place, as markers in even rows do.
pub fn find_pose(seen: &[Point3<f64>], map: &[Point3<f64>]) -> Option<Pose> {
    let mut poses: Vec<Pose> = Vec::new();
    for corners in triangles(seen).take(TRIES) {
        for places in matching_triangles(corners.map(|i| seen[i]), map) {
            let motion = align(&corners.map(|i| seen[i]), &places.map(|i| map[i]))?;
            let pairs = pair_up(&motion, seen, map);
            let is_new = poses.iter().all(|p| p.pairs != pairs);
            if pairs.len() >= MIN_MARKERS && is_new {
                poses.extend(refine(pairs, seen, map));
            }
        }
    }
    let rank = |p: &Pose| (p.pairs.len(), -p.error);
    let best = poses.iter().max_by(|a, b| {
        rank(a)
            .partial_cmp(&rank(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    })?;
    let is_rival = |p: &Pose| {
        let shared = p.pairs.iter().filter(|x| best.pairs.contains(x)).count();
        2 * shared < p.pairs.len() && p.pairs.len() as f64 > RIVAL_SHARE * best.pairs.len() as f64
    };
    (!poses.iter().any(is_rival)).then(|| best.clone())
}

/// Well-spread triangles, using different markers early on.
fn triangles(points: &[Point3<f64>]) -> impl Iterator<Item = [usize; 3]> {
    let count = points.len();
    let steps = (1..count).flat_map(move |s| (s + 1..count).map(move |t| (s, t)));
    steps
        .flat_map(move |(s, t)| (0..count).map(move |i| [i, (i + s) % count, (i + t) % count]))
        .filter(|corners| height(corners.map(|i| points[i])) >= MIN_HEIGHT)
}

/// Smallest height of a triangle.
fn height([a, b, c]: [Point3<f64>; 3]) -> f64 {
    let longest = (b - a).norm().max((c - b).norm()).max((a - c).norm());
    (b - a).cross(&(c - a)).norm() / longest
}

/// Places in the map with the same three side lengths.
fn matching_triangles(
    [a, b, c]: [Point3<f64>; 3],
    map: &[Point3<f64>],
) -> impl Iterator<Item = [usize; 3]> {
    let near = move |i: usize, length: f64| {
        (0..map.len()).filter(move |&j| ((map[i] - map[j]).norm() - length).abs() < TOLERANCE)
    };
    let (ab, bc, ca) = ((b - a).norm(), (c - b).norm(), (a - c).norm());
    (0..map.len()).flat_map(move |i| {
        near(i, ab).flat_map(move |j| {
            near(j, bc)
                .filter(move |&k| ((map[i] - map[k]).norm() - ca).abs() < TOLERANCE)
                .map(move |k| [i, j, k])
        })
    })
}

/// Pairs each seen marker with the map marker it lands on.
fn pair_up(
    motion: &Isometry3<f64>,
    seen: &[Point3<f64>],
    map: &[Point3<f64>],
) -> Vec<(usize, usize)> {
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (s, point) in seen.iter().enumerate() {
        let moved = motion * point;
        let place = (0..map.len()).find(|&m| (map[m] - moved).norm() < TOLERANCE);
        if let Some(m) = place
            && pairs.iter().all(|p| p.1 != m)
        {
            pairs.push((s, m));
        }
    }
    pairs
}

/// Uses every pair, not just three, for the final position.
fn refine(pairs: Vec<(usize, usize)>, seen: &[Point3<f64>], map: &[Point3<f64>]) -> Option<Pose> {
    let from: Vec<_> = pairs.iter().map(|p| seen[p.0]).collect();
    let to: Vec<_> = pairs.iter().map(|p| map[p.1]).collect();
    let motion = align(&from, &to)?;
    let squares = from
        .iter()
        .zip(&to)
        .map(|(f, t)| (motion * f - t).norm_squared());
    let error = (squares.sum::<f64>() / pairs.len() as f64).sqrt();
    Some(Pose {
        motion,
        pairs,
        error,
    })
}

/// The rotation and shift that bring `from` closest to `to` (Kabsch method).
fn align(from: &[Point3<f64>], to: &[Point3<f64>]) -> Option<Isometry3<f64>> {
    let middle = |points: &[Point3<f64>]| {
        points.iter().map(|p| p.coords).sum::<Vector3<f64>>() / points.len() as f64
    };
    let (from_middle, to_middle) = (middle(from), middle(to));
    let spread: Matrix3<f64> = from
        .iter()
        .zip(to)
        .map(|(f, t)| (t.coords - to_middle) * (f.coords - from_middle).transpose())
        .sum();
    let svd = spread.svd(true, true);
    let (u, v) = (svd.u?, svd.v_t?);
    // Without this, flat groups of markers could come out mirrored.
    let mirror = Matrix3::from_diagonal(&Vector3::new(1.0, 1.0, (u * v).determinant().signum()));
    let rotation = Rotation3::from_matrix_unchecked(u * mirror * v);
    let shift = Translation3::from(to_middle - rotation * from_middle);
    Some(Isometry3::from_parts(
        shift,
        UnitQuaternion::from_rotation_matrix(&rotation),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Repeatable "random" numbers between -1 and 1.
    fn noise(seed: u64) -> impl FnMut() -> f64 {
        let mut state = seed;
        move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / f64::from(1u32 << 30) - 1.0
        }
    }

    /// Markers scattered on a turntable plate 200 mm wide.
    fn plate(count: usize) -> Vec<Point3<f64>> {
        let mut random = noise(7);
        let mut markers: Vec<Point3<f64>> = Vec::new();
        while markers.len() < count {
            let p = Point3::new(100.0 * random(), 100.0 * random(), 0.0);
            if markers.iter().all(|m| (m - p).norm() > 12.0) {
                markers.push(p);
            }
        }
        markers
    }

    fn turned(degrees: f64) -> Isometry3<f64> {
        let turn = Vector3::new(0.3, 0.2, 1.0).normalize() * degrees.to_radians();
        Isometry3::new(Vector3::new(12.0, -30.0, 330.0), turn)
    }

    /// What the scanner sees, with 0.05 mm of noise.
    fn view(map: &[Point3<f64>], motion: &Isometry3<f64>, seed: u64) -> Vec<Point3<f64>> {
        let mut random = noise(seed);
        let mut wobble = || 0.05 * random();
        map.iter()
            .map(|p| motion.inverse() * p + Vector3::new(wobble(), wobble(), wobble()))
            .collect()
    }

    #[test]
    fn finds_any_turn_from_part_of_the_markers() {
        let map = plate(40);
        for step in 0..36u64 {
            let truth = turned(step as f64 * 10.0);
            // Every third marker is visible, plus two reflections.
            let mut seen: Vec<_> = view(&map, &truth, step + 1)
                .into_iter()
                .step_by(3)
                .collect();
            seen.insert(0, Point3::new(5.0, 9.0, 200.0));
            seen.push(Point3::new(-40.0, 31.0, 280.0));
            let pose = find_pose(&seen, &map).unwrap();
            assert_eq!(pose.pairs.len(), 14);
            assert!(pose.pairs.iter().all(|&(s, m)| m == 3 * (s - 1)));
            let turn = pose.motion.rotation.angle_to(&truth.rotation).to_degrees();
            assert!(turn < 0.05, "{turn}");
            for p in &map {
                let missed = (pose.motion * (truth.inverse() * p) - p).norm();
                assert!(missed < 0.15, "{missed}");
            }
        }
    }

    #[test]
    fn refuses_even_rows() {
        let map: Vec<_> = (0..50)
            .map(|i| Point3::new(11.0 * f64::from(i % 10), 11.0 * f64::from(i / 10), 0.0))
            .collect();
        assert_eq!(find_pose(&view(&map, &turned(10.0), 3), &map), None);
        assert_eq!(find_pose(&view(&map[..30], &turned(10.0), 3), &map), None);
    }

    #[test]
    fn refuses_too_few_unknown_or_lined_up_markers() {
        let map = plate(40);
        let seen = view(&map, &turned(20.0), 4);
        assert!(find_pose(&seen[..4], &map).is_some());
        assert_eq!(find_pose(&seen[..3], &map), None);
        assert_eq!(find_pose(&[], &map), None);
        assert_eq!(find_pose(&seen, &[]), None);
        let mut random = noise(99);
        let other: Vec<_> = (0..12)
            .map(|_| Point3::new(100.0 * random(), 100.0 * random(), 300.0))
            .collect();
        assert_eq!(find_pose(&other, &map), None);
        let line: Vec<_> = [0.0, 13.0, 31.0, 58.0]
            .map(|x| Point3::new(x, 0.0, 0.0))
            .to_vec();
        assert_eq!(find_pose(&line, &line), None);
    }
}
