//! The window: lists of scans and recordings beside the 3D view.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{self, Color32, PointerButton, RichText, Sense, Ui};
use eframe::egui_wgpu::{self, RenderState, depth_format_from_bits};
use fusion::{CloudPoint, Extent};
use nalgebra::{Point3, Vector2};
use scanning::Progress;

use crate::DEPTH_BITS;
use crate::camera::{Camera, Side};
use crate::cloud_view::{Cloud, Picture, TooManyPoints, Uploader};
use crate::library::{self, Entry, Kind};
use crate::loading::{self, Message};

const BACKGROUND: Color32 = Color32::from_rgb(24, 26, 31);
const WARNING: Color32 = Color32::from_rgb(255, 170, 80);
/// Millimetres.
const DOT_SIZES: std::ops::RangeInclusive<f32> = 0.05..=2.0;
/// Close to the space between laser points at a normal distance.
const DOT_SIZE: f32 = 0.25;

pub struct Viewer {
    scans: Vec<Entry>,
    recordings: Vec<Entry>,
    /// The scan or recording on screen.
    path: Option<PathBuf>,
    /// News while something is loading or playing.
    messages: Option<Receiver<Message>>,
    shown: Option<Shown>,
    /// Only for recordings.
    progress: Option<Progress>,
    problem: Option<String>,
    camera: Camera,
    /// Keeps a growing cloud in view, until the user moves the camera.
    follows: bool,
    dot_size: f32,
    uploader: Uploader,
    graphics_card: String,
}

struct Shown {
    cloud: Cloud,
    extent: Extent,
}

