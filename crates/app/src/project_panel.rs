//! The tree of a part and its 3D view (story A-08).

use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use eframe::egui_wgpu;
use fusion::Extent;
use nalgebra::{Point3, Vector2};
use project::Spacing;
use rayon::prelude::*;

use crate::camera::{Camera, Side as View};
use crate::cloud_view::{Cloud, Paint, Picture, Place, TooManyPoints, Uploader};
use crate::library::{self, Entry, Kind};
use crate::picking::{PLACES, Picks, Side, on_screen, point_at};
use crate::project_desk::{Desk, Drawing, NewScan, News, Notice, Task};
use crate::viewer::{BACKGROUND, WARNING, file_list, move_camera, with_spaces};

/// One after the other for the scans of a project.
const SCAN_COLORS: [Color32; 8] = [
    Color32::from_rgb(120, 175, 245),
    Color32::from_rgb(250, 165, 90),
    Color32::from_rgb(120, 210, 130),
    Color32::from_rgb(235, 120, 145),
    Color32::from_rgb(185, 150, 245),
    Color32::from_rgb(235, 215, 100),
    Color32::from_rgb(90, 210, 215),
    Color32::from_rgb(210, 165, 130),
];
/// For the three clicked places.
const PICK_COLORS: [Color32; PLACES] = [
    Color32::from_rgb(255, 70, 70),
    Color32::from_rgb(70, 230, 90),
    Color32::from_rgb(90, 150, 255),
];
const PICK_RADIUS: f32 = 9.0;
/// Dots this many times larger than the spacing leave no gaps.
const COVERING: f32 = 1.6;
/// Between the two views while clicking.
const GAP: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Scans,
    Clean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coloring {
    Scan,
    Height,
    Photo,
}

/// Points on the graphics card, and here to click on.
struct Shown {
    drawing: Drawing,
    cloud: Cloud,
}

/// Three places are being clicked on a new scan and on the part.
struct Clicking {
    scan: NewScan,
    shown: Shown,
    camera: Camera,
    picks: Picks,
}

pub struct ProjectPanel {
    desk: Desk,
    projects: Vec<Entry>,
    new_project: String,
    scans: Vec<(String, Shown)>,
    clean: Option<Shown>,
    /// Between the points of the clean cloud, in millimetres.
    clean_spacing: f32,
    hidden: HashSet<String>,
    layer: Layer,
    coloring: Coloring,
    camera: Camera,
    /// The next cloud is the first of its project, so the camera goes there.
    is_new_view: bool,
    /// The scan to add.
    chosen: Option<PathBuf>,
    name: String,
    /// `None` for a new position.
    position: Option<String>,
    new_position: String,
    spacing: f32,
    clicking: Option<Clicking>,
}

