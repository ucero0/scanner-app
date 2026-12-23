//! The coordinates of a part as in SolidCraft: a point at zero, three axes and
//! three planes, each with its own eye in the Browser (stories U-03 and U-10).

use eframe::egui::{Color32, Rect, Shape, Stroke, vec2};
use nalgebra::{Matrix4, Point3, Vector2, Vector3};
use serde::{Deserialize, Serialize};
use solidcraft_theme::Tokens;

use crate::camera::Camera;
use crate::picking::on_screen;
use crate::scene::line_on_screen;

/// The solid part of an axis and the side of a plane, as a share of the height
/// of the view. This and the other sizes are SolidCraft's.
const SHARE: f32 = 0.075;
/// With its dashed part, an axis is this much longer.
const AXIS_REACH: f32 = 1.8;
const AXIS_WIDTH: f32 = 2.0;
const DASHED_WIDTH: f32 = 1.5;
/// Length of a dash and of a gap, in points of the screen.
const DASH: f32 = 5.0;
const PLANE_EDGE_WIDTH: f32 = 1.2;
const POINT_RADIUS: f32 = 4.5;
const POINT_EDGE: Color32 = Color32::from_gray(110);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OriginItem {
    Point,
    X,
    Y,
    Z,
    XY,
    XZ,
    YZ,
}

impl OriginItem {
    /// In the order of SolidCraft's Browser.
    pub const ALL: [Self; 7] = [
        Self::Point,
        Self::X,
        Self::Y,
        Self::Z,
        Self::XY,
        Self::XZ,
        Self::YZ,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Point => "O",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::XY => "XY",
            Self::XZ => "XZ",
            Self::YZ => "YZ",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Point => "origin_point",
            Self::X | Self::Y | Self::Z => "axis",
            Self::XY | Self::XZ | Self::YZ => "plane",
        }
    }
}

/// Which parts of the origin have an open eye, in the order of
/// [`OriginItem::ALL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OriginEyes([bool; 7]);

impl Default for OriginEyes {
    /// Without the planes, which would tint the points behind them.
    fn default() -> Self {
        Self([true, true, true, true, false, false, false])
    }
}

impl OriginEyes {
    pub fn is_open(self, item: OriginItem) -> bool {
        self.0[item as usize]
    }

    pub fn with(mut self, item: OriginItem, is_open: bool) -> Self {
        self.0[item as usize] = is_open;
        self
    }
}