impl Viewer {
    pub fn new(
        context: &eframe::CreationContext<'_>,
        file: Option<PathBuf>,
    ) -> Result<Self, &'static str> {
        let render: &RenderState = context
            .wgpu_render_state
            .as_ref()
            .ok_or("the graphics card is not available")?;
        let depth_format =
            depth_format_from_bits(DEPTH_BITS, 0).ok_or("the depth setting is not supported")?;
        context.egui_ctx.set_theme(egui::Theme::Dark);
        let mut viewer = Self {
            scans: Vec::new(),
            recordings: Vec::new(),
            path: None,
            messages: None,
            shown: None,
            progress: None,
            problem: None,
            camera: Camera::around(Point3::origin(), 50.0),
            follows: true,
            dot_size: DOT_SIZE,
            uploader: Uploader::new(render, depth_format),
            graphics_card: render.adapter.get_info().name,
        };
        viewer.refresh();
        if let Some(file) = file {
            viewer.open(file, &context.egui_ctx);
        }
        Ok(viewer)
    }

    fn refresh(&mut self) {
        for (kind, entries) in [
            (Kind::Scan, &mut self.scans),
            (Kind::Recording, &mut self.recordings),
        ] {
            let Some(folder) = library::find_folder(kind) else {
                continue;
            };
            match library::list(&folder, kind) {
                Ok(found) => *entries = found,
                Err(error) => {
                    self.problem = Some(format!("Could not list {}: {error}", folder.display()));
                }
            }
        }
    }

    /// Opens a scan or plays a recording. This ends anything still running.
    fn open(&mut self, path: PathBuf, context: &egui::Context) {
        self.messages = Some(loading::start(path.clone(), context.clone()));
        self.path = Some(path);
        self.shown = None;
        self.progress = None;
        self.problem = None;
        self.follows = true;
        self.camera.look_from(Side::Corner);
    }

    fn receive(&mut self) {
        while let Some(messages) = &self.messages {
            let message = match messages.try_recv() {
                Ok(message) => message,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    Message::Failed("the calculations stopped early".to_owned())
                }
            };
            if !matches!(message, Message::Growing(_)) {
                self.messages = None;
            }
            let result = match message {
                Message::Growing(update) => {
                    self.progress = Some(update.progress);
                    self.show(&update.points, update.extent, update.is_new_cloud)
                }
                Message::Complete { points, extent } => self.complete(&points, extent),
                Message::Failed(problem) => {
                    self.problem = Some(problem);
                    Ok(())
                }
            };
            if let Err(error) = result {
                self.messages = None;
                self.problem = Some(error.to_string());
            }
        }
    }

    fn show(
        &mut self,
        points: &[CloudPoint],
        extent: Extent,
        is_new_cloud: bool,
    ) -> Result<(), TooManyPoints> {
        match &mut self.shown {
            Some(shown) if !is_new_cloud => {
                self.uploader.append(&mut shown.cloud, points)?;
                shown.extent = extent;
            }
            _ => {
                let cloud = self.uploader.upload(points)?;
                self.shown = Some(Shown { cloud, extent });
            }
        }
        if self.follows && extent.radius > 0.0 {
            self.camera.show(extent.center, extent.radius);
        }
        Ok(())
    }

    /// The finished cloud may be placed a little differently than its preview.
    /// If the user chose a view, it moves along.
    fn complete(&mut self, points: &[CloudPoint], extent: Extent) -> Result<(), TooManyPoints> {
        if let Some(shown) = &self.shown {
            self.camera.follow(extent.center - shown.extent.center);
        }
        self.show(points, extent, true)
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        if ui.button("Refresh lists").clicked() {
            self.refresh();
        }
        let height = ui.available_height() * 0.3;
        let mut chosen = None;
        for (title, entries) in [
            ("Scans", &self.scans),
            ("Play a recording", &self.recordings),
        ] {
            ui.add_space(6.0);
            ui.heading(title);
            if entries.is_empty() {
                ui.label("Nothing found");
            }
            egui::ScrollArea::vertical()
                .id_salt(title)
                .max_height(height)
                .show(ui, |ui| {
                    for entry in entries {
                        let is_open = self.path.as_ref() == Some(&entry.path);
                        if ui.selectable_label(is_open, &entry.name).clicked() {
                            chosen = Some(entry.path.clone());
                        }
                    }
                });
        }
        if let Some(path) = chosen {
            self.open(path, ui.ctx());
        }

        ui.separator();
        ui.label("View from");
        ui.horizontal(|ui| {
            for side in Side::ALL {
                if ui.button(side.name()).clicked() {
                    self.camera.look_from(side);
                }
            }
        });
        if ui.button("Show everything").clicked() {
            self.show_all();
        }
        ui.add_space(6.0);
        ui.label("Point size");
        ui.add(
            egui::Slider::new(&mut self.dot_size, DOT_SIZES)
                .logarithmic(true)
                .suffix(" mm"),
        );

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(&self.graphics_card).weak().small());
            ui.label(RichText::new("Scroll: zoom").weak());
            ui.label(RichText::new("Right button: move").weak());
            ui.label(RichText::new("Left button: turn").weak());
        });
    }

    fn show_all(&mut self) {
        self.follows = true;
        if let Some(shown) = &self.shown {
            self.camera.show(shown.extent.center, shown.extent.radius);
        }
    }

    fn view(&mut self, ui: &mut Ui) {
        let (area, mouse) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        ui.painter().rect_filled(area, 0.0, BACKGROUND);
        let before = self.camera;
        move_camera(&mut self.camera, ui, &mouse);
        self.follows &= self.camera == before;
        if mouse.double_clicked() {
            self.show_all();
        }
        if let Some(shown) = self.shown.as_ref().filter(|s| !s.cloud.is_empty()) {
            self.draw(ui, area, shown);
        } else {
            let font = egui::FontId::proportional(18.0);
            let center = egui::Align2::CENTER_CENTER;
            let text = self.empty_text();
            ui.painter()
                .text(area.center(), center, text, font, Color32::LIGHT_GRAY);
        }
        self.draw_status(ui, area);
    }

    fn empty_text(&self) -> &str {
        if self.problem.is_some() {
            ""
        } else if self.messages.is_some() && self.progress.is_some() {
            "Waiting for the first points..."
        } else if self.messages.is_some() {
            "Loading..."
        } else if self.path.is_some() {
            "There are no points to show"
        } else {
            "Choose a scan or recording on the left, or drop one here"
        }
    }

    fn draw(&self, ui: &Ui, area: egui::Rect, shown: &Shown) {
        let size = area.size() * ui.ctx().pixels_per_point();
        let picture = Picture {
            matrix: self.camera.matrix(size.x / size.y),
            size: size.into(),
            heights: shown.extent.heights,
            dot_size: self.dot_size * self.camera.magnification() * size.y,
            cloud: shown.cloud.clone(),
        };
        let callback = egui_wgpu::Callback::new_paint_callback(area, picture);
        ui.painter().add(callback);
    }

    fn draw_status(&self, ui: &Ui, area: egui::Rect) {
        let mut lines = Vec::new();
        if let Some(problem) = &self.problem {
            lines.push((problem.clone(), WARNING));
        }
        if let Some(shown) = &self.shown {
            let count = with_spaces(shown.cloud.len());
            lines.push((format!("{count} points"), Color32::LIGHT_GRAY));
        }
        if let Some(progress) = &self.progress {
            lines.extend(progress_lines(progress, self.messages.is_some()));
        }
        let mut place = area.left_top() + egui::vec2(12.0, 10.0);
        for (text, color) in lines {
            let font = egui::FontId::proportional(14.0);
            let align = egui::Align2::LEFT_TOP;
            let drawn = ui.painter().text(place, align, text, font, color);
            place.y = drawn.bottom() + 4.0;
        }
    }
}