impl ProjectPanel {
    pub fn new(context: egui::Context) -> Self {
        Self {
            desk: Desk::new(context),
            projects: Vec::new(),
            new_project: String::new(),
            scans: Vec::new(),
            clean: None,
            clean_spacing: 0.0,
            hidden: HashSet::new(),
            layer: Layer::Scans,
            coloring: Coloring::Scan,
            camera: Camera::around(Point3::origin(), 50.0),
            is_new_view: true,
            chosen: None,
            name: String::new(),
            position: None,
            new_position: String::new(),
            spacing: Spacing::default().millimetres(),
            clicking: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.desk.folder().is_some()
    }

    pub fn set_projects(&mut self, projects: Vec<Entry>) {
        self.projects = projects;
    }

    pub fn open(&mut self, folder: PathBuf) {
        if self.desk.open(folder) {
            self.forget_view();
            self.position = None;
        }
    }

    /// A scan that was just saved is probably the next one to add.
    pub fn suggest(&mut self, file: PathBuf) {
        let name = file.file_stem().unwrap_or_default();
        self.name = name.to_string_lossy().into_owned();
        self.chosen = Some(file);
    }

    fn forget_view(&mut self) {
        self.scans.clear();
        self.clean = None;
        self.hidden.clear();
        self.clicking = None;
        self.is_new_view = true;
        self.camera.look_from(View::Corner);
    }

    pub fn receive(&mut self, uploader: &Uploader) {
        while let Some(news) = self.desk.next_news() {
            if let Err(error) = self.show(news, uploader) {
                self.desk.warn(error.to_string());
            }
        }
    }

    fn show(&mut self, news: News, uploader: &Uploader) -> Result<(), TooManyPoints> {
        let upload = |drawing: Drawing| {
            let cloud = uploader.upload(&drawing.dots)?;
            Ok(Shown { drawing, cloud })
        };
        match news {
            News::Scans(scans) => {
                // The old ones are out of date.
                self.clean = None;
                let scans = scans.into_iter();
                let scans = scans.map(|(name, drawing)| Ok((name, upload(drawing)?)));
                self.scans = scans.collect::<Result<_, _>>()?;
                if self.is_new_view && !self.scans.is_empty() {
                    self.is_new_view = false;
                    self.show_all();
                }
            }
            News::Clean(drawing, spacing) => {
                self.clean = Some(upload(drawing)?);
                self.clean_spacing = spacing;
            }
            News::ToClick(scan, drawing) => {
                let extent = drawing.extent;
                self.layer = Layer::Scans;
                self.clicking = Some(Clicking {
                    scan,
                    shown: upload(drawing)?,
                    camera: Camera::around(extent.center, extent.radius),
                    picks: Picks::default(),
                });
            }
            News::Added => {
                self.clicking = None;
                self.chosen = None;
                self.name.clear();
                self.new_position.clear();
            }
        }
        Ok(())
    }

    /// The clouds that are not hidden.
    fn visible(&self) -> Vec<(&Shown, Paint)> {
        match self.layer {
            Layer::Clean => {
                let paint = match self.coloring {
                    Coloring::Photo => Paint::Own,
                    Coloring::Scan | Coloring::Height => Paint::Height,
                };
                self.clean.iter().map(|clean| (clean, paint)).collect()
            }
            Layer::Scans => {
                let scans = self.scans.iter().enumerate();
                let scans = scans.filter(|(_, (name, _))| !self.hidden.contains(name));
                let scans = scans.map(|(i, (_, shown))| {
                    let paint = match self.coloring {
                        Coloring::Scan => same(scan_color(i)),
                        Coloring::Height => Paint::Height,
                        Coloring::Photo => Paint::Own,
                    };
                    (shown, paint)
                });
                scans.collect()
            }
        }
    }

    fn show_all(&mut self) {
        if let Some(extent) = extent(&self.visible()) {
            self.camera.show(extent.center, extent.radius);
        }
    }

    /// The side panel. `scans` are the saved scans.
    pub fn ui(&mut self, ui: &mut Ui, scans: &[Entry]) {
        if self.is_open() {
            self.project_ui(ui, scans);
        } else {
            self.start_ui(ui);
        }
        if let Some(notice) = self.desk.notice() {
            ui.add_space(6.0);
            match notice {
                Notice::Done(text) => ui.label(text),
                Notice::Problem(text) => ui.label(RichText::new(text).color(WARNING)),
            };
        }
    }

    fn start_ui(&mut self, ui: &mut Ui) {
        ui.heading("Open a project");
        let height = ui.available_height() * 0.4;
        if let Some(folder) = file_list(ui, "projects", height, &self.projects, |_| false) {
            self.open(folder);
        }
        ui.add_space(6.0);
        ui.heading("New project");
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.new_project);
            ui.add(field.hint_text("Name of the part").desired_width(150.0));
            let name = self.new_project.trim();
            if ui
                .add_enabled(is_file_name(name), egui::Button::new("Create"))
                .clicked()
            {
                let folder = library::home(Kind::Project).join(name);
                self.open(folder);
                self.new_project.clear();
            }
        });
        let help = "A project keeps the scans of one part together. It is saved with its first \
                    scan. You can also drop a project folder on the window.";
        ui.label(RichText::new(help).weak());
    }

    fn project_ui(&mut self, ui: &mut Ui, scans: &[Entry]) {
        let is_free = !self.desk.is_working() && self.clicking.is_none();
        ui.horizontal(|ui| {
            let folder = self.desk.folder().and_then(|f| f.file_name());
            ui.heading(folder.unwrap_or_default().to_string_lossy());
            if self.desk.is_working() {
                ui.spinner();
            } else if ui
                .add_enabled(is_free, egui::Button::new("Close"))
                .clicked()
            {
                self.desk.close();
                self.forget_view();
            }
        });
        if !self.is_open() {
            return;
        }
        self.tree(ui, is_free);
        self.look(ui, is_free);
        ui.separator();
        ui.add_enabled_ui(is_free, |ui| self.add_ui(ui, scans));
    }

    /// The positions with their scans.
    fn tree(&mut self, ui: &mut Ui, is_free: bool) {
        let mut removed = None;
        let mut index = 0;
        let height = ui.available_height() * 0.3;
        let area = egui::ScrollArea::vertical().id_salt("tree");
        area.max_height(height).show(ui, |ui| {
            for position in self.desk.positions() {
                ui.label(RichText::new(&position.name).strong());
                for scan in &position.scans {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        let mut is_visible = !self.hidden.contains(&scan.name);
                        let text = RichText::new(&scan.name).color(scan_color(index));
                        let help = "Shows or hides this scan. The clean cloud always has all.";
                        let switch = ui.checkbox(&mut is_visible, text).on_hover_text(help);
                        if switch.changed() && !self.hidden.remove(&scan.name) {
                            self.hidden.insert(scan.name.clone());
                        }
                        ui.add_enabled_ui(is_free, |ui| {
                            // In a menu, so that one wrong click does nothing.
                            ui.menu_button("…", |ui| {
                                if ui.button("Take out of the project").clicked() {
                                    removed = Some(scan.name.clone());
                                    ui.close();
                                }
                            });
                        });
                    });
                    index += 1;
                }
            }
        });
        if index == 0 && is_free {
            ui.label("No scans yet. Add the first one below.");
        }
        if let Some(name) = removed {
            self.desk.start(Task::Remove(name));
        }
    }

    fn look(&mut self, ui: &mut Ui, is_free: bool) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Show");
            ui.selectable_value(&mut self.layer, Layer::Scans, "Scans");
            ui.add_enabled_ui(self.clean.is_some() && self.clicking.is_none(), |ui| {
                ui.selectable_value(&mut self.layer, Layer::Clean, "Clean cloud");
            });
        });
        ui.horizontal(|ui| {
            ui.label("Colour");
            if self.layer == Layer::Scans {
                ui.selectable_value(&mut self.coloring, Coloring::Scan, "By scan");
            }
            let is_height = self.layer == Layer::Clean && self.coloring == Coloring::Scan;
            if ui
                .selectable_label(is_height || self.coloring == Coloring::Height, "Height")
                .clicked()
            {
                self.coloring = Coloring::Height;
            }
            ui.selectable_value(&mut self.coloring, Coloring::Photo, "Photo");
        });
        if self.layer == Layer::Clean {
            ui.horizontal(|ui| {
                ui.label("Point spacing");
                let field = egui::DragValue::new(&mut self.spacing).speed(0.01);
                ui.add(field.range(Spacing::LIMITS).suffix(" mm"));
                let button = egui::Button::new("Merge again");
                if ui.add_enabled(is_free, button).clicked()
                    && let Some(spacing) = Spacing::new(self.spacing)
                {
                    self.desk.start(Task::Merge(spacing));
                }
            });
        }
    }

    fn add_ui(&mut self, ui: &mut Ui, scans: &[Entry]) {
        ui.heading("Add a scan");
        let height = ui.available_height() * 0.3;
        let is_chosen = |path: &PathBuf| self.chosen.as_ref() == Some(path);
        if let Some(file) = file_list(ui, "to add", height, scans, is_chosen) {
            self.suggest(file);
        }
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(150.0));
        });
        let names: Vec<_> = self.desk.positions().iter().map(|p| &p.name).collect();
        if self.position.as_ref().is_some_and(|p| !names.contains(&p)) {
            self.position = None;
        }
        let has_positions = !names.is_empty();
        let help = "Choose a position again only when the part was not moved on the plate since \
                    then. After moving it, use a new position.";
        ui.horizontal(|ui| {
            ui.label("Position").on_hover_text(help);
            let current = self.position.as_deref().unwrap_or("New position");
            let list = egui::ComboBox::from_id_salt("position").selected_text(current);
            list.show_ui(ui, |ui| {
                ui.selectable_value(&mut self.position, None, "New position");
                for name in names {
                    ui.selectable_value(&mut self.position, Some(name.clone()), name);
                }
            });
        });
        if self.position.is_none() {
            let field = egui::TextEdit::singleline(&mut self.new_position);
            ui.add(
                field
                    .hint_text("Such as standing or lying")
                    .desired_width(190.0),
            );
        }
        let scan = self.new_scan();
        ui.horizontal(|ui| {
            let help = "Finds its place by itself.";
            let button = ui.add_enabled(scan.is_some(), egui::Button::new("Add and align"));
            let is_clicked = button.on_hover_text(help).clicked();
            if let (true, Some(scan)) = (is_clicked, scan.clone()) {
                self.desk.start(Task::Add(scan));
            }
            let help = "For a moved part when its shape is not enough: click the same three \
                        places on the new scan and on the part.";
            let can_click = scan.is_some() && has_positions && self.position.is_none();
            let button = ui.add_enabled(can_click, egui::Button::new("Click 3 points"));
            if let (true, Some(scan)) = (button.on_hover_text(help).clicked(), scan) {
                self.desk.prepare_clicks(scan);
            }
        });
    }

    /// `None` until everything is filled in.
    fn new_scan(&self) -> Option<NewScan> {
        let position = self.position.as_ref().unwrap_or(&self.new_position).trim();
        let name = self.name.trim();
        if name.is_empty() || position.is_empty() {
            return None;
        }
        Some(NewScan {
            file: self.chosen.clone()?,
            name: name.to_owned(),
            position: position.to_owned(),
        })
    }

    /// The 3D view.
    pub fn view(&mut self, ui: &mut Ui, dot_size: f32) {
        if self.clicking.is_some() {
            self.click_bar(ui);
        }
        let area = ui.available_rect_before_wrap();
        if self.clicking.is_none() {
            self.part_view(ui, area, dot_size);
            return;
        }
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        let width = (area.width() - GAP) / 2.0;
        let half = |left: f32| {
            let corner = egui::pos2(left, area.top());
            Rect::from_min_size(corner, egui::vec2(width, area.height()))
        };
        self.new_scan_view(ui, half(area.left()), dot_size);
        self.part_view(ui, half(area.right() - width), dot_size);
    }

    fn click_bar(&mut self, ui: &mut Ui) {
        let Some(clicking) = &mut self.clicking else {
            return;
        };
        let is_free = !self.desk.is_working();
        let (mut is_over, mut matches) = (false, None);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let button = |ui: &mut Ui, text: &str, is_enabled| {
                ui.add_enabled(is_enabled, egui::Button::new(text))
                    .clicked()
            };
            ui.add_space(8.0);
            ui.label("Click the same three places on both, in the same order and far apart.");
            if button(ui, "Undo", is_free && !clicking.picks.is_empty()) {
                clicking.picks.undo();
            }
            let ready = clicking.picks.matches();
            if button(ui, "Align", is_free && ready.is_some()) {
                matches = ready;
            }
            is_over = button(ui, "Cancel", is_free);
        });
        ui.add_space(4.0);
        if let Some(matches) = matches {
            let scan = clicking.scan.clone();
            self.desk.start(Task::AddByPoints(scan, matches));
        }
        if is_over {
            self.clicking = None;
        }
    }

    fn new_scan_view(&mut self, ui: &mut Ui, area: Rect, dot_size: f32) {
        let Some(clicking) = &mut self.clicking else {
            return;
        };
        let paint = match self.coloring {
            Coloring::Scan => same(Color32::from_rgb(215, 215, 215)),
            Coloring::Height => Paint::Height,
            Coloring::Photo => Paint::Own,
        };
        let clouds = [(&clicking.shown, paint)];
        let camera = &mut clicking.camera;
        let clicked = cloud_view(ui, area, Place::Beside, camera, &clouds, dot_size);
        if let Some(place) = clicked {
            clicking.picks.add(Side::New, place);
        }
        draw_picks(ui, area, camera, clicking.picks.on(Side::New));
        let title = format!("New scan: {}", clicking.scan.name);
        draw_title(ui, area, &title);
    }

    fn part_view(&mut self, ui: &mut Ui, area: Rect, dot_size: f32) {
        let mut camera = self.camera;
        let clouds = self.visible();
        // Large enough to close the gaps between the points.
        let dot_size = match self.layer {
            Layer::Scans => dot_size,
            Layer::Clean => dot_size.max(COVERING * self.clean_spacing),
        };
        let clicked = cloud_view(ui, area, Place::Main, &mut camera, &clouds, dot_size);
        let count: usize = clouds.iter().map(|(shown, _)| shown.cloud.len()).sum();
        let extent = extent(&clouds);
        self.camera = camera;
        if let Some(clicking) = &mut self.clicking {
            if let Some(place) = clicked {
                clicking.picks.add(Side::Part, place);
            }
            draw_picks(ui, area, &camera, clicking.picks.on(Side::Part));
            draw_title(ui, area, "The part so far");
            return;
        }
        let is_double_clicked = ui.input(|i| {
            let button = egui::PointerButton::Primary;
            i.pointer.button_double_clicked(button)
                && i.pointer.interact_pos().is_some_and(|p| area.contains(p))
        });
        if let (true, Some(extent)) = (is_double_clicked, extent) {
            self.camera.show(extent.center, extent.radius);
        }
        if count > 0 {
            draw_title(ui, area, &format!("{} points", with_spaces(count)));
        } else {
            let text = if self.desk.is_working() {
                "Loading..."
            } else if self.scans.is_empty() {
                "Add the first scan on the left"
            } else {
                "Everything is hidden"
            };
            let font = FontId::proportional(18.0);
            let center = Align2::CENTER_CENTER;
            let painter = ui.painter();
            painter.text(area.center(), center, text, font, Color32::LIGHT_GRAY);
        }
    }

    pub fn look_from(&mut self, side: View) {
        self.camera.look_from(side);
    }

    pub fn show_everything(&mut self) {
        self.show_all();
    }
}

