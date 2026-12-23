//! The window: lists of scans and recordings beside the 3D view.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use device::{LaserPattern, Surface};
use eframe::egui::{self, Color32, PointerButton, RichText, Sense, Ui};
use eframe::egui_wgpu::{self, RenderState, depth_format_from_bits};
use fusion::{CloudPoint, Extent};
use nalgebra::{Point3, Vector2};
use scanning::{DistanceRange, FrameRate, MapMarker, Progress};

use crate::DEPTH_BITS;
use crate::buttons::{Button, Remote};
use crate::camera::{Camera, Side};
use crate::camera_panel::CameraPanel;
use crate::cloud_view::{Cloud, Dot, MarkerDot, Paint, Picture, Place, TooManyPoints, Uploader};
use crate::controller::{BRIGHTEST, Controller, Phase, Reaction};
use crate::distance_gauge;
use crate::library::{self, Entry, Kind};
use crate::loading::{Message, Source};
use crate::project_panel::ProjectPanel;
use crate::tracking_warning;
use crate::turntable_panel::TurntablePanel;

pub const BACKGROUND: Color32 = Color32::from_rgb(24, 26, 31);
pub const WARNING: Color32 = Color32::from_rgb(255, 170, 80);
/// Markers that the scanner sees now, and all others.
const IN_VIEW: Color32 = Color32::from_rgb(60, 225, 75);
const OUT_OF_VIEW: Color32 = Color32::from_rgb(150, 155, 165);
/// Diameter in millimetres.
const MARKER_SIZE: f32 = 6.0;
/// Millimetres.
const DOT_SIZES: std::ops::RangeInclusive<f32> = 0.05..=2.0;
/// Close to the space between laser points at a normal distance.
const DOT_SIZE: f32 = 0.25;
/// A few points outside the filter are normal.
const MANY_LEFT_OUT: f64 = 0.05;

pub struct Viewer {
    scans: Vec<Entry>,
    recordings: Vec<Entry>,
    /// The saved scan on screen.
    path: Option<PathBuf>,
    controller: Controller,
    turntable: TurntablePanel,
    project: ProjectPanel,
    /// For the simulated buttons, and later for the scanner's own.
    remote: Remote,
    presses: Receiver<Button>,
    shown: Option<Shown>,
    /// Only for new scans.
    progress: Option<Progress>,
    camera: Camera,
    /// Keeps a growing cloud in view, until the user moves the camera.
    follows: bool,
    dot_size: f32,
    shows_markers: bool,
    camera_panel: CameraPanel,
    shows_cameras: bool,
    tab: Tab,
    /// The 3D view shows the project instead of the scan.
    shows_project: bool,
    uploader: Uploader,
    graphics_card: String,
}

/// The parts of the side panel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Scans,
    Project,
    Turntable,
    Settings,
}

struct Shown {
    cloud: Cloud,
    extent: Extent,
    markers: Vec<MapMarker>,
}

impl Shown {
    /// The part of space to show.
    fn area(&self, with_markers: bool) -> Extent {
        if !with_markers || self.markers.is_empty() {
            return self.extent;
        }
        let markers = Extent::new(self.markers.iter().map(|m| &m.position));
        if self.cloud.is_empty() {
            markers
        } else {
            self.extent.including(&markers)
        }
    }
}

