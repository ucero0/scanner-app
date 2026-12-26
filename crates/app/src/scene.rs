//! Draws one 3D view: the background, the grid, clouds, markers and the origin.

use eframe::egui::{self, Mesh, Rect, Sense, Shape, Stroke, Ui, pos2};
use eframe::egui_wgpu;
use fusion::{Extent, NO_COLOR};
use nalgebra::{Isometry3, Matrix4, Point3, Vector2, Vector3, Vector4};
use rayon::prelude::*;
use solidcraft_theme::Tokens;

use crate::camera::Camera;
use crate::cloud_look::{CloudLook, Coloring, Spread, Style};
use crate::cloud_view::{Cloud, Dot, MarkerDot, Picture, Place, TooManyPoints, Uploader};
use crate::mouse::Mouse;
use crate::origin::{self, OriginEyes};

/// Diameter in millimetres.
const MARKER_SIZE: f32 = 6.0;
/// Lines of the grid on each side of the middle.
const GRID_LINES: i32 = 40;
/// Every so many lines, one is stronger.
const GRID_GROUP: i32 = 5;
/// The grid gets finer when the camera comes this many squares close.
const GRID_VIEW: f32 = 12.0;

/// Points ready for the graphics card.
pub struct Drawing {
    pub dots: Vec<Dot>,
    pub extent: Extent,
    pub has_colors: bool,
}

impl Drawing {
    /// Each dot gets the direction of the surface there, for the shade.
    /// `spacing` is about how far apart the points are, in millimetres.
    pub fn new(cloud: &fusion::Cloud, spacing: f32) -> Self {
        let normals = fusion::normals(cloud, spacing);
        let dots = cloud.points.par_iter().zip(normals).enumerate();
        let dots = dots.map(|(i, (point, normal))| {
            let color = cloud.colors.as_ref().map_or(NO_COLOR, |colors| colors[i]);
            Dot::new(point.position.into(), color, normal)
        });
        Self {
            dots: dots.collect(),
            extent: Extent::new(cloud.points.iter().map(|p| &p.position)),
            has_colors: cloud.colors.is_some(),
        }
    }

    pub fn moved(&self, motion: &Isometry3<f32>) -> Self {
        let dots = self.dots.par_iter().map(|dot| dot.moved(motion));
        let dots: Vec<_> = dots.collect();
        let positions: Vec<_> = dots.iter().map(|dot| Point3::from(dot.position)).collect();
        Self {
            extent: Extent::new(positions.iter()),
            has_colors: self.has_colors,
            dots,
        }
    }
}

/// A point cloud on the graphics card, and here to click on and to count.
pub struct Shown {
    pub drawing: Drawing,
    pub cloud: Cloud,
    pub spread: Spread,
    pub look: CloudLook,
}

impl Shown {
    pub fn new(
        uploader: &Uploader,
        drawing: Drawing,
        look: CloudLook,
    ) -> Result<Self, TooManyPoints> {
        Ok(Self {
            cloud: uploader.upload(&drawing.dots)?,
            spread: Spread::of(&drawing.dots),
            drawing,
            look,
        })
    }

    /// For a cloud that is still growing.
    pub fn append(
        &mut self,
        uploader: &Uploader,
        dots: &[Dot],
        extent: Extent,
    ) -> Result<(), TooManyPoints> {
        uploader.append(&mut self.cloud, dots)?;
        self.drawing.dots.extend_from_slice(dots);
        self.drawing.extent = extent;
        if self.spread.is_outdated(self.drawing.dots.len()) {
            self.spread = Spread::of(&self.drawing.dots);
        }
        Ok(())
    }

    /// Turns the first dots into the direction of the surface.
    pub fn shade(&mut self, uploader: &Uploader, normals: &[Vector3<f32>]) {
        let count = normals.len().min(self.drawing.dots.len());
        let dots = &mut self.drawing.dots[..count];
        for (dot, normal) in dots.iter_mut().zip(normals) {
            dot.face(normal);
        }
        uploader.renew(&self.cloud, dots);
    }

    pub fn style(&self) -> Style {
        self.look.style(&self.spread)
    }

    /// How the clouds of a file look at first.
    pub fn usual_coloring(has_colors: bool) -> Coloring {
        if has_colors {
            Coloring::File
        } else {
            Coloring::Along(crate::cloud_look::Axis::Z)
        }
    }
}

/// `None` without points.
pub fn extent<'a>(clouds: impl Iterator<Item = &'a Shown>) -> Option<Extent> {
    let filled = clouds.filter(|shown| !shown.cloud.is_empty());
    let extents = filled.map(|shown| shown.drawing.extent);
    extents.reduce(|all, one| all.including(&one))
}

/// What helps to find one's way in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guides {
    pub grid: bool,
    /// `None` hides all of it.
    pub origin: Option<OriginEyes>,
}

impl Guides {
    pub const NONE: Self = Self {
        grid: false,
        origin: None,
    };
}

pub struct Scene<'a> {
    pub place: Place,
    pub clouds: Vec<&'a Shown>,
    pub markers: Vec<MarkerDot>,
    /// Moves the clouds and markers, but not the guides.
    pub placement: Isometry3<f32>,
    pub guides: Guides,
    pub mouse: Mouse,
}