/// Draws clouds and moves the camera with the mouse. Returns the point that was
/// clicked.
fn cloud_view(
    ui: &mut Ui,
    area: Rect,
    place: Place,
    camera: &mut Camera,
    clouds: &[(&Shown, Paint)],
    dot_size: f32,
) -> Option<Point3<f32>> {
    let id = ui.scope_id().with(("cloud view", place == Place::Main));
    let mouse = ui.interact(area, id, Sense::click_and_drag());
    move_camera(camera, ui, &mouse);
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0.0, BACKGROUND);
    let extent = extent(clouds)?;
    let pixels = area.size() * ui.ctx().pixels_per_point();
    let matrix = camera.matrix(area.aspect_ratio());
    painter.add(egui_wgpu::Callback::new_paint_callback(
        area,
        Picture {
            place,
            clouds: clouds.iter().map(|(s, p)| (s.cloud.clone(), *p)).collect(),
            markers: Vec::new(),
            matrix,
            light: camera.direction(),
            size: pixels.into(),
            heights: extent.heights,
            dot_size,
            marker_size: 1.0,
            magnification: camera.magnification() * pixels.y,
        },
    ));
    let clicked = mouse.clicked().then(|| mouse.interact_pointer_pos());
    let clicked = clicked.flatten()? - area.min;
    let points = clouds.par_iter().flat_map(|(shown, _)| &shown.drawing.dots);
    let points = points.map(|dot| &dot.position);
    let clicked = Vector2::new(clicked.x, clicked.y);
    point_at(points, &matrix, clicked, screen_size(area))
}

