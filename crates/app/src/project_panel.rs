//! The project of a part: its lines in the Browser, its cards and its 3D view
//! (story A-08).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, FontId, Rect, Stroke, Ui};
use nalgebra::{Point3, Vector2};
use project::Spacing;
use rayon::prelude::*;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, Button};

use crate::browser_panel::{Action, Item, Line};
use crate::camera::{Camera, Side as View};
use crate::cloud_look::{Axis, CloudLook, Coloring};
use crate::cloud_view::{Place, TooManyPoints, Uploader};
use crate::commands::CloudId;
use crate::forms;
use crate::library::{self, Entry, Kind};
use crate::mouse::Mouse;
use crate::notice::Notice;
use crate::picking::{PLACES, Picks, Side, on_screen, point_at};
use crate::project_desk::{Desk, NewScan, News, Task};
use crate::scene::{Scene, Shown, extent, wants_everything};
use crate::status_bar::with_spaces;

/// One after the other for the scans of a project.
const SCAN_COLORS: [[u8; 3]; 8] = [
    [120, 175, 245],
    [250, 165, 90],
    [120, 210, 130],
    [235, 120, 145],
    [185, 150, 245],
    [235, 215, 100],
    [90, 210, 215],
    [210, 165, 130],
];
const NEW_SCAN_COLOR: [u8; 3] = [215; 3];
/// Pixels. The clean cloud has fewer points, so they need more room.
const CLEAN_DOT_SIZE: f32 = 4.0;
/// For the three clicked places.
const PICK_COLORS: [Color32; PLACES] = [
    Color32::from_rgb(255, 70, 70),
    Color32::from_rgb(70, 230, 90),
    Color32::from_rgb(90, 150, 255),
];
const PICK_RADIUS: f32 = 9.0;
/// Between the two views while clicking.
const GAP: f32 = 4.0;
/// Height in points of the screen.
const CLICK_BAR: f32 = 40.0;

/// Three places are being clicked on a new scan and on the part.
struct Clicking {
    scan: NewScan,
    shown: Shown,
    camera: Camera,
    picks: Picks,
}

pub struct ProjectPanel {
    desk: Desk,
    new_project: String,
    scans: Vec<(String, Shown)>,
    clean: Option<Shown>,
    /// Looks to use again when the clouds are read again.
    looks: HashMap<CloudId, CloudLook>,
    hidden: HashSet<String>,
    is_clean_visible: bool,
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
            new_project: String::new(),
            scans: Vec::new(),
            clean: None,
            looks: HashMap::new(),
            hidden: HashSet::new(),
            is_clean_visible: false,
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

    /// Whether the project can be changed now.
    pub fn is_free(&self) -> bool {
        self.is_open() && !self.desk.is_working() && self.clicking.is_none()
    }

    pub fn is_clicking(&self) -> bool {
        self.clicking.is_some()
    }

    pub fn has_clean_cloud(&self) -> bool {
        self.clean.is_some()
    }

    pub fn has_scans(&self) -> bool {
        !self.scans.is_empty()
    }

    pub fn has_own_axes(&self) -> bool {
        self.desk.has_own_axes()
    }

    pub fn is_clean_visible(&self) -> bool {
        self.is_clean_visible
    }

    pub fn name(&self) -> Option<String> {
        let folder = self.desk.folder()?;
        Some(folder.file_name()?.to_string_lossy().into_owned())
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.desk.notice()
    }

    pub fn open(&mut self, folder: PathBuf) {
        if self.desk.open(folder) {
            self.forget_view();
            self.position = None;
        }
    }

    pub fn close(&mut self) {
        if self.is_free() {
            self.desk.close();
            self.forget_view();
        }
    }

    /// The next one to add, such as a scan that was just saved.
    pub fn suggest(&mut self, file: PathBuf) {
        let name = file.file_stem().unwrap_or_default();
        self.name = name.to_string_lossy().into_owned();
        self.chosen = Some(file);
    }

    pub fn take_out(&mut self, scan: String) {
        if self.is_free() {
            self.desk.start(Task::Remove(scan));
        }
    }