impl eframe::App for Viewer {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.receive();
        let dropped = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(path, ui.ctx());
        }
        egui::Panel::left("files")
            .default_size(230.0)
            .show(ui, |ui| self.side_panel(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.view(ui));
    }
}

fn progress_lines(progress: &Progress, is_playing: bool) -> Vec<(String, Color32)> {
    let state = if is_playing { "Playing" } else { "Finished" };
    let (tracked, frames) = (with_spaces(progress.tracked), with_spaces(progress.frames));
    let text = format!("{state}: position known in {tracked} of {frames} frames");
    let mut lines = vec![(text, Color32::LIGHT_GRAY)];
    if progress.dropped > 0 {
        let dropped = with_spaces(progress.dropped);
        lines.push((format!("{dropped} frames skipped: too slow"), WARNING));
    }
    if is_playing && progress.is_lost {
        lines.push(("Not enough markers in view".to_owned(), WARNING));
    }
    lines
}

fn move_camera(camera: &mut Camera, ui: &Ui, mouse: &egui::Response) {
    let moved = mouse.drag_delta();
    let moved = Vector2::new(moved.x, moved.y);
    if mouse.dragged_by(PointerButton::Primary) {
        camera.turn(moved);
    } else if mouse.dragged_by(PointerButton::Secondary) || mouse.dragged_by(PointerButton::Middle)
    {
        camera.shift(moved, mouse.rect.height());
    }
    if mouse.hovered() {
        camera.zoom(ui.input(|i| i.smooth_scroll_delta().y));
    }
}

/// Writes 1234567 as "1 234 567".
fn with_spaces(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(' ');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: Point3<f32> = Point3::new(1.0, 2.0, 3.0);

    /// Runs the mouse events, one per picture, on a view of 800 x 600.
    fn camera_after(events: Vec<egui::Event>) -> Camera {
        let context = egui::Context::default();
        let mut camera = Camera::around(CENTER, 30.0);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        // Later pictures without events let smooth scrolling finish.
        let pictures = events.into_iter().map(|e| vec![e]);
        for events in pictures.chain(std::iter::repeat_n(Vec::new(), 60)) {
            let input = egui::RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let mouse = ui.interact(area, ui.scope_id().with("view"), Sense::click_and_drag());
                move_camera(&mut camera, ui, &mouse);
            });
            // Nothing is drawn here, so the font images have nowhere to go.
            output.textures_delta.clear();
        }
        camera
    }

    fn drag(button: PointerButton) -> Vec<egui::Event> {
        let press = |x, y, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut events = vec![
            egui::Event::PointerMoved(egui::pos2(400.0, 300.0)),
            press(400.0, 300.0, true),
        ];
        let steps = (1..=10).map(|i| i as f32);
        events.extend(
            steps.map(|i| egui::Event::PointerMoved(egui::pos2(400.0 - 10.0 * i, 300.0 + 6.0 * i))),
        );
        events.push(press(300.0, 360.0, false));
        // Moving on without a button changes nothing.
        events.push(egui::Event::PointerMoved(egui::pos2(700.0, 100.0)));
        events
    }

    #[test]
    fn the_right_button_moves_the_object_with_the_mouse() {
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            let camera = camera_after(drag(button));
            let center = camera.matrix(800.0 / 600.0) * CENTER.to_homogeneous();
            let x = (center.x / center.w + 1.0) * 400.0;
            let y = (1.0 - center.y / center.w) * 300.0;
            assert!(
                (x - 300.0).abs() < 0.5 && (y - 360.0).abs() < 0.5,
                "{x} {y}"
            );
        }
    }

    #[test]
    fn the_left_button_turns_like_a_held_object() {
        let mut expected = Camera::around(CENTER, 30.0);
        expected.turn(Vector2::new(-100.0, 60.0));
        let difference =
            camera_after(drag(PointerButton::Primary)).matrix(1.0) - expected.matrix(1.0);
        assert!(difference.abs().max() < 0.01, "{difference}");
    }

    #[test]
    fn scrolling_up_zooms_in() {
        let scroll = |y| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        let size = |events| {
            let edge = CENTER + nalgebra::Vector3::z() * 5.0;
            let p = camera_after(events).matrix(1.0) * edge.to_homogeneous();
            p.y / p.w
        };
        let over = || egui::Event::PointerMoved(egui::pos2(400.0, 300.0));
        let still = size(vec![over()]);
        assert!(size(vec![over(), scroll(3.0)]) > still);
        assert!(size(vec![over(), scroll(-3.0)]) < still);
    }

    #[test]
    fn long_numbers_are_grouped() {
        assert_eq!(with_spaces(0), "0");
        assert_eq!(with_spaces(999), "999");
        assert_eq!(with_spaces(203_848), "203 848");
        assert_eq!(with_spaces(1_234_567), "1 234 567");
    }
}