fn screen_size(area: Rect) -> Vector2<f32> {
    Vector2::new(area.width(), area.height())
}

fn draw_picks<'a>(
    ui: &Ui,
    area: Rect,
    camera: &Camera,
    picks: impl Iterator<Item = &'a Point3<f32>>,
) {
    let painter = ui.painter_at(area);
    let matrix = camera.matrix(area.aspect_ratio());
    for (number, (place, color)) in (1..).zip(picks.zip(PICK_COLORS)) {
        if let Some((place, _)) = on_screen(place, &matrix, screen_size(area)) {
            let center = area.min + egui::vec2(place.x, place.y);
            painter.circle_stroke(center, PICK_RADIUS, Stroke::new(3.0, color));
            painter.circle_filled(center, 2.0, color);
            let beside = center + egui::vec2(PICK_RADIUS + 3.0, -PICK_RADIUS);
            let font = FontId::proportional(18.0);
            painter.text(beside, Align2::LEFT_CENTER, number, font, color);
        }
    }
}

fn draw_title(ui: &Ui, area: Rect, title: &str) {
    let place = area.left_top() + egui::vec2(12.0, 10.0);
    let font = FontId::proportional(14.0);
    let painter = ui.painter_at(area);
    painter.text(place, Align2::LEFT_TOP, title, font, Color32::LIGHT_GRAY);
}