    pub fn align_origin(&mut self) {
        if self.is_free() {
            self.desk.start(Task::AlignOrigin);
        }
    }

    pub fn reset_origin(&mut self) {
        if self.is_free() {
            self.desk.start(Task::ResetOrigin);
        }
    }

    fn forget_view(&mut self) {
        self.scans.clear();
        self.clean = None;
        self.looks.clear();
        self.hidden.clear();
        self.is_clean_visible = false;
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
        match news {
            News::Turned => {
                let shown = self.scans.iter_mut().map(|(_, shown)| shown);
                let shown = shown.chain(&mut self.clean).map(|shown| &mut shown.look);
                let looks = shown.chain(self.looks.values_mut());
                looks.for_each(CloudLook::forget_places);
                self.is_new_view = true;
            }
            News::Scans(scans) => {
                // The old ones are out of date, but not how they look.
                for (name, shown) in self.scans.drain(..) {
                    self.looks.insert(CloudId::Part(name), shown.look);
                }
                if let Some(clean) = self.clean.take() {
                    self.looks.insert(CloudId::Clean, clean.look);
                }
                for (i, (name, drawing)) in scans.into_iter().enumerate() {
                    let look = self.looks.remove(&CloudId::Part(name.clone()));
                    let look = look.unwrap_or_else(|| CloudLook::single(scan_color(i)));
                    let shown = Shown::new(uploader, drawing, look)?;
                    self.scans.push((name, shown));
                }
                self.show_new_view();
            }
            News::Clean(drawing) => {
                let look = self.looks.remove(&CloudId::Clean);
                let height = Coloring::Along(Axis::Z);
                let look = look.unwrap_or_else(|| CloudLook {
                    dot_pixels: CLEAN_DOT_SIZE,
                    ..CloudLook::new(height)
                });
                self.clean = Some(Shown::new(uploader, drawing, look)?);
                self.show_new_view();
            }
            News::ToClick(scan, drawing) => {
                let extent = drawing.extent;
                self.show_scans();
                let look = CloudLook::single(NEW_SCAN_COLOR);
                self.clicking = Some(Clicking {
                    scan,
                    shown: Shown::new(uploader, drawing, look)?,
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
    fn visible(&self) -> impl Iterator<Item = &Shown> {
        let scans = self.scans.iter();
        let scans = scans.filter(|(name, _)| !self.hidden.contains(name));
        let clean = self.clean.iter().filter(|_| self.is_clean_visible);
        scans.map(|(_, shown)| shown).chain(clean)
    }

    /// Moves the camera once, when the first visible cloud is there.
    fn show_new_view(&mut self) {
        if self.is_new_view && self.visible().next().is_some() {
            self.is_new_view = false;
            self.show_all();
        }
    }

    pub fn show_all(&mut self) {
        if let Some(extent) = extent(self.visible()) {
            self.camera.show(extent.center, extent.radius);
        }
    }

    pub fn camera(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// Every scan in its place, without the clean cloud.
    pub fn show_scans(&mut self) {
        self.hidden.clear();
        self.is_clean_visible = false;
    }

    pub fn show_only(&mut self, id: &CloudId) {
        self.is_clean_visible = *id == CloudId::Clean;
        let scans = self.scans.iter().map(|(name, _)| name);
        let others = scans.filter(|name| *id != CloudId::Part((*name).clone()));
        self.hidden = others.cloned().collect();
    }

    pub fn set_visible(&mut self, item: &Item, is_visible: bool) {
        let names: Vec<_> = match item {
            Item::Cloud(CloudId::Clean) => {
                self.is_clean_visible = is_visible;
                return;
            }
            Item::Cloud(CloudId::Part(name)) => vec![name.clone()],
            Item::Position(position) => self.names_in(position),
            _ => return,
        };
        for name in names {
            if is_visible {
                self.hidden.remove(&name);
            } else {
                self.hidden.insert(name);
            }
        }
    }

    fn names_in(&self, position: &str) -> Vec<String> {
        let positions = self.desk.positions().iter();
        let scans = positions.filter(|p| p.name == position);
        let names = scans.flat_map(|p| p.scans.iter().map(|s| s.name.clone()));
        names.collect()
    }

    pub fn cloud(&mut self, id: &CloudId) -> Option<&mut Shown> {
        match id {
            CloudId::Scan => None,
            CloudId::Clean => self.clean.as_mut(),
            CloudId::Part(name) => {
                let mut scans = self.scans.iter_mut();
                scans.find_map(|(n, shown)| (n == name).then_some(shown))
            }
        }
    }

    /// The part with its clean cloud, positions and scans, for the Browser.
    pub fn lines(&self, is_shown: bool) -> Vec<Line> {
        let Some(name) = self.name() else {
            return Vec::new();
        };
        let mut lines = vec![Line {
            folds: Some(true),
            is_shown: Some(is_shown),
            menu: vec![Action::CloseProject],
            ..Line::new(Item::Part, 0, name, "part")
        }];
        let count = |shown: &Shown| with_spaces(shown.cloud.len());
        if let Some(clean) = &self.clean {
            let id = CloudId::Clean;
            lines.push(Line {
                eye: Some(self.is_clean_visible),
                count: count(clean),
                menu: vec![Action::EditCloud, Action::ShowOnly],
                ..Line::new(Item::Cloud(id), 1, "Clean Cloud", "clean")
            });
        }
        for position in self.desk.positions() {
            let item = Item::Position(position.name.clone());
            let is_visible = |name: &String| !self.hidden.contains(name);
            lines.push(Line {
                folds: Some(true),
                eye: Some(position.scans.iter().any(|scan| is_visible(&scan.name))),
                ..Line::new(item, 1, &position.name, "position")
            });
            for scan in &position.scans {
                let item = Item::Cloud(CloudId::Part(scan.name.clone()));
                let shown = self.scans.iter().find(|(name, _)| *name == scan.name);
                let shown = shown.map(|(_, shown)| shown);
                let color = shown.filter(|s| s.look.coloring == Coloring::Single);
                lines.push(Line {
                    eye: Some(is_visible(&scan.name)),
                    color: color.map(|s| rgb(s.look.single)),
                    count: shown.map(count).unwrap_or_default(),
                    menu: vec![Action::EditCloud, Action::ShowOnly, Action::TakeOut],
                    ..Line::new(item, 2, &scan.name, "point")
                });
            }
        }
        lines
    }

    /// Returns whether a project was started.
    pub fn new_project_rows(&mut self, ui: &mut Ui) -> bool {
        ui_kit::text_row(ui, "Name", &mut self.new_project, "Name of the part");
        let name = self.new_project.trim().to_owned();
        let create = Button::Enabled(is_file_name(&name) && !self.desk.is_working());
        let is_clicked = ui_kit::button(ui, "Create", create).clicked();
        forms::note(
            ui,
            "A project keeps the scans of one part together. It is saved with its first scan. \
             You can also drop a project folder on the window.",
        );
        if is_clicked {
            self.open(library::home(Kind::Project).join(name));
            self.new_project.clear();
        }
        is_clicked
    }

    /// `scans` are the saved ones.
    pub fn add_rows(&mut self, ui: &mut Ui, scans: &[Entry]) {
        ui.add_enabled_ui(self.is_free(), |ui| {
            self.file_row(ui, scans);
            ui_kit::text_row(ui, "Name", &mut self.name, "Name in the project");
            self.position_rows(ui);
            self.add_buttons(ui);
        });
    }

    fn file_row(&mut self, ui: &mut Ui, scans: &[Entry]) {
        // Something that isn't in the list can be suggested, such as a dropped file.
        let names = std::iter::once("Choose").chain(scans.iter().map(|s| s.name.as_str()));
        let names: Vec<_> = names.collect();
        let current = scans
            .iter()
            .position(|s| Some(&s.path) == self.chosen.as_ref());
        let current = current.map_or(0, |i| i + 1);
        let mut index = current;
        ui_kit::row(ui, "Saved Scan", |ui| {
            ui_kit::dropdown_with_keyboard_close(ui, "scan to add", &mut index, &names)
        });
        if index != current {
            match index.checked_sub(1).and_then(|i| scans.get(i)) {
                Some(scan) => self.suggest(scan.path.clone()),
                None => self.chosen = None,
            }
        }
    }

    fn position_rows(&mut self, ui: &mut Ui) {
        let positions = self.desk.positions().iter();
        let names: Vec<String> = positions.map(|p| p.name.clone()).collect();
        let current = names.iter().position(|n| Some(n) == self.position.as_ref());
        let mut index = current.map_or(0, |i| i + 1);
        let choices = std::iter::once("New Position").chain(names.iter().map(String::as_str));
        let choices: Vec<_> = choices.collect();
        ui_kit::row(ui, "Position", |ui| {
            ui_kit::dropdown_with_keyboard_close(ui, "position", &mut index, &choices)
        });
        self.position = index.checked_sub(1).and_then(|i| names.get(i)).cloned();
        if self.position.is_none() {
            ui_kit::text_row(
                ui,
                "New",
                &mut self.new_position,
                "Such as standing or lying",
            );
        }
        forms::note(
            ui,
            "Choose a position again only when the part was not moved on the plate since then. \
             After moving it, use a new position.",
        );
    }

    fn add_buttons(&mut self, ui: &mut Ui) {
        let scan = self.new_scan();
        let has_positions = !self.desk.positions().is_empty();
        ui.horizontal(|ui| {
            let help = "Finds its place by itself.";
            let button = ui_kit::button(ui, "Add and Align", Button::Enabled(scan.is_some()));
            let is_clicked = button.on_hover_text(help).clicked();
            if let (true, Some(scan)) = (is_clicked, scan.clone()) {
                self.desk.start(Task::Add(scan));
            }
            let help = "For a moved part when its shape is not enough: click the same three \
                        places on the new scan and on the part.";
            let can_click = scan.is_some() && has_positions && self.position.is_none();
            let button = ui_kit::button(ui, "Click 3 Points", Button::Enabled(can_click));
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

    pub fn merge_rows(&mut self, ui: &mut Ui) {
        ui_kit::row(ui, "Point Spacing", |ui| {
            let field = egui::DragValue::new(&mut self.spacing).speed(0.01);
            ui.add(field.range(Spacing::LIMITS).suffix(" mm"))
        });
        let merge = Button::Enabled(self.is_free() && !self.scans.is_empty());
        if ui_kit::button(ui, "Merge", merge).clicked()
            && let Some(spacing) = Spacing::new(self.spacing)
        {
            self.show_only(&CloudId::Clean);
            self.desk.start(Task::Merge(spacing));
        }
        forms::note(
            ui,
            "Makes the clean cloud again from all scans of the project.",
        );
    }

    /// The 3D view. Two beside each other while places are clicked.
    pub fn view(&mut self, ui: &mut Ui, area: Rect, mouse: Mouse, shows_grid: bool) {
        if self.clicking.is_none() {
            self.part_view(ui, area, mouse, shows_grid);
            return;
        }
        let bar = Rect::from_min_size(area.min, egui::vec2(area.width(), CLICK_BAR));
        let area = area.with_min_y(bar.bottom());
        ui.painter().rect_filled(bar, 0.0, Tokens::get().panel);
        let inside = egui::UiBuilder::new().max_rect(bar.shrink(6.0));
        ui.scope_builder(inside, |ui| self.click_bar(ui));
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        let width = (area.width() - GAP) / 2.0;
        let half = |left: f32| {
            let corner = egui::pos2(left, area.top());
            Rect::from_min_size(corner, egui::vec2(width, area.height()))
        };
        self.new_scan_view(ui, half(area.left()), mouse);
        self.part_view(ui, half(area.right() - width), mouse, false);
    }

    fn click_bar(&mut self, ui: &mut Ui) {
        let Some(clicking) = &mut self.clicking else {
            return;
        };
        let is_free = !self.desk.is_working();
        let (mut is_over, mut matches) = (false, None);
        ui.horizontal_centered(|ui| {
            let button = |ui: &mut Ui, text: &str, is_enabled| {
                ui_kit::button(ui, text, Button::Enabled(is_enabled)).clicked()
            };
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
        if let Some(matches) = matches {
            let scan = clicking.scan.clone();
            self.desk.start(Task::AddByPoints(scan, matches));
        }
        if is_over {
            self.clicking = None;
        }
    }

    fn new_scan_view(&mut self, ui: &mut Ui, area: Rect, mouse: Mouse) {
        let Some(clicking) = &mut self.clicking else {
            return;
        };
        let scene = Scene {
            place: Place::Beside,
            clouds: vec![&clicking.shown],
            markers: Vec::new(),
            shows_grid: false,
            mouse,
        };
        let camera = &mut clicking.camera;
        let response = scene.show(ui, area, camera);
        if let Some(place) = clicked_point(&response, area, camera, &[&clicking.shown]) {
            clicking.picks.add(Side::New, place);
        }
        draw_picks(ui, area, camera, clicking.picks.on(Side::New));
        let title = format!("New scan: {}", clicking.scan.name);
        draw_title(ui, area, &title);
    }

    fn part_view(&mut self, ui: &mut Ui, area: Rect, mouse: Mouse, shows_grid: bool) {
        let mut camera = self.camera;
        let clouds: Vec<_> = self.visible().collect();
        let is_empty = clouds.iter().all(|shown| shown.cloud.is_empty());
        let scene = Scene {
            place: Place::Main,
            clouds: clouds.clone(),
            markers: Vec::new(),
            shows_grid,
            mouse,
        };
        let response = scene.show(ui, area, &mut camera);
        let is_clicking = self.clicking.is_some();
        let clicked = is_clicking.then(|| clicked_point(&response, area, &camera, &clouds));
        self.camera = camera;
        if let Some(clicking) = &mut self.clicking {
            if let Some(place) = clicked.flatten() {
                clicking.picks.add(Side::Part, place);
            }
            draw_picks(ui, area, &camera, clicking.picks.on(Side::Part));
            draw_title(ui, area, "The part so far");
            return;
        }
        if wants_everything(&response) {
            self.show_all();
        }
        if is_empty {
            let text = if self.desk.is_working() {
                "Loading..."
            } else if self.scans.is_empty() {
                "Add the first scan with Add Scan above"
            } else {
                "Everything is hidden"
            };
            draw_message(ui, area, text);
        }
    }

    /// For the status bar.
    pub fn status(&self) -> String {
        let count: usize = self.visible().map(|shown| shown.cloud.len()).sum();
        let work = if self.desk.is_working() {
            "Working... "
        } else {
            ""
        };
        format!("{work}{} points shown", with_spaces(count))
    }
}

/// The point under the mouse, when it was clicked. Hidden points don't count.
fn clicked_point(
    view: &egui::Response,
    area: Rect,
    camera: &Camera,
    clouds: &[&Shown],
) -> Option<Point3<f32>> {
    let clicked = view.clicked().then(|| view.interact_pointer_pos());
    let clicked = clicked.flatten()? - area.min;
    let points = clouds.par_iter().flat_map(|shown| {
        let style = shown.style();
        let dots = shown.drawing.dots.par_iter().map(|dot| &dot.position);
        dots.filter(move |position| style.keeps(position))
    });
    let matrix = camera.matrix(area.aspect_ratio());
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
    painter.text(place, Align2::LEFT_TOP, title, font, Tokens::get().text);
}

/// In the middle of an empty view.
pub fn draw_message(ui: &Ui, area: Rect, text: &str) {
    let font = FontId::proportional(16.0);
    let color = Tokens::get().text_dim;
    let painter = ui.painter();
    painter.text(area.center(), Align2::CENTER_CENTER, text, font, color);
}

fn scan_color(index: usize) -> [u8; 3] {
    SCAN_COLORS[index % SCAN_COLORS.len()]
}

fn rgb([red, green, blue]: [u8; 3]) -> Color32 {
    Color32::from_rgb(red, green, blue)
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