impl Viewer {
    pub fn new(
        context: &eframe::CreationContext<'_>,
        file: Option<PathBuf>,
        problem: Option<anyhow::Error>,
    ) -> Result<Self, &'static str> {
        let render: &RenderState = context
            .wgpu_render_state
            .as_ref()
            .ok_or("the graphics card is not available")?;
        let depth_format =
            depth_format_from_bits(DEPTH_BITS, 0).ok_or("the depth setting is not supported")?;
        context.egui_ctx.set_theme(egui::Theme::Dark);
        let (remote, presses) = Remote::new(context.egui_ctx.clone());
        let mut viewer = Self {
            scans: Vec::new(),
            recordings: Vec::new(),
            path: None,
            controller: Controller::new(context.egui_ctx.clone()),
            turntable: TurntablePanel::new(context.egui_ctx.clone()),
            project: ProjectPanel::new(context.egui_ctx.clone()),
            remote,
            presses,
            shown: None,
            progress: None,
            camera: Camera::around(Point3::origin(), 50.0),
            follows: true,
            dot_size: DOT_SIZE,
            shows_markers: true,
            camera_panel: CameraPanel::default(),
            shows_cameras: true,
            tab: Tab::Scans,
            shows_project: false,
            uploader: Uploader::new(render, depth_format),
            graphics_card: render.adapter.get_info().name,
        };
        viewer.refresh();
        if let Some(problem) = problem {
            viewer.controller.notify(format!("{problem:#}"));
        }
        if let Some(file) = file {
            viewer.open(file);
        }
        Ok(viewer)
    }

    fn refresh(&mut self) {
        let mut projects = Vec::new();
        for (kind, entries) in [
            (Kind::Scan, &mut self.scans),
            (Kind::Recording, &mut self.recordings),
            (Kind::Project, &mut projects),
        ] {
            let Some(folder) = library::find_folder(kind) else {
                continue;
            };
            match library::list(&folder, kind) {
                Ok(found) => *entries = found,
                Err(error) => {
                    let folder = folder.display();
                    let problem = format!("Could not list {folder}: {error}");
                    self.controller.notify(problem);
                }
            }
        }
        self.project.set_projects(projects);
    }

    /// Opens a saved scan, or starts scanning from a recording.
    fn open(&mut self, path: PathBuf) {
        match Kind::of(&path) {
            Some(Kind::Scan) => {
                if self.controller.open(path.clone()) {
                    self.clear();
                    self.path = Some(path);
                }
            }
            Some(Kind::Recording) => {
                self.choose(Source::Recording(path));
                self.start();
            }
            Some(Kind::Project) => {
                self.tab = Tab::Project;
                self.project.open(path);
            }
            None => {
                let problem = "That is neither a PLY file nor a recording or a project";
                self.controller.notify(problem.to_owned());
            }
        }
    }

    fn choose(&mut self, source: Source) {
        if self.controller.choose(source) {
            self.clear();
        }
    }

    fn start(&mut self) {
        if self.controller.start() {
            self.show_new_scan();
        }
    }

    fn show_new_scan(&mut self) {
        // Whoever starts a scan wants to see it, not the project.
        if self.tab == Tab::Project {
            self.tab = Tab::Scans;
        }
        self.shows_project = false;
        self.clear();
        self.turntable.scan_started(self.controller.source());
    }

    fn save(&mut self) {
        match self.controller.save(&library::home(Kind::Scan)) {
            Ok(path) => {
                self.refresh();
                self.project.suggest(path.clone());
                self.path = Some(path);
            }
            Err(error) => self.controller.notify(format!("Could not save: {error:#}")),
        }
    }

    /// Empties the view for something new.
    fn clear(&mut self) {
        self.path = None;
        self.shown = None;
        self.progress = None;
        self.camera_panel.clear();
        self.follows = true;
        self.camera.look_from(Side::Corner);
    }

    fn react_to_buttons(&mut self) {
        while let Ok(button) = self.presses.try_recv() {
            match self.controller.press(button) {
                Reaction::None => {}
                Reaction::Started => self.show_new_scan(),
                Reaction::Zoom(steps) => {
                    self.camera.zoom_step(steps);
                    self.follows = false;
                }
            }
        }
    }

    fn receive(&mut self, context: &egui::Context) {
        // First, because the last message ends the job and its images.
        if let Some(images) = self.controller.take_images() {
            self.camera_panel.show_images(context, images);
        }
        while let Some(message) = self.controller.next_message() {
            let result = match message {
                Message::Growing(update) => {
                    self.progress = Some(update.progress);
                    let is_new = update.is_new_cloud;
                    self.show(&update.points, update.extent, update.markers, is_new)
                }
                Message::Complete {
                    points,
                    extent,
                    markers,
                    ..
                } => {
                    let markers = markers.into_iter().map(|position| MapMarker {
                        position,
                        is_in_view: false,
                    });
                    self.complete(&points, extent, markers.collect())
                }
                Message::Lost(_) | Message::Failed(_) => Ok(()),
            };
            if let Err(error) = result {
                self.controller.stop();
                self.controller.notify(error.to_string());
            }
        }
    }

    fn show(
        &mut self,
        points: &[CloudPoint],
        extent: Extent,
        markers: Vec<MapMarker>,
        is_new_cloud: bool,
    ) -> Result<(), TooManyPoints> {
        let points: Vec<_> = points.iter().map(Dot::from).collect();
        match &mut self.shown {
            Some(shown) if !is_new_cloud => {
                self.uploader.append(&mut shown.cloud, &points)?;
                shown.extent = extent;
                shown.markers = markers;
            }
            _ => {
                let cloud = self.uploader.upload(&points)?;
                self.shown = Some(Shown {
                    cloud,
                    extent,
                    markers,
                });
            }
        }
        if self.follows {
            self.show_all();
        }
        Ok(())
    }

    /// The finished cloud may be placed a little differently than its preview.
    /// If the user chose a view, it moves along.
    fn complete(
        &mut self,
        points: &[CloudPoint],
        extent: Extent,
        markers: Vec<MapMarker>,
    ) -> Result<(), TooManyPoints> {
        if let Some(shown) = &self.shown {
            self.camera.follow(extent.center - shown.extent.center);
        }
        self.show(points, extent, markers, true)
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (tab, name) in [
                (Tab::Scans, "Scans"),
                (Tab::Project, "Project"),
                (Tab::Turntable, "Turntable"),
                (Tab::Settings, "Settings"),
            ] {
                let name = RichText::new(name).size(16.0);
                ui.selectable_value(&mut self.tab, tab, name);
            }
        });
        ui.separator();
        match self.tab {
            Tab::Scans => self.scans_tab(ui),
            Tab::Project => {
                self.shows_project = true;
                self.project.ui(ui, &self.scans);
            }
            Tab::Turntable => self.turntable.ui(ui),
            Tab::Settings => self.settings_tab(ui),
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(&self.graphics_card).weak().small());
            let help = "Mouse: left turns, right moves, wheel zooms";
            ui.label(RichText::new(help).weak().small());
        });
    }

    /// What to open or scan.
    fn scans_tab(&mut self, ui: &mut Ui) {
        self.shows_project = false;
        if ui.button("Refresh lists").clicked() {
            self.refresh();
        }
        let height = ui.available_height() * 0.22;
        let (mut chosen_scan, mut chosen_source) = (None, None);
        // Choosing something else would end a running scan by accident.
        let is_ready = self.controller.phase() == Phase::Ready;
        ui.add_enabled_ui(is_ready, |ui| {
            ui.add_space(6.0);
            ui.heading("Saved scans");
            let is_open = |path: &PathBuf| self.path.as_ref() == Some(path);
            chosen_scan = file_list(ui, "scans", height, &self.scans, is_open);

            ui.add_space(6.0);
            ui.heading("New scan from");
            let source = self.controller.source();
            let is_scanner = source == Some(&Source::Scanner);
            if ui.selectable_label(is_scanner, "Scanner").clicked() {
                chosen_source = Some(Source::Scanner);
            }
            ui.label(RichText::new("or a recording:").weak());
            let is_open =
                |path: &PathBuf| matches!(source, Some(Source::Recording(r)) if r == path);
            let recording = file_list(ui, "recordings", height, &self.recordings, is_open);
            chosen_source = chosen_source.take().or(recording.map(Source::Recording));
        });
        if let Some(path) = chosen_scan {
            self.open(path);
        }
        if let Some(source) = chosen_source {
            self.choose(source);
        }
        self.scanner_buttons(ui);
    }

    /// How things look. Nothing here changes a scan or a saved file.
    fn settings_tab(&mut self, ui: &mut Ui) {
        ui.heading("Display");
        ui.label("View from");
        ui.horizontal(|ui| {
            for side in Side::ALL {
                if ui.button(side.name()).clicked() {
                    self.camera.look_from(side);
                    self.project.look_from(side);
                }
            }
        });
        if ui.button("Show everything").clicked() {
            self.show_all();
            self.project.show_everything();
        }
        ui.add_space(6.0);
        ui.label("Point size on screen");
        ui.add(
            egui::Slider::new(&mut self.dot_size, DOT_SIZES)
                .logarithmic(true)
                .suffix(" mm"),
        );
        let switch = ui.checkbox(&mut self.shows_markers, "Show markers");
        if switch.changed() && self.follows {
            self.show_all();
        }
        ui.checkbox(&mut self.shows_cameras, "Show camera images");
    }

    /// Stand-ins for the buttons on the scanner. They only send presses, as the
    /// scanner will.
    fn scanner_buttons(&self, ui: &mut Ui) {
        ui.separator();
        ui.label("Scanner buttons (simulated)");
        ui.horizontal(|ui| {
            for (text, button) in [
                ("Play", Button::Play),
                ("M", Button::Mode),
                ("+", Button::Plus),
                ("−", Button::Minus),
            ] {
                let widget = egui::Button::new(text).min_size(egui::vec2(44.0, 30.0));
                if ui.add(widget).clicked() {
                    self.remote.press(button);
                }
            }
        });
        let dial = self.controller.dial().name();
        ui.label(RichText::new(format!("M chooses: + and − change {dial}")).weak());
    }

    /// Start, pause, stop and save.
    fn toolbar(&mut self, ui: &mut Ui) {
        let phase = self.controller.phase();
        let is_active = matches!(phase, Phase::Scanning | Phase::Paused);
        let can_start = phase == Phase::Ready && self.controller.source().is_some();
        let button = |ui: &mut Ui, text: &str, is_enabled| {
            let widget = egui::Button::new(RichText::new(text).size(16.0));
            ui.add_enabled(is_enabled, widget.min_size(egui::vec2(96.0, 34.0)))
                .clicked()
        };
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if phase == Phase::Paused {
                if button(ui, "Resume", true) {
                    self.controller.resume();
                }
            } else if button(ui, "Start", can_start) {
                self.start();
            }
            if button(ui, "Pause", phase == Phase::Scanning) {
                self.controller.pause();
            }
            if button(ui, "Stop", is_active) {
                self.controller.stop();
            }
            if button(ui, "Save", self.controller.can_save()) {
                self.save();
            }
            self.turntable.stop_button(ui);
            ui.separator();
            // Next to the buttons, where a narrow window can't hide it.
            ui.label(state_text(phase));
            if self.controller.is_laser_on() {
                ui.label(RichText::new("LASER ON").strong().color(WARNING));
                // Nothing else announces the moment it goes off.
                ui.ctx().request_repaint();
            }
            ui.separator();
            // Only what makes a difference for the chosen source.
            match self.controller.source() {
                Some(Source::Scanner) => self.turntable.use_choice(ui, phase),
                Some(Source::Recording(_)) => {
                    ui.label("Object and laser as recorded");
                }
                None => {
                    ui.label(RichText::new("Choose what to scan from").weak());
                }
            }
        });
        if self.controller.source() == Some(&Source::Scanner) {
            ui.horizontal_wrapped(|ui| self.laser_choice(ui));
        }
        if self.controller.source().is_some() {
            ui.horizontal_wrapped(|ui| self.range_choice(ui));
        }
        if let Some(notice) = self.controller.notice() {
            ui.label(RichText::new(notice).color(WARNING).size(15.0));
        }
        ui.add_space(6.0);
    }

    fn laser_choice(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(self.controller.phase() == Phase::Ready, |ui| {
            self.surface_choice(ui);
            self.pattern_choice(ui);
        });
        let mut brightness = self.controller.brightness();
        ui.label("Laser brightness");
        let slider = egui::Slider::new(&mut brightness, 1..=BRIGHTEST);
        if ui.add(slider).changed() {
            self.controller.set_brightness(brightness);
        }
    }

    /// The distance filter.
    fn range_choice(&mut self, ui: &mut Ui) {
        let current = self.controller.range();
        let (mut near, mut far) = (current.near(), current.far());
        let slider = |value| {
            egui::Slider::new(value, DistanceRange::LIMITS)
                .step_by(5.0)
                .suffix(" mm")
        };
        let help = "Only laser points in this range are added to the scan. \
                    Changes during a scan count for new points.";
        ui.label("Keep points from").on_hover_text(help);
        ui.add(slider(&mut near));
        ui.label("to").on_hover_text(help);
        ui.add(slider(&mut far));
        let chosen = DistanceRange::new(near, far);
        if chosen != current {
            self.controller.set_range(chosen);
        }
    }

    fn surface_choice(&mut self, ui: &mut Ui) {
        let current = self.controller.surface();
        let mut chosen = current;
        ui.label("Object");
        egui::ComboBox::from_id_salt("surface")
            .selected_text(surface_name(current))
            .show_ui(ui, |ui| {
                for surface in Surface::ALL {
                    ui.selectable_value(&mut chosen, surface, surface_name(surface));
                }
            });
        if chosen != current {
            self.controller.set_surface(chosen);
        }
    }

    fn pattern_choice(&mut self, ui: &mut Ui) {
        let current = self.controller.pattern();
        let mut chosen = current;
        egui::ComboBox::from_id_salt("pattern")
            .selected_text(pattern_name(current))
            .show_ui(ui, |ui| {
                for pattern in LaserPattern::ALL {
                    ui.selectable_value(&mut chosen, pattern, pattern_name(pattern));
                }
            });
        self.controller.set_pattern(chosen);
    }

    fn show_all(&mut self) {
        self.follows = true;
        if let Some(shown) = &self.shown {
            let area = shown.area(self.shows_markers);
            if area.radius > 0.0 {
                self.camera.show(area.center, area.radius);
            }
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
        if let Some(shown) = self
            .shown
            .as_ref()
            .filter(|s| !s.cloud.is_empty() || (self.shows_markers && !s.markers.is_empty()))
        {
            self.draw(ui, area, shown);
        } else {
            let font = egui::FontId::proportional(18.0);
            let center = egui::Align2::CENTER_CENTER;
            let text = self.empty_text();
            ui.painter()
                .text(area.center(), center, text, font, Color32::LIGHT_GRAY);
        }
        self.draw_status(ui, area);
        if let (Phase::Scanning, Some(progress)) = (self.controller.phase(), &self.progress) {
            let range = self.controller.range();
            distance_gauge::draw(ui.painter(), area, progress, &range);
            tracking_warning::draw(ui.painter(), area, progress);
        }
    }

    fn empty_text(&self) -> &'static str {
        match (self.controller.phase(), self.controller.source()) {
            (Phase::Scanning, _) => "Waiting for the first points...",
            (Phase::Paused, _) => "Paused before the first points",
            (Phase::Finishing, _) => "Finishing...",
            (Phase::Ready, _) if self.controller.is_loading() => "Loading...",
            (Phase::Ready, Some(_)) => "Press Start to scan",
            (Phase::Ready, None) if self.path.is_some() => "There are no points to show",
            (Phase::Ready, None) => "Choose a scan, the scanner or a recording on the left",
        }
    }

    fn draw(&self, ui: &Ui, area: egui::Rect, shown: &Shown) {
        let size = area.size() * ui.ctx().pixels_per_point();
        let is_scanning = self.controller.phase() == Phase::Scanning;
        let markers = shown.markers.iter().filter(|_| self.shows_markers);
        let picture = Picture {
            markers: markers.map(|m| marker_dot(m, is_scanning)).collect(),
            marker_size: MARKER_SIZE,
            magnification: self.camera.magnification() * size.y,
            matrix: self.camera.matrix(size.x / size.y),
            size: size.into(),
            heights: shown.extent.heights,
            dot_size: self.dot_size,
            clouds: vec![(shown.cloud.clone(), Paint::Height)],
            light: self.camera.direction(),
            place: Place::Main,
        };
        let callback = egui_wgpu::Callback::new_paint_callback(area, picture);
        ui.painter().add(callback);
    }

    fn draw_status(&self, ui: &Ui, area: egui::Rect) {
        let mut lines = Vec::new();
        if let Some(shown) = &self.shown {
            let count = with_spaces(shown.cloud.len());
            lines.push((format!("{count} points"), Color32::LIGHT_GRAY));
        }
        if let Some(progress) = &self.progress {
            let found = self.shown.as_ref().map_or(0, |s| s.markers.len());
            lines.extend(marker_lines(progress, found, self.controller.phase()));
            lines.extend(progress_lines(progress, self.controller.phase()));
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
    /// Also runs while the window is hidden, so that the laser goes off when
    /// the turntable is done.
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        let tracked = self.progress.as_ref().map_or(0, |p| p.tracked);
        self.turntable.follow_scan(&mut self.controller, tracked);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.react_to_buttons();
        self.receive(ui.ctx());
        self.project.receive(&self.uploader);
        let is_closing = ui.input(|i| i.viewport().close_requested());
        if is_closing && !self.controller.may_close() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let dropped = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(path);
        }
        egui::Panel::left("files")
            .default_size(250.0)
            .show(ui, |ui| self.side_panel(ui));
        egui::Panel::top("buttons").show(ui, |ui| self.toolbar(ui));
        let shows_project = self.shows_project && self.project.is_open();
        if self.shows_cameras && !self.camera_panel.is_empty() && !shows_project {
            let is_live = self.controller.phase() == Phase::Scanning;
            egui::Panel::bottom("cameras")
                .resizable(true)
                .default_size(300.0)
                .min_size(120.0)
                .show(ui, |ui| self.camera_panel.ui(ui, is_live));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if shows_project {
                self.project.view(ui, self.dot_size);
            } else {
                self.view(ui);
            }
        });
    }
}