/// `None` without points.
fn extent(clouds: &[(&Shown, Paint)]) -> Option<Extent> {
    let filled = clouds.iter().filter(|(shown, _)| !shown.cloud.is_empty());
    let extents = filled.map(|(shown, _)| shown.drawing.extent);
    extents.reduce(|all, one| {
        let [low, high] = all.heights;
        let heights = [low.min(one.heights[0]), high.max(one.heights[1])];
        Extent {
            heights,
            ..all.including(&one)
        }
    })
}

fn scan_color(index: usize) -> Color32 {
    SCAN_COLORS[index % SCAN_COLORS.len()]
}

fn same(color: Color32) -> Paint {
    let [red, green, blue, _] = color.to_normalized_gamma_f32();
    Paint::Same([red, green, blue])
}

/// Whether Windows accepts it as the name of one folder.
fn is_file_name(name: &str) -> bool {
    let is_allowed = |c: char| !c.is_control() && !r#"<>:"/\|?*"#.contains(c);
    !name.is_empty() && !name.ends_with('.') && name.chars().all(is_allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_name_can_not_leave_its_folder() {
        for bad in ["", "..", ".", "a/b", r"a\b", "C:", "what?", "end."] {
            assert!(!is_file_name(bad), "{bad}");
        }
        assert!(is_file_name("Bust 2.1 (März)"));
    }
}
