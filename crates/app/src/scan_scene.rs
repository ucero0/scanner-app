//! The new or opened scan in the 3D view, with its markers.

use eframe::egui::{self, Color32, Rect, Ui};
use fusion::{ColoredPoint, Extent};
use nalgebra::{Isometry3, Point3, Vector3};
use scanning::{MapMarker, ShotUpdate, Update};

use crate::camera::{Camera, Side};
use crate::cloud_look::CloudLook;
use crate::cloud_view::{Dot, MarkerDot, Place, TooManyPoints, Uploader};
use crate::mouse::Mouse;
use crate::scene::{Drawing, Guides, Scene, Shown, wants_everything};

/// Markers that the scanner sees now, and all others.
pub const IN_VIEW: Color32 = Color32::from_rgb(60, 225, 75);
pub const OUT_OF_VIEW: Color32 = Color32::from_rgb(150, 155, 165);

pub struct ScanScene {
    /// The laser points of a running scan, or a finished cloud.
    shown: Option<Shown>,
    /// The turns in HD of a running scan.
    turns: Vec<Shown>,
    /// The next stop belongs to another turn.
    is_new_turn: bool,
    pub markers: Vec<MapMarker>,
    pub is_cloud_visible: bool,
    /// The eye of the folder that the cloud is in.
    pub is_folder_visible: bool,
    pub are_markers_visible: bool,
    pub camera: Camera,
    /// Keeps a growing cloud in view, until the user moves the camera.
    pub follows: bool,
}

impl ScanScene {
    pub fn new() -> Self {
        Self {
            shown: None,
            turns: Vec::new(),
            is_new_turn: true,
            markers: Vec::new(),
            is_cloud_visible: true,
            is_folder_visible: true,
            are_markers_visible: true,
            camera: Camera::around(Point3::origin(), 50.0),
            follows: true,
        }
    }

    /// Makes room for something new.
    pub fn clear(&mut self) {
        self.shown = None;
        self.turns.clear();
        self.is_new_turn = true;
        self.markers.clear();
        self.is_cloud_visible = true;
        self.is_folder_visible = true;
        self.follows = true;
        self.camera.look_from(Side::Corner);
    }

    /// Adds the newest points of a running scan.
    pub fn grow(&mut self, uploader: &Uploader, update: Update) -> Result<(), TooManyPoints> {
        let dots: Vec<_> = update.points.iter().map(Dot::from).collect();
        self.markers = update.markers;
        match &mut self.shown {
            Some(shown) if !update.is_new_cloud => shown.append(uploader, &dots, update.extent)?,
            _ => {
                let drawing = Drawing {
                    dots,
                    extent: update.extent,
                    has_colors: false,
                };
                self.shown = Some(replacing(self.shown.take(), uploader, drawing)?);
            }
        }
        if self.follows {
            self.show_all();
        }
        Ok(())
    }

    /// The stops from now on don't replace those of the turn before.
    pub fn begin_turn(&mut self) {
        self.is_new_turn = true;
    }

    /// Shows the stops of a turn in HD so far, with their colours, beside the
    /// other parts of the scan.
    pub fn show_stops(
        &mut self,
        uploader: &Uploader,
        update: ShotUpdate,
    ) -> Result<(), TooManyPoints> {
        let dot = |p: &ColoredPoint| Dot::new(p.position.into(), p.color, Vector3::zeros());
        let drawing = Drawing {
            dots: update.points.iter().map(dot).collect(),
            extent: update.extent,
            has_colors: true,
        };
        self.markers = update.markers;
        let before = if std::mem::take(&mut self.is_new_turn) {
            None
        } else {
            self.turns.pop()
        };
        self.turns.push(replacing(before, uploader, drawing)?);
        if self.follows {
            self.show_all();
        }
        Ok(())
    }

    /// The one whose look can be changed.
    pub fn editable(&mut self) -> Option<&mut Shown> {
        self.shown.as_mut().or(self.turns.last_mut())
    }

    fn parts(&self) -> impl Iterator<Item = &Shown> {
        self.shown.iter().chain(&self.turns)
    }