/// Returns the file that was clicked.
pub fn file_list(
    ui: &mut Ui,
    id: &str,
    height: f32,
    entries: &[Entry],
    is_open: impl Fn(&PathBuf) -> bool,
) -> Option<PathBuf> {
    if entries.is_empty() {
        ui.label("Nothing found");
    }
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .show(ui, |ui| {
            for entry in entries {
                if ui
                    .selectable_label(is_open(&entry.path), &entry.name)
                    .clicked()
                {
                    chosen = Some(entry.path.clone());
                }
            }
        });
    chosen
}

fn surface_name(surface: Surface) -> &'static str {
    match surface {
        Surface::Normal => "Normal",
        Surface::Dark => "Dark / black",
        Surface::Shiny => "Shiny metal",
    }
}

fn pattern_name(pattern: LaserPattern) -> &'static str {
    match pattern {
        LaserPattern::Single => "Single line",
        LaserPattern::Cross => "Cross lines",
        LaserPattern::Parallel => "Parallel lines",
    }
}

fn state_text(phase: Phase) -> &'static str {
    match phase {
        Phase::Ready => "Ready",
        Phase::Scanning => "Scanning",
        Phase::Paused => "Paused",
        Phase::Finishing => "Finishing",
    }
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

fn marker_lines(progress: &Progress, found: usize, phase: Phase) -> Vec<(String, Color32)> {
    let mut lines = Vec::new();
    if phase == Phase::Scanning {
        let in_view = progress.markers_in_view;
        lines.push((format!("Markers in view now: {in_view}"), IN_VIEW));
    }
    lines.push((format!("Markers found in total: {found}"), OUT_OF_VIEW));
    lines
}

