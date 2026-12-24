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

/// Seconds in which the view does about two thirds of the way to the scanner. This
/// hides the small jumps between frames.
const GLIDE_SECONDS: f32 = 0.15;
/// After a rest, the first picture must not take the whole way at once.
const LONGEST_PICTURE: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Following {
    /// The user moved the view, and it stays there.
    Nothing,
    /// Keeps the growing cloud in view.
    Object,
    /// Looks from where the scanner is (story U-12).
    Scanner,
}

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
    following: Following,
    /// The last known place of the scanner in the running scan.
    scanner: Option<Isometry3<f32>>,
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
            following: Following::Scanner,
            scanner: None,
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
        self.scanner = None;
        if self.following == Following::Nothing {
            self.following = Following::Object;
        }
        self.camera.look_from(Side::Corner);
    }

    pub fn follows_scanner(&self) -> bool {
        self.following == Following::Scanner
    }

    /// Switched off, the view stays where it is.
    pub fn toggle_scanner_view(&mut self) {
        self.following = if self.follows_scanner() {
            Following::Nothing
        } else {
            Following::Scanner
        };
    }

    /// The user moved the view. Between scans this leaves the choice to follow the
    /// scanner for the next one.
    pub fn let_go(&mut self) {
        self.follow_instead(Following::Nothing);
    }

    /// A side was chosen. The growing cloud then stays in view from there.
    pub fn leave_scanner_view(&mut self) {
        if self.follows_scanner() {
            self.follow_instead(Following::Object);
        }
    }

    fn follow_instead(&mut self, other: Following) {
        if !self.follows_scanner() || self.scanner.is_some() {
            self.following = other;
        }
    }

    /// Adds the newest points of a running scan.
    pub fn grow(&mut self, uploader: &Uploader, update: Update) -> Result<(), TooManyPoints> {
        let dots: Vec<_> = update.points.iter().map(Dot::from).collect();
        self.markers = update.markers;
        self.scanner = update.scanner.or(self.scanner);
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
        self.keep_in_view();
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
        self.scanner = update.scanner.or(self.scanner);
        let before = if std::mem::take(&mut self.is_new_turn) {
            None
        } else {
            self.turns.pop()
        };
        self.turns.push(replacing(before, uploader, drawing)?);
        self.keep_in_view();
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
        self.scanner = None;
        if self.following != Following::Nothing {
            self.camera.level();
            self.fit();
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

    /// What the user asks for. A growing cloud then stays in view.
    pub fn show_all(&mut self) {
        self.follow_instead(Following::Object);
        self.fit();
    }

    /// Call it when something else became visible.
    pub fn keep_in_view(&mut self) {
        if self.following == Following::Object {
            self.fit();
        }
    }

    fn fit(&mut self) {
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
        self.glide_to_scanner(ui);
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
        if self.camera != camera {
            self.let_go();
        }
        self.camera = camera;
        if wants_everything(&response) {
            self.show_all();
        }
        response
    }

    fn glide_to_scanner(&mut self, ui: &Ui) {
        let (true, Some(scanner)) = (self.follows_scanner(), self.scanner) else {
            return;
        };
        let object = extent(self.visible_clouds()).map(|extent| extent.center);
        let seconds = ui.input(|i| i.stable_dt).min(LONGEST_PICTURE);
        let share = 1.0 - (-seconds / GLIDE_SECONDS).exp();
        if !self.camera.approach(&scanner, object, share) {
            ui.ctx().request_repaint();
        }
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
    fn moving_the_view_ends_following_only_during_a_scan() {
        let mut scene = ScanScene::new();
        scene.let_go();
        scene.show_all();
        assert!(scene.follows_scanner(), "it is for the next scan");
        scene.scanner = Some(Isometry3::identity());
        scene.let_go();
        assert_eq!(scene.following, Following::Nothing);
        scene.toggle_scanner_view();
        assert!(scene.follows_scanner());
        scene.show_all();
        assert_eq!(scene.following, Following::Object);
        scene.let_go();
        scene.clear();
        assert_eq!(scene.following, Following::Object, "a new scan is in view");
        scene.toggle_scanner_view();
        scene.clear();
        assert!(scene.follows_scanner(), "the choice stays");
    }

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
