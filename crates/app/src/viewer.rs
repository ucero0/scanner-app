//! The window: a list of saved scans beside the 3D view.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use eframe::egui::{self, Color32, PointerButton, RichText, Sense, Ui};
use eframe::egui_wgpu::{self, RenderState, depth_format_from_bits};
use nalgebra::{Point3, Vector2};

use crate::DEPTH_BITS;
use crate::camera::{Camera, Side};
use crate::cloud_view::{Cloud, Picture, install, max_points};
use crate::library::{self, SavedScan};

const BACKGROUND: Color32 = Color32::from_rgb(24, 26, 31);
/// Millimetres.
const DOT_SIZES: std::ops::RangeInclusive<f32> = 0.05..=2.0;
/// Close to the space between laser points at a normal distance.
const DOT_SIZE: f32 = 0.25;

pub struct Viewer {
    folder: Option<PathBuf>,
    scans: Vec<SavedScan>,
    state: State,
    camera: Camera,
    dot_size: f32,
    graphics_card: String,
    max_points: usize,
}

enum State {
    Empty,
    Loading {
        path: PathBuf,
        result: Receiver<Result<Cloud, String>>,
    },
    Open {
        path: PathBuf,
        cloud: Arc<Cloud>,
    },
    Failed(String),
}

impl State {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Loading { path, .. } | Self::Open { path, .. } => Some(path),
            Self::Empty | Self::Failed(_) => None,
        }
    }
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
        install(render, depth_format);
        context.egui_ctx.set_theme(egui::Theme::Dark);
        let mut viewer = Self {
            folder: library::find_folder(),
            scans: Vec::new(),
            state: State::Empty,
            camera: Camera::around(Point3::origin(), 50.0),
            dot_size: DOT_SIZE,
            graphics_card: render.adapter.get_info().name,
            max_points: max_points(render),
        };
        viewer.refresh();
        if let Some(file) = file {
            viewer.open(file, &context.egui_ctx);
        }
        Ok(viewer)
    }

    fn refresh(&mut self) {
        let Some(folder) = &self.folder else {
            return;
        };
        match library::list(folder) {
            Ok(scans) => self.scans = scans,
            Err(error) => self.state = State::Failed(format!("Could not list scans: {error}")),
        }
    }

    /// Loads on another thread, so that the window never freezes.
    fn open(&mut self, path: PathBuf, context: &egui::Context) {
        let (sender, result) = channel();
        let (file, context, max_points) = (path.clone(), context.clone(), self.max_points);
        thread::spawn(move || {
            // Nobody listens any more if another file was opened meanwhile.
            _ = sender.send(load(&file, max_points));
            context.request_repaint();
        });
        self.state = State::Loading { path, result };
    }

    fn finish_loading(&mut self) {
        let State::Loading { path, result } = &mut self.state else {
            return;
        };
        self.state = match result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => State::Failed("Loading stopped early".into()),
            Ok(Err(message)) => State::Failed(message),
            Ok(Ok(cloud)) => {
                self.camera = Camera::around(cloud.center, cloud.radius);
                State::Open {
                    path: std::mem::take(path),
                    cloud: Arc::new(cloud),
                }
            }
        };
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.heading("Scans");
            if ui.button("Refresh").clicked() {
                self.refresh();
            }
        });
        if self.scans.is_empty() {
            ui.label("No saved scans found. Drop a PLY file on this window to open it.");
        }
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() * 0.6)
            .show(ui, |ui| {
                for scan in &self.scans {
                    let is_open = self.state.path() == Some(&scan.path);
                    if ui.selectable_label(is_open, &scan.name).clicked() {
                        chosen = Some(scan.path.clone());
                    }
                }
            });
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
        if let State::Open { cloud, .. } = &self.state {
            self.camera = Camera::around(cloud.center, cloud.radius);
        }
    }

    fn view(&mut self, ui: &mut Ui) {
        let (area, mouse) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        ui.painter().rect_filled(area, 0.0, BACKGROUND);
        let message = match &self.state {
            State::Empty => "Choose a scan on the left, or drop a PLY file here".to_owned(),
            State::Loading { .. } => "Loading...".to_owned(),
            State::Failed(message) => message.clone(),
            State::Open { cloud, .. } if cloud.len() == 0 => "This file has no points".to_owned(),
            State::Open { cloud, .. } => {
                let cloud = cloud.clone();
                move_camera(&mut self.camera, ui, &mouse);
                if mouse.double_clicked() {
                    self.show_all();
                }
                self.draw(ui, area, cloud);
                return;
            }
        };
        let font = egui::FontId::proportional(18.0);
        let center = egui::Align2::CENTER_CENTER;
        ui.painter()
            .text(area.center(), center, message, font, Color32::LIGHT_GRAY);
    }

    fn draw(&self, ui: &Ui, area: egui::Rect, cloud: Arc<Cloud>) {
        let size = area.size() * ui.ctx().pixels_per_point();
        let label = format!("{} points", with_spaces(cloud.len()));
        let picture = Picture {
            matrix: self.camera.matrix(size.x / size.y),
            size: size.into(),
            dot_size: self.dot_size * self.camera.magnification() * size.y,
            cloud,
        };
        let callback = egui_wgpu::Callback::new_paint_callback(area, picture);
        ui.painter().add(callback);
        let font = egui::FontId::proportional(14.0);
        let corner = area.left_top() + egui::vec2(12.0, 10.0);
        let align = egui::Align2::LEFT_TOP;
        ui.painter()
            .text(corner, align, label, font, Color32::LIGHT_GRAY);
    }
}

impl eframe::App for Viewer {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.finish_loading();
        let dropped = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(path, ui.ctx());
        }
        egui::Panel::left("scans")
            .default_size(230.0)
            .show(ui, |ui| self.side_panel(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.view(ui));
    }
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

fn load(path: &Path, max_points: usize) -> Result<Cloud, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let points = fusion::read_ply(path).map_err(|e| format!("Could not open {name}: {e}"))?;
    if points.len() > max_points {
        return Err(format!(
            "{name} has more points than the graphics card accepts"
        ));
    }
    Ok(Cloud::new(&points))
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