fn progress_lines(progress: &Progress, phase: Phase) -> Vec<(String, Color32)> {
    let (tracked, frames) = (with_spaces(progress.tracked), with_spaces(progress.frames));
    let text = format!("Position known in {tracked} of {frames} frames");
    let mut lines = vec![(text, Color32::LIGHT_GRAY)];
    if let (Phase::Scanning, Some(rate)) = (phase, progress.rate) {
        let FrameRate { received, used } = rate;
        let text = format!("Frames per second: {received:.0} received, {used:.0} used");
        lines.push((text, Color32::LIGHT_GRAY));
    }
    if phase == Phase::Scanning && progress.left_out >= MANY_LEFT_OUT {
        let share = progress.left_out * 100.0;
        let text = format!("Distance filter: {share:.0}% of the object's points left out now");
        lines.push((text, WARNING));
    }
    if progress.lost > 0 {
        let lost = with_spaces(progress.lost);
        lines.push((format!("{lost} frames lost during capture"), WARNING));
    }
    if progress.dropped > 0 {
        let dropped = with_spaces(progress.dropped);
        lines.push((format!("{dropped} frames skipped: too slow"), WARNING));
    }
    lines
}

pub fn move_camera(camera: &mut Camera, ui: &Ui, mouse: &egui::Response) {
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
pub fn with_spaces(number: usize) -> String {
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

    #[test]
    fn the_frame_rate_shows_only_during_a_scan_but_losses_stay() {
        let progress = Progress {
            lost: 1234,
            rate: Some(FrameRate {
                received: 88.4,
                used: 80.6,
            }),
            ..Default::default()
        };
        let has = |phase, text: &str| {
            let lines = progress_lines(&progress, phase);
            lines.iter().any(|(line, _)| line == text)
        };
        let rate = "Frames per second: 88 received, 81 used";
        assert!(has(Phase::Scanning, rate) && !has(Phase::Paused, rate));
        assert!(has(Phase::Ready, "1 234 frames lost during capture"));
    }

    #[test]
    fn left_out_points_are_reported_during_a_scan() {
        let lines = |left_out, phase| {
            let progress = Progress {
                left_out,
                ..Default::default()
            };
            let lines = progress_lines(&progress, phase);
            lines
                .iter()
                .any(|(line, _)| line.contains("35% of the object"))
        };
        assert!(lines(0.35, Phase::Scanning));
        assert!(!lines(0.35, Phase::Paused) && !lines(0.02, Phase::Scanning));
    }

    #[test]
    fn long_numbers_are_grouped() {
        assert_eq!(with_spaces(0), "0");
        assert_eq!(with_spaces(999), "999");
        assert_eq!(with_spaces(203_848), "203 848");
        assert_eq!(with_spaces(1_234_567), "1 234 567");
    }
}
