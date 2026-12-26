//! The new or opened scan in the 3D view, with its markers.

use eframe::egui::{self, Color32, Rect, Ui};
use fusion::{Cloud, CloudPoint, ColoredPoint, Extent};
use nalgebra::{Isometry3, Point3};
use scanning::{MapMarker, ShotUpdate, Update};

use crate::camera::{Camera, Side};
use crate::cloud_look::CloudLook;
use crate::cloud_view::{Dot, MarkerDot, Place, TooManyPoints, Uploader};
use crate::live_shade::LiveShade;
use crate::mouse::Mouse;
use crate::preparing::Preparing;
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
    /// Looks from where the scanner is, or from beside it (story U-12).
    Scanner,
}

/// The stops of a turn in HD so far, and whether they begin another turn.
struct Stops {
    points: Vec<ColoredPoint>,
    is_new_turn: bool,
}

pub struct ScanScene {
    /// The laser points of a running scan, or a finished cloud.
    shown: Option<Shown>,
    /// For the laser points.
    shade: LiveShade,
    /// Get their shade before they are shown.
    stops: Preparing<Stops, (Drawing, bool)>,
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
    /// Where the user moved the view, seen from the scanner.
    beside_scanner: Isometry3<f64>,
}

impl ScanScene {
    pub fn new(context: egui::Context) -> Self {
        Self {
            shown: None,
            shade: LiveShade::new(context.clone()),
            stops: Preparing::new(context, prepare_stops),
            turns: Vec::new(),
            is_new_turn: true,
            markers: Vec::new(),
            is_cloud_visible: true,
            is_folder_visible: true,
            are_markers_visible: true,
            camera: Camera::around(Point3::origin(), 50.0),
            following: Following::Scanner,
            scanner: None,
            beside_scanner: Isometry3::identity(),
        }
    }

    /// Makes room for something new.
    pub fn clear(&mut self) {
        self.shown = None;
        self.shade.forget();
        self.stops.forget();
        self.turns.clear();
        self.is_new_turn = true;
        self.markers.clear();
        self.is_cloud_visible = true;
        self.is_folder_visible = true;
        self.scanner = None;
        self.beside_scanner = Isometry3::identity();
        if self.following == Following::Nothing {
            self.following = Following::Object;
        }
        self.camera.look_from(Side::Corner);
    }

    pub fn follows_scanner(&self) -> bool {
        self.following == Following::Scanner
    }

    /// Switched off, the view stays where it is. Switched on, it is exactly the
    /// scanner's.
    pub fn toggle_scanner_view(&mut self) {
        self.following = if self.follows_scanner() {
            self.camera.stop_following();
            Following::Nothing
        } else {
            self.beside_scanner = Isometry3::identity();
            Following::Scanner
        };
    }

    /// Call it after the user moved the view. Beside the scanner it goes on
    /// following from there.
    pub fn camera_moved(&mut self, before: &Camera) {
        if self.camera == *before {
            return;
        }
        if !self.follows_scanner() {
            self.following = Following::Nothing;
        } else if self.camera.is_following() {
            self.beside_scanner *= self.camera.moved_since(before);
        } else {
            // A side was chosen.
            self.leave_scanner_view();
        }
    }

