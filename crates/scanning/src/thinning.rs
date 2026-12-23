//! Keeps clouds small. Many lines give over a million points per second, most
//! of them where there already are some.

use std::collections::HashSet;
use std::collections::hash_map::{Entry, HashMap};

use nalgebra::Point3;

use crate::cloud::PlacedPoint;

/// Size of the small cubes that hold one point each, in millimetres.
const CUBE: f64 = 0.1;
/// Size of the cubes in which close views replace far ones, in millimetres.
const SPOT: f64 = 0.5;
/// So many points must be close before they replace others. A stray point must
/// not remove a surface.
const ENOUGH: usize = 5;
/// Views up to this much farther away than the closest are as good.
const SIMILAR: f32 = 1.1;

type Cube = [i32; 3];

fn cube(point: &Point3<f64>, size: f64) -> Cube {
    point
        .coords
        .map(|value| (value / size).floor() as i32)
        .into()
}

#[derive(Default)]
pub(crate) struct Thinner {
    taken: HashSet<Cube>,
}

impl Thinner {
    /// Whether this is the first point in its cube.
    pub fn is_new(&mut self, point: &Point3<f64>) -> bool {
        self.taken.insert(cube(point, CUBE))
    }
}

/// Which points of a finished scan are kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Choice {
    /// Close and far views alike. With many lines, the first point in a place.
    #[default]
    All,
    /// Where there are close views, far ones are left out. The error grows with
    /// the square of the distance.
    Closest,
}

impl Choice {
    /// `thins` keeps only one point where many are very close together.
    pub(crate) fn select(
        self,
        points: impl Iterator<Item = PlacedPoint>,
        thins: bool,
    ) -> Vec<PlacedPoint> {
        match self {
            Self::All => {
                let mut thinner = Thinner::default();
                points
                    .filter(|p| !thins || thinner.is_new(&p.position))
                    .collect()
            }
            Self::Closest if thins => without_far_views(closest_per_cube(points)),
            Self::Closest => without_far_views(points.collect()),
        }
    }
}

fn closest_per_cube(points: impl Iterator<Item = PlacedPoint>) -> Vec<PlacedPoint> {
    let mut places = HashMap::new();
    let mut kept: Vec<PlacedPoint> = Vec::new();
    for point in points {
        match places.entry(cube(&point.position, CUBE)) {
            Entry::Vacant(place) => {
                place.insert(kept.len());
                kept.push(point);
            }
            Entry::Occupied(place) => {
                let old = &mut kept[*place.get()];
                if point.distance < old.distance {
                    *old = point;
                }
            }
        }
    }
    kept
}

fn without_far_views(mut points: Vec<PlacedPoint>) -> Vec<PlacedPoint> {
    // The closest distances of every spot, sorted.
    let mut closest: HashMap<Cube, [f32; ENOUGH]> = HashMap::new();
    for point in &points {
        let spot = closest.entry(cube(&point.position, SPOT));
        let distances = spot.or_insert([f32::INFINITY; ENOUGH]);
        let place = distances.partition_point(|d| *d <= point.distance);
        if place < ENOUGH {
            distances[place..].rotate_right(1);
            distances[place] = point.distance;
        }
    }
    points.retain(|point| {
        let distances = &closest[&cube(&point.position, SPOT)];
        point.distance <= distances[ENOUGH - 1] * SIMILAR
    });
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cube_keeps_one_point() {
        let mut thinner = Thinner::default();
        let mut is_new = |x, y, z| thinner.is_new(&Point3::new(x, y, z));
        assert!(is_new(0.01, 0.01, 0.01));
        assert!(!is_new(0.09, 0.05, 0.02));
        assert!(is_new(-0.01, 0.01, 0.01), "zero is an edge like any other");
        assert!(is_new(0.01, 0.11, 0.01) && is_new(0.01, 0.01, 0.11));
    }

    fn points(distance: f32, count: usize, x: f64) -> impl Iterator<Item = PlacedPoint> {
        (0..count).map(move |i| PlacedPoint {
            position: Point3::new(x, 0.01 + i as f64 * 0.04, 0.01),
            distance,
            frame: i as u32,
        })
    }

    fn distances(choice: Choice, thins: bool, points: Vec<PlacedPoint>) -> Vec<f32> {
        let chosen = choice.select(points.into_iter(), thins);
        let mut distances: Vec<_> = chosen.iter().map(|p| p.distance).collect();
        distances.dedup();
        distances
    }

    #[test]
    fn close_views_replace_far_ones_only_where_there_are_enough() {
        let far = || points(400.0, 10, 0.01);
        let seen = |close: Vec<PlacedPoint>| far().chain(close).collect::<Vec<_>>();
        let close = seen(points(250.0, 8, 0.05).collect());
        assert_eq!(distances(Choice::All, false, close.clone()), [400.0, 250.0]);
        assert_eq!(distances(Choice::Closest, false, close), [250.0]);
        // Too few, somewhere else, or hardly closer.
        for (distance, count, x) in [(250.0, 4, 0.05), (250.0, 8, 0.7), (370.0, 8, 0.05)] {
            let points = seen(points(distance, count, x).collect());
            assert_eq!(distances(Choice::Closest, false, points), [400.0, distance]);
        }
    }

    #[test]
    fn with_many_lines_the_closest_point_in_a_place_stays() {
        let seen: Vec<_> = points(400.0, 10, 0.01)
            .chain(points(250.0, 10, 0.05))
            .collect();
        assert_eq!(distances(Choice::All, true, seen.clone()), [400.0]);
        assert_eq!(distances(Choice::Closest, true, seen.clone()), [250.0]);
        let count = |choice: Choice| choice.select(seen.iter().copied(), true).len();
        assert_eq!(count(Choice::All), count(Choice::Closest));
    }
}
