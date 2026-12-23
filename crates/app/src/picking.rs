//! Three places clicked on two scans, to show how they fit together (story
//! A-08).

use nalgebra::{Matrix4, Point3, Vector2};
use project::Match;
use rayon::prelude::*;

/// How close to a point a click must be, in points of the screen.
const REACH: f32 = 8.0;
/// Points this much further away than the nearest one, in millimetres, belong to
/// the same surface.
const LAYER: f32 = 1.0;
pub const PLACES: usize = 3;

/// The point under the mouse that is nearest to the viewer. `mouse` and `size`
/// are in points of the screen, from the top left corner of the view.
pub fn point_at<'a>(
    points: impl ParallelIterator<Item = &'a [f32; 3]>,
    matrix: &Matrix4<f32>,
    mouse: Vector2<f32>,
    size: Vector2<f32>,
) -> Option<Point3<f32>> {
    let near = points.filter_map(|point| {
        let point = Point3::from(*point);
        let (place, distance) = on_screen(&point, matrix, size)?;
        let missed = (place - mouse).norm();
        (missed < REACH).then_some((point, distance, missed))
    });
    let near: Vec<_> = near.collect();
    let front = near.iter().map(|n| n.1).min_by(f32::total_cmp)?;
    let layer = near.iter().filter(|n| n.1 < front + LAYER);
    layer.min_by(|a, b| a.2.total_cmp(&b.2)).map(|n| n.0)
}

/// Where a point is on the screen, and its distance. `None` behind the viewer.
pub fn on_screen(
    point: &Point3<f32>,
    matrix: &Matrix4<f32>,
    size: Vector2<f32>,
) -> Option<(Vector2<f32>, f32)> {
    let p = matrix * point.to_homogeneous();
    let place = Vector2::new(1.0 + p.x / p.w, 1.0 - p.y / p.w);
    (p.w > 0.0).then(|| (place.component_mul(&size) / 2.0, p.w))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The scan that is being added.
    New,
    /// The project.
    Part,
}

/// The clicks so far. The first on one side belongs to the first on the other.
#[derive(Debug, Default)]
pub struct Picks(Vec<(Side, Point3<f32>)>);

impl Picks {
    pub fn on(&self, side: Side) -> impl Iterator<Item = &Point3<f32>> {
        let picks = self.0.iter().filter(move |(on, _)| *on == side);
        picks.map(|(_, place)| place)
    }

    /// More than three on one side are ignored.
    pub fn add(&mut self, side: Side, place: Point3<f32>) {
        if self.on(side).count() < PLACES {
            self.0.push((side, place));
        }
    }

    pub fn undo(&mut self) {
        self.0.pop();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `None` until both sides have three.
    pub fn matches(&self) -> Option<[Match; PLACES]> {
        let on_new = self.on(Side::New);
        let matches = on_new.zip(self.on(Side::Part));
        let matches: Vec<Match> = matches.map(|(a, b)| [a.cast(), b.cast()]).collect();
        matches.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::Vector3;

    use super::*;
    use crate::camera::{Camera, Side as View};

    #[test]
    fn a_click_finds_the_front_and_not_the_back() {
        let mut camera = Camera::around(Point3::origin(), 20.0);
        camera.look_from(View::Front);
        let size = Vector2::new(600.0, 400.0);
        let matrix = camera.matrix(1.5);
        // Two walls with a point every 0.5 mm; the front one is at y = -5.
        let wall = |y: f32| {
            (0..3600).map(move |i| {
                [
                    (i % 60) as f32 * 0.5 - 15.0,
                    y,
                    (i / 60) as f32 * 0.5 - 15.0,
                ]
            })
        };
        let points: Vec<_> = wall(5.0).chain(wall(-5.0)).collect();
        let target = Point3::new(3.0, -5.0, 7.5);
        let (mouse, _) = on_screen(&target, &matrix, size).unwrap();
        let found = point_at(points.par_iter(), &matrix, mouse, size).unwrap();
        assert!((found - target).norm() < 1e-3, "{found}");
        let beside = Vector2::new(5.0, 5.0);
        assert_eq!(point_at(points.par_iter(), &matrix, beside, size), None);
        let behind = Point3::from(camera.direction() * 1000.0);
        assert_eq!(on_screen(&behind, &matrix, size), None);
    }

    #[test]
    fn clicks_are_paired_in_their_order() {
        let mut picks = Picks::default();
        let at = |x: f32| Point3::from(Vector3::new(x, 0.0, 0.0));
        for x in [1.0, 2.0, 3.0, 4.0] {
            picks.add(Side::New, at(x));
        }
        picks.add(Side::Part, at(10.0));
        picks.add(Side::Part, at(20.0));
        assert_eq!(picks.matches(), None);
        picks.undo();
        picks.add(Side::Part, at(21.0));
        picks.add(Side::Part, at(30.0));
        let matches = picks.matches().unwrap();
        let expected = [[1.0, 10.0], [2.0, 21.0], [3.0, 30.0]];
        assert_eq!(matches.map(|m| m.map(|p| p.x)), expected);
    }
}