    /// A side was chosen. The growing cloud then stays in view from there.
    /// Between scans, the choice to follow the scanner is for the next one.
    pub fn leave_scanner_view(&mut self) {
        if self.follows_scanner() && self.scanner.is_some() {
            self.following = Following::Object;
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
                self.shade.forget();
                let drawing = Drawing {
                    dots,
                    extent: update.extent,
                    has_colors: false,
                };
                self.shown = Some(replacing(self.shown.take(), uploader, drawing)?);
            }
        }
        self.shade.add(&update.points);
        self.keep_in_view();
        Ok(())
    }

    /// The stops from now on don't replace those of the turn before.
    pub fn begin_turn(&mut self) {
        self.is_new_turn = true;
    }

    /// Shows the stops of a turn in HD so far, with their colours, beside the
    /// other parts of the scan. The points follow a moment later, with
    /// [`Self::show_prepared`].
    pub fn show_stops(&mut self, update: ShotUpdate) {
        self.markers = update.markers;
        self.scanner = update.scanner.or(self.scanner);
        self.stops.add(Stops {
            points: update.points,
            is_new_turn: std::mem::take(&mut self.is_new_turn),
        });
        self.keep_in_view();
    }

    /// Shows what was worked out on other threads. Call it for every picture.
    pub fn show_prepared(&mut self, uploader: &Uploader) -> Result<(), TooManyPoints> {
        if let (Some(normals), Some(shown)) = (self.shade.next(), &mut self.shown) {
            shown.shade(uploader, &normals);
        }
        while let Some(ready) = self.stops.next() {
            let (drawing, is_new_turn) = match ready {
                Ok(ready) => ready,
                Err(error) => {
                    // The next stop brings all points again.
                    tracing::warn!(%error, "a stop in HD is not shown");
                    break;
                }
            };
            let before = if is_new_turn { None } else { self.turns.pop() };
            self.turns.push(replacing(before, uploader, drawing)?);
            self.keep_in_view();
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
        self.shade.forget();
        self.stops.forget();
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

    /// What the user asks for. A growing cloud then stays in view, and a view beside
    /// the scanner goes back to it.
    pub fn show_all(&mut self) {
        if self.follows_scanner() {
            self.beside_scanner = Isometry3::identity();
            if self.scanner.is_some() {
                return;
            }
        } else {
            self.following = Following::Object;
        }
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
        let before = self.camera;
        let mut camera = before;
        let response = scene.show(ui, area, &mut camera);
        self.camera = camera;
        self.camera_moved(&before);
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
        let place = scanner.cast() * self.beside_scanner;
        if !self.camera.approach(&place, object, share) {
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

fn prepare_stops(stops: Stops) -> (Drawing, bool) {
    let point = |p: &ColoredPoint| CloudPoint {
        position: p.position,
        frame: 0,
        distance: 0.0,
        to_scanner: p.to_scanner,
    };
    let cloud = Cloud {
        points: stops.points.iter().map(point).collect(),
        colors: Some(stops.points.iter().map(|p| p.color).collect()),
        markers: Vec::new(),
    };
    (Drawing::new(&cloud, 0.0), stops.is_new_turn)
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
    use nalgebra::{UnitQuaternion, Vector2, Vector3};

    use super::*;

    /// Looks at the origin from this side, 300 mm away.
    fn scanner_at(side: [f32; 3]) -> Isometry3<f32> {
        let side = Vector3::from(side).normalize();
        let turn = UnitQuaternion::face_towards(&-side, &-Vector3::z());
        Isometry3::from_parts((side * 300.0).into(), turn)
    }

    fn arrive(scene: &mut ScanScene, scanner: Isometry3<f32>) {
        scene.scanner = Some(scanner);
        let place = scanner.cast() * scene.beside_scanner;
        scene.camera.approach(&place, Some(Point3::origin()), 1.0);
    }

    #[test]
    fn a_moved_view_goes_on_following_from_beside_the_scanner() {
        let mut scene = ScanScene::new(egui::Context::default());
        arrive(&mut scene, scanner_at([1.0, 0.0, 0.5]));
        let exact = scene.camera;
        let before = scene.camera;
        scene.camera.zoom(100.0);
        scene.camera.turn(Vector2::new(30.0, 10.0));
        scene.camera.shift(Vector2::new(20.0, 0.0), 600.0);
        scene.camera_moved(&before);
        assert!(scene.follows_scanner());
        let moved = scene.camera.moved_since(&exact);
        assert!(moved.translation.vector.norm() > 50.0);

        // It stays there without the mouse, and moves along with the scanner.
        for side in [[1.0, 0.0, 0.5], [0.3, -1.0, 0.8], [0.0, 1.0, 0.1]] {
            let scanner = scanner_at(side);
            arrive(&mut scene, scanner);
            let mut own = exact;
            own.approach(&scanner.cast(), Some(Point3::origin()), 1.0);
            let difference = moved.inverse() * scene.camera.moved_since(&own);
            assert!(difference.translation.vector.norm() < 0.01);
            assert!(difference.rotation.angle() < 1e-3);
        }
        // Fit goes back to what the scanner itself sees.
        scene.show_all();
        assert!(scene.follows_scanner());
        assert_eq!(scene.beside_scanner, Isometry3::identity());
    }

    #[test]
    fn only_the_button_and_a_chosen_side_end_following() {
        let mut scene = ScanScene::new(egui::Context::default());
        let before = scene.camera;
        scene.camera.zoom(10.0);
        scene.camera_moved(&before);
        scene.show_all();
        assert!(scene.follows_scanner(), "it is for the next scan");
        assert_eq!(scene.beside_scanner, Isometry3::identity());

        arrive(&mut scene, scanner_at([1.0, 0.0, 0.5]));
        let before = scene.camera;
        scene.camera.look_along(Vector3::z());
        scene.camera_moved(&before);
        assert_eq!(scene.following, Following::Object);
        let before = scene.camera;
        scene.camera.zoom(10.0);
        scene.camera_moved(&before);
        assert_eq!(scene.following, Following::Nothing);

        scene.toggle_scanner_view();
        arrive(&mut scene, scanner_at([1.0, 0.0, 0.5]));
        let shown = scene.camera;
        scene.toggle_scanner_view();
        assert_eq!(scene.following, Following::Nothing);
        assert_eq!(scene.camera.matrix(1.0), shown.matrix(1.0));
        scene.clear();
        assert_eq!(scene.following, Following::Object, "a new scan is in view");
        scene.toggle_scanner_view();
        scene.clear();
        assert!(scene.follows_scanner(), "the choice stays");
    }

    #[test]
    fn stops_in_hd_have_their_colors_and_the_shade_of_the_surface() {
        let point = |i: u16| ColoredPoint {
            position: Point3::new(f32::from(i % 30) * 0.2, f32::from(i / 30) * 0.2, 0.0),
            color: [10, 20, 30],
            to_scanner: Vector3::new(0.6, 0.0, 0.8),
        };
        let points: Vec<_> = (0..900).map(point).collect();
        let (drawing, is_new_turn) = prepare_stops(Stops {
            points: points.clone(),
            is_new_turn: true,
        });
        assert!(drawing.has_colors && is_new_turn);
        let expected = points.iter().map(|p| {
            // Not the direction to the scanner.
            Dot::new(p.position.into(), p.color, Vector3::z())
        });
        let expected: Vec<_> = expected.collect();
        let bytes = bytemuck::cast_slice::<Dot, u8>;
        assert!(bytes(&drawing.dots) == bytes(&expected));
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