/// As large on screen from any distance. Zero is mostly under or inside the
/// part, so points don't hide it.
pub fn shapes(
    area: Rect,
    camera: &Camera,
    matrix: &Matrix4<f32>,
    tokens: &Tokens,
    eyes: OriginEyes,
) -> Vec<Shape> {
    let zero = Point3::origin();
    let size = Vector2::new(area.width(), area.height());
    let place = |point: Point3<f32>| {
        let (place, distance) = on_screen(&point, matrix, size)?;
        Some((area.min + vec2(place.x, place.y), distance))
    };
    let Some((center, distance)) = place(zero) else {
        return Vec::new();
    };
    let length = SHARE * distance / camera.magnification();
    let [x, y, z] = [Vector3::x(), Vector3::y(), Vector3::z()].map(|axis| axis * length);
    let [red, green, blue] = tokens.axes();
    let mut planes = Vec::new();
    let mut lines = Vec::new();
    let mut plane = |a: Vector3<f32>, b: Vector3<f32>| {
        let corners = [zero, zero + a, zero + a + b, zero + b].map(&place);
        // Not drawn when a corner is behind the viewer.
        let corners: Option<Vec<_>> = corners.into_iter().map(|c| Some(c?.0)).collect();
        let edge = Stroke::new(PLANE_EDGE_WIDTH, tokens.origin_plane_edge);
        planes.extend(corners.map(|c| Shape::convex_polygon(c, tokens.origin_plane, edge)));
    };
    let mut axis = |axis: Vector3<f32>, color: Color32| {
        let (solid, end) = (zero + axis, zero + axis * AXIS_REACH);
        if let Some(ends) = line_on_screen(area, matrix, [solid, end]) {
            let stroke = Stroke::new(DASHED_WIDTH, color);
            lines.extend(Shape::dashed_line(&ends, stroke, DASH, DASH));
        }
        if let Some(ends) = line_on_screen(area, matrix, [zero, solid]) {
            lines.push(Shape::line_segment(ends, Stroke::new(AXIS_WIDTH, color)));
        }
    };
    let mut points = Vec::new();
    for item in OriginItem::ALL {
        if !eyes.is_open(item) {
            continue;
        }
        match item {
            OriginItem::Point => points.extend([
                Shape::circle_filled(center, POINT_RADIUS, tokens.origin_point),
                Shape::circle_stroke(center, POINT_RADIUS, Stroke::new(1.0, POINT_EDGE)),
            ]),
            OriginItem::X => axis(x, red),
            OriginItem::Y => axis(y, green),
            OriginItem::Z => axis(z, blue),
            OriginItem::XY => plane(x, y),
            OriginItem::XZ => plane(x, z),
            OriginItem::YZ => plane(y, z),
        }
    }
    planes.into_iter().chain(lines).chain(points).collect()
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Pos2, pos2};

    use super::*;
    use crate::camera::Side;

    const NOTHING: OriginEyes = OriginEyes([false; 7]);

    fn seen_from_front(center: Point3<f32>, radius: f32, eyes: OriginEyes) -> (Rect, Vec<Shape>) {
        let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 600.0));
        let mut camera = Camera::around(center, radius);
        camera.look_from(Side::Front);
        let matrix = camera.matrix(area.aspect_ratio());
        let shapes = shapes(area, &camera, &matrix, &Tokens::get(), eyes);
        (area, shapes)
    }

    fn solid_axes(shapes: &[Shape]) -> Vec<[Pos2; 2]> {
        let axes = shapes.iter().filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke } if stroke.width == AXIS_WIDTH => Some(*points),
            _ => None,
        });
        axes.collect()
    }

    #[test]
    fn the_axes_start_at_zero_and_are_as_large_from_any_distance() {
        for radius in [5.0, 50.0, 2000.0] {
            let (area, shapes) = seen_from_front(Point3::origin(), radius, OriginEyes::default());
            let [x, _, z] = solid_axes(&shapes)[..] else {
                panic!("not three axes");
            };
            let size = SHARE * area.height();
            for (axis, end) in [(x, vec2(size, 0.0)), (z, vec2(0.0, -size))] {
                assert!((axis[0] - area.center()).length() < 0.1, "{radius}");
                assert!((axis[1] - axis[0] - end).length() < 0.1, "{radius}");
            }
        }
    }

    #[test]
    fn a_closed_eye_hides_only_its_own_item() {
        let count = |eyes| seen_from_front(Point3::origin(), 50.0, eyes).1.len();
        assert_eq!(count(NOTHING), 0);
        for item in OriginItem::ALL {
            assert!(count(NOTHING.with(item, true)) > 0, "{item:?}");
        }
        let eyes = NOTHING.with(OriginItem::X, true).with(OriginItem::XZ, true);
        let (_, shapes) = seen_from_front(Point3::origin(), 50.0, eyes);
        assert_eq!(solid_axes(&shapes).len(), 1);
        let is_plane = |shape: &&Shape| matches!(shape, Shape::Path(path) if path.closed);
        assert_eq!(shapes.iter().filter(is_plane).count(), 1);
    }

    #[test]
    fn an_origin_behind_the_viewer_is_not_drawn() {
        let center = Point3::new(0.0, 1000.0, 0.0);
        let (_, shapes) = seen_from_front(center, 30.0, OriginEyes([true; 7]));
        assert!(shapes.is_empty());
    }
}