impl Scene<'_> {
    /// Moves the camera with the mouse and draws everything.
    pub fn show(self, ui: &mut Ui, area: Rect, camera: &mut Camera) -> egui::Response {
        let id = ui.scope_id().with(("scene", self.place));
        let response = ui.interact(area, id, Sense::click_and_drag());
        self.mouse.move_camera(camera, ui, &response);
        let painter = ui.painter_at(area);
        let tokens = Tokens::get();
        painter.add(background(area, &tokens));
        let matrix = camera.matrix(area.aspect_ratio());
        if self.guides.grid {
            painter.extend(grid(area, camera, &matrix, &tokens));
        }
        let pixels = area.size() * ui.ctx().pixels_per_point();
        let clouds = self.clouds.iter().filter(|shown| !shown.cloud.is_empty());
        // An empty view has its message there.
        let is_empty = self.markers.is_empty() && clouds.clone().next().is_none();
        let picture = Picture {
            place: self.place,
            clouds: clouds.map(|s| (s.cloud.clone(), s.style())).collect(),
            markers: self.markers,
            matrix: matrix * self.placement.to_homogeneous(),
            light: self.placement.inverse() * camera.direction(),
            size: pixels.into(),
            marker_size: MARKER_SIZE,
            magnification: camera.magnification() * pixels.y,
        };
        painter.add(egui_wgpu::Callback::new_paint_callback(area, picture));
        if let (Some(eyes), false) = (self.guides.origin, is_empty) {
            painter.extend(origin::shapes(area, camera, &matrix, &tokens, eyes));
        }
        response
    }
}

/// A double click, also with the middle button as in SolidCraft, shows all.
pub fn wants_everything(view: &egui::Response) -> bool {
    view.double_clicked() || view.double_clicked_by(egui::PointerButton::Middle)
}

/// From the top to the bottom, as in SolidCraft.
fn background(area: Rect, tokens: &Tokens) -> Shape {
    let mut mesh = Mesh::default();
    for (corner, color) in [
        (area.left_top(), tokens.viewport_top),
        (area.right_top(), tokens.viewport_top),
        (area.left_bottom(), tokens.viewport_bottom),
        (area.right_bottom(), tokens.viewport_bottom),
    ] {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    Shape::mesh(mesh)
}

/// The space between the lines: 1, 10, 100... millimetres, or five times that.
fn grid_step(distance: f32) -> f32 {
    let wanted = distance / GRID_VIEW;
    let ten = 10_f32.powf(wanted.log10().floor());
    if wanted >= 5.0 * ten { 5.0 * ten } else { ten }
}

/// Lines at height zero, always behind the points.
fn grid(area: Rect, camera: &Camera, matrix: &Matrix4<f32>, tokens: &Tokens) -> Vec<Shape> {
    let step = grid_step(camera.distance());
    let middle = |position: f32| (position / step).round() as i32;
    let (x, y) = (middle(camera.target().x), middle(camera.target().y));
    let mut shapes = Vec::new();
    for offset in -GRID_LINES..=GRID_LINES {
        let reach = GRID_LINES;
        for (line, ends) in [
            (
                x + offset,
                [(x + offset, y - reach), (x + offset, y + reach)],
            ),
            (
                y + offset,
                [(x - reach, y + offset), (x + reach, y + offset)],
            ),
        ] {
            let ends = ends.map(|(x, y)| Point3::new(x as f32 * step, y as f32 * step, 0.0));
            let color = if line % GRID_GROUP == 0 {
                tokens.grid_major
            } else {
                tokens.grid
            };
            if let Some(ends) = line_on_screen(area, matrix, ends) {
                shapes.push(Shape::line_segment(ends, Stroke::new(1.0, color)));
            }
        }
    }
    shapes
}

/// Cuts off the part behind the viewer. `None` when nothing is left.
pub fn line_on_screen(
    area: Rect,
    matrix: &Matrix4<f32>,
    ends: [Point3<f32>; 2],
) -> Option<[egui::Pos2; 2]> {
    let [a, b] = ends.map(|p| matrix * p.to_homogeneous());
    // Depth is zero at the near end of what can be seen.
    let cut = |inside: Vector4<f32>, outside: Vector4<f32>| {
        if outside.z >= 0.0 {
            outside
        } else {
            inside + (outside - inside) * (inside.z / (inside.z - outside.z))
        }
    };
    if a.z < 0.0 && b.z < 0.0 {
        return None;
    }
    let (a, b) = (cut(b, a), cut(a, b));
    let place = |p: Vector4<f32>| {
        let share = Vector2::new(1.0 + p.x / p.w, 1.0 - p.y / p.w) / 2.0;
        pos2(
            area.left() + share.x * area.width(),
            area.top() + share.y * area.height(),
        )
    };
    Some([place(a), place(b)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Side;

    #[test]
    fn the_grid_has_round_steps_of_a_useful_size() {
        for (distance, step) in [(12.0, 1.0), (100.0, 5.0), (300.0, 10.0), (700.0, 50.0)] {
            assert!(
                (grid_step(distance) - step).abs() < 1e-3 * step,
                "{distance}"
            );
        }
    }

    #[test]
    fn lines_end_in_front_of_the_viewer() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let mut camera = Camera::around(Point3::origin(), 30.0);
        camera.look_from(Side::Front);
        let matrix = camera.matrix(area.aspect_ratio());
        let far = Point3::new(0.0, 1e4, 0.0);
        let behind = Point3::new(5.0, -1e4, 0.0);
        let [a, b] = line_on_screen(area, &matrix, [far, behind]).unwrap();
        assert!((a - area.center()).length() < 1.0, "{a}");
        assert!(b.x > area.center().x && b.x.is_finite(), "{b}");
        assert!(line_on_screen(area, &matrix, [behind, behind]).is_none());
    }
}