    /// The finished cloud may be placed a little differently than its preview.
    /// If the user chose a view, it moves along.
    pub fn complete(
        &mut self,
        uploader: &Uploader,
        drawing: Drawing,
        markers: Vec<Point3<f32>>,
    ) -> Result<(), TooManyPoints> {
        if let Some(before) = extent(self.parts()) {
            self.camera.follow(drawing.extent.center - before.center);
        }
        let mut parts = self.shown.take().into_iter().chain(self.turns.drain(..));
        // Colours chosen for a laser scan don't suit one with turns in HD.
        let look = parts.find(|part| part.drawing.has_colors == drawing.has_colors);
        let look = look.map(|part| part.look);
        drop(parts);
        let look =
            look.unwrap_or_else(|| CloudLook::new(Shown::usual_coloring(drawing.has_colors)));
        let markers = markers.into_iter().map(|position| MapMarker {
            position,
            is_in_view: false,
        });
        self.markers = markers.collect();
        self.shown = Some(Shown::new(uploader, drawing, look)?);
        if self.follows {
            self.show_all();
        }
        Ok(())
    }

    fn visible_clouds(&self) -> impl Iterator<Item = &Shown> {
        let is_visible = self.is_cloud_visible && self.is_folder_visible;
        let parts = self.parts().filter(move |_| is_visible);
        parts.filter(|shown| !shown.cloud.is_empty())
    }

    fn visible_markers(&self) -> &[MapMarker] {
        if self.are_markers_visible {
            &self.markers
        } else {
            &[]
        }
    }

    pub fn is_empty(&self) -> bool {
        self.visible_clouds().next().is_none() && self.visible_markers().is_empty()
    }

    pub fn show_all(&mut self) {
        self.follows = true;
        let cloud = extent(self.visible_clouds());
        let markers = self.visible_markers();
        let markers = (!markers.is_empty())
            .then(|| Extent::new(markers.iter().map(|marker| &marker.position)));
        let all = match (cloud, markers) {
            (Some(cloud), Some(markers)) => Some(cloud.including(&markers)),
            (cloud, markers) => cloud.or(markers),
        };
        if let Some(area) = all.filter(|area| area.radius > 0.0) {
            self.camera.show(area.center, area.radius);
        }
    }

    pub fn view(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        mouse: Mouse,
        guides: Guides,
        is_scanning: bool,
    ) -> egui::Response {
        let markers = self.visible_markers().iter();
        let scene = Scene {
            place: Place::Main,
            clouds: self.visible_clouds().collect(),
            markers: markers.map(|m| marker_dot(m, is_scanning)).collect(),
            placement: Isometry3::identity(),
            guides,
            mouse,
        };
        let mut camera = self.camera;
        let response = scene.show(ui, area, &mut camera);
        self.follows &= self.camera == camera;
        self.camera = camera;
        if wants_everything(&response) {
            self.show_all();
        }
        response
    }

    pub fn len(&self) -> Option<usize> {
        let counts = self.parts().map(|part| part.cloud.len());
        counts.reduce(|all, count| all + count)
    }
}

/// All of them together.
fn extent<'a>(parts: impl Iterator<Item = &'a Shown>) -> Option<Extent> {
    let extents = parts.map(|part| part.drawing.extent);
    extents.reduce(|all, part| all.including(&part))
}

/// Keeps the look of the cloud that it replaces.
fn replacing(
    before: Option<Shown>,
    uploader: &Uploader,
    drawing: Drawing,
) -> Result<Shown, TooManyPoints> {
    let look = before.map(|shown| shown.look);
    let look = look.unwrap_or_else(|| CloudLook::new(Shown::usual_coloring(drawing.has_colors)));
    Shown::new(uploader, drawing, look)
}

/// While paused or finished, the scanner sees nothing.
fn marker_dot(marker: &MapMarker, is_scanning: bool) -> MarkerDot {
    let is_green = marker.is_in_view && is_scanning;
    let color = if is_green { IN_VIEW } else { OUT_OF_VIEW };
    let [red, green, blue, _] = color.to_normalized_gamma_f32();
    MarkerDot {
        position: marker.position.into(),
        color: [red, green, blue],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_markers_seen_during_a_scan_are_green() {
        let color = |is_in_view, is_scanning| {
            let position = Point3::origin();
            let marker = MapMarker {
                position,
                is_in_view,
            };
            marker_dot(&marker, is_scanning).color
        };
        let gray = color(false, true);
        assert_ne!(color(true, true), gray);
        assert_eq!(color(true, false), gray, "a pause turns the camera off");
    }
}
