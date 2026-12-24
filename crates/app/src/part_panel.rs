//! A part: its lines in the Browser, its cards and its 3D view
//! (story A-08).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, FontId, Rect, Stroke, Ui};
use engine::library::{self, Entry, Kind};
use engine::{Desk, NewScan, News, Notice, Task};
use nalgebra::{Isometry3, Point3, Vector2};
use part::{Merge, Spacing};
use rayon::prelude::*;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, Button};

use crate::browser_panel::{Action, Feature, Item, Line, Owner, bodies_line, origin_lines};
use crate::camera::{Camera, Side as View};
use crate::cloud_look::{Axis, CloudLook, Coloring};
use crate::cloud_view::{Place, TooManyPoints, Uploader};
use crate::commands::BodyId;
use crate::forms;
use crate::mouse::Mouse;
use crate::picking::{PLACES, Picks, Side, on_screen, point_at};
use crate::preferences::Preferences;
use crate::preparing::{Preparing, wake};
use crate::scene::{Drawing, Guides, Scene, Shown, extent, wants_everything};
use crate::status_bar::with_spaces;
use crate::timeline;

/// One after the other for the scans of a part.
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
/// Pixels. The merged body has fewer points, so they need more room.
const MERGED_DOT_SIZE: f32 = 4.0;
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

/// The part as it was at an earlier step. Only the view goes back: the steps
/// after the marker are kept, and nothing on disk changes.
struct RolledBack {
    /// How many steps are before the marker.
    count: usize,
    /// The scans that were there.
    scans: HashSet<String>,
    /// Takes back the part's own axes when they came later.
    placement: Isometry3<f32>,
    /// The eyes to go back to at the end.
    hidden: HashSet<String>,
    is_merged_visible: bool,
}

/// News from the desk, ready for the graphics card.
enum Ready {
    Scans(Vec<(String, Drawing)>),
    Merged(Option<Drawing>),
    ToClick(NewScan, Drawing),
    Added,
    Turned,
}

fn prepare(news: News) -> Ready {
    match news {
        News::Scans(scans) => {
            let drawings = scans.into_par_iter();
            let drawings = drawings.map(|(name, cloud)| (name, Drawing::new(&cloud, 0.0)));
            Ready::Scans(drawings.collect())
        }
        News::Merged(body) => {
            Ready::Merged(body.map(|body| Drawing::new(&body.cloud, body.spacing)))
        }
        News::ToClick(scan, cloud) => Ready::ToClick(scan, Drawing::new(&cloud, 0.0)),
        News::Added => Ready::Added,
        News::Turned => Ready::Turned,
    }
}

pub struct PartPanel {
    desk: Desk,
    preparing: Preparing<News, Ready>,
    new_part: String,
    scans: Vec<(String, Shown)>,
    merged: Option<Shown>,
    /// The part was just opened, so its merged body comes first.
    is_just_opened: bool,
    /// Looks to use again when the clouds are read again.
    looks: HashMap<BodyId, CloudLook>,
    hidden: HashSet<String>,
    is_merged_visible: bool,
    /// The eye of the folder that all clouds are in.
    is_folder_visible: bool,
    camera: Camera,
    /// The next cloud is the first of its part, so the camera goes there.
    is_new_view: bool,
    /// The scan to add.
    chosen: Option<PathBuf>,
    name: String,
    spacing: f32,
    /// A scan is being added now.
    is_adding: bool,
    clicking: Option<Clicking>,
    rolled_back: Option<RolledBack>,
}

impl PartPanel {
    pub fn new(context: egui::Context) -> Self {
        Self {
            desk: Desk::new(wake(&context)),
            preparing: Preparing::new(context, prepare),
            new_part: String::new(),
            scans: Vec::new(),
            merged: None,
            is_just_opened: true,
            looks: HashMap::new(),
            hidden: HashSet::new(),
            is_merged_visible: false,
            is_folder_visible: true,
            camera: Camera::around(Point3::origin(), 50.0),
            is_new_view: true,
            chosen: None,
            name: String::new(),
            spacing: Spacing::default().millimetres(),
            is_adding: false,
            clicking: None,
            rolled_back: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.desk.folder().is_some()
    }

    /// Also until the newest clouds are ready to be shown.
    fn is_working(&self) -> bool {
        self.desk.is_working() || self.preparing.is_working()
    }

    /// Whether the part can be changed now.
    pub fn is_free(&self) -> bool {
        self.is_open() && !self.is_working() && self.clicking.is_none()
    }

    pub fn is_clicking(&self) -> bool {
        self.clicking.is_some()
    }

    pub fn has_merged_body(&self) -> bool {
        self.merged.is_some() && self.rolled_back.is_none()
    }

    pub fn has_scans(&self) -> bool {
        !self.scans.is_empty()
    }

    pub fn has_own_axes(&self) -> bool {
        self.desk.own_axes().is_some()
    }

    pub fn is_merged_visible(&self) -> bool {
        self.is_merged_visible && self.is_folder_visible
    }

    /// Whether at least one scan is visible.
    pub fn are_scans_visible(&self) -> bool {
        let mut names = self.scans.iter().map(|(name, _)| name);
        let is_visible = |name: &String| self.is_there(name) && !self.hidden.contains(name);
        self.is_folder_visible && names.any(is_visible)
    }

    pub fn name(&self) -> Option<String> {
        let folder = self.desk.folder()?;
        Some(folder.file_name()?.to_string_lossy().into_owned())
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.desk.notice()
    }

    pub fn forget_notice(&mut self) {
        self.desk.forget_notice();
    }

    pub fn open(&mut self, folder: PathBuf) {
        if self.desk.open(folder) {
            self.forget_view();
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

    /// Adds a scan that was just saved, to a new part when none is open.
    /// Returns `false` when the part is busy.
    pub fn add_saved(&mut self, file: PathBuf) -> bool {
        self.suggest(file);
        let Some(scan) = self.new_scan() else {
            return false;
        };
        if self.is_free() {
            self.add(scan);
            return true;
        }
        let is_new = !self.is_open();
        let folder = library::free_part(&library::home(Kind::Part));
        if is_new && self.desk.create(folder, scan) {
            self.forget_view();
            self.is_adding = true;
            return true;
        }
        false
    }

    fn add(&mut self, scan: NewScan) {
        self.start(Task::Add(scan));
        self.is_adding = true;
    }

    /// Once after every try to add a scan: whether it is in the part now.
    pub fn take_added(&mut self) -> Option<bool> {
        if !self.is_adding || self.is_working() {
            return None;
        }
        self.is_adding = false;
        // Only a scan that was added is no longer suggested.
        Some(self.chosen.is_none())
    }

    pub fn take_out(&mut self, scan: String) {
        if self.is_free() {
            self.start(Task::Remove(scan));
        }
    }

    pub fn align_origin(&mut self) {
        if self.is_free() {
            self.start(Task::AlignOrigin);
        }
    }

    pub fn reset_origin(&mut self) {
        if self.is_free() {
            self.start(Task::ResetOrigin);
        }
    }

    /// The scans are separate bodies again.
    pub fn delete_merge(&mut self) {
        if self.is_free() {
            self.start(Task::DeleteMerge);
        }
    }

    /// Every change is made to the whole part, so the marker goes to the end.
    fn start(&mut self, task: Task) {
        self.roll_to_end();
        self.desk.start(task);
    }

    /// How many steps of the timeline are before its marker.
    pub fn steps_done(&self) -> usize {
        let rolled_back = self.rolled_back.as_ref();
        rolled_back.map_or_else(|| self.steps().len(), |r| r.count)
    }

    /// Shows the part as it was after so many steps.
    pub fn roll_to(&mut self, count: usize) {
        if !self.is_free() || count == self.steps_done() {
            return;
        }
        let placement = self.placement();
        self.roll_to_end();
        let steps = self.steps();
        if count < steps.len() {
            let (before, after) = steps.split_at(count);
            let scans = before.iter().filter_map(|step| match &step.item {
                Item::Body(BodyId::OfPart(name)) => Some(name.clone()),
                _ => None,
            });
            let align = Item::Feature(Feature::AlignOrigin);
            let own_axes = self.desk.own_axes();
            let own_axes = own_axes.filter(|_| after.iter().any(|step| step.item == align));
            self.rolled_back = Some(RolledBack {
                count,
                scans: scans.collect(),
                placement: own_axes.map_or_else(Isometry3::identity, |a| a.inverse().cast()),
                hidden: self.hidden.clone(),
                is_merged_visible: self.is_merged_visible,
            });
            if self.is_merged_visible {
                // It was merged later, so its scans are bodies here.
                self.hidden.clear();
                self.is_merged_visible = false;
            }
        }
        if self.placement() != placement {
            self.show_all();
        }
    }

    fn roll_to_end(&mut self) {
        if let Some(rolled_back) = self.rolled_back.take() {
            self.hidden = rolled_back.hidden;
            self.is_merged_visible = rolled_back.is_merged_visible;
        }
    }

    /// Whether the scan is in the part at the marker.
    fn is_there(&self, scan: &str) -> bool {
        let rolled_back = self.rolled_back.as_ref();
        rolled_back.is_none_or(|r| r.scans.contains(scan))
    }

    fn placement(&self) -> Isometry3<f32> {
        let rolled_back = self.rolled_back.as_ref();
        rolled_back.map_or_else(Isometry3::identity, |r| r.placement)
    }

    /// The form for the merge starts with what was chosen before.
    pub fn edit_merge(&mut self) {
        let spacing = self.desk.merge().unwrap_or_default().spacing;
        self.spacing = spacing.millimetres();
    }

    fn forget_view(&mut self) {
        self.preparing.forget();
        self.scans.clear();
        self.merged = None;
        self.looks.clear();
        self.hidden.clear();
        self.is_merged_visible = false;
        self.is_folder_visible = true;
        self.clicking = None;
        self.rolled_back = None;
        self.is_new_view = true;
        self.is_just_opened = true;
        self.camera.look_from(View::Corner);
    }

    pub fn receive(&mut self, uploader: &Uploader) {
        while let Some(news) = self.desk.next_news() {
            self.preparing.add(news);
        }
        while let Some(ready) = self.preparing.next() {
            let problem = match ready {
                Ok(ready) => self.show(ready, uploader).err().map(|e| e.to_string()),
                Err(stopped) => Some(stopped.to_string()),
            };
            if let Some(problem) = problem {
                self.desk.warn(problem);
            }
        }
    }

    fn show(&mut self, ready: Ready, uploader: &Uploader) -> Result<(), TooManyPoints> {
        match ready {
            Ready::Turned => {
                let shown = self.scans.iter_mut().map(|(_, shown)| shown);
                let shown = shown.chain(&mut self.merged).map(|shown| &mut shown.look);
                let looks = shown.chain(self.looks.values_mut());
                looks.for_each(CloudLook::forget_places);
                self.is_new_view = true;
            }
            Ready::Scans(scans) => {
                // The old ones are out of date, but not how they look.
                for (name, shown) in self.scans.drain(..) {
                    self.looks.insert(BodyId::OfPart(name), shown.look);
                }
                if let Some(merged) = self.merged.take() {
                    self.looks.insert(BodyId::Merged, merged.look);
                }
                for (i, (name, drawing)) in scans.into_iter().enumerate() {
                    let look = self.looks.remove(&BodyId::OfPart(name.clone()));
                    let look = look.unwrap_or_else(|| CloudLook::single(scan_color(i)));
                    let shown = Shown::new(uploader, drawing, look)?;
                    self.scans.push((name, shown));
                }
                self.show_new_view();
            }
            Ready::Merged(None) => {
                self.merged = None;
                self.is_just_opened = false;
                if self.is_merged_visible {
                    self.show_scans();
                }
            }
            Ready::Merged(Some(drawing)) => {
                let look = self.looks.remove(&BodyId::Merged);
                let height = Coloring::Along(Axis::Z);
                let look = look.unwrap_or_else(|| CloudLook {
                    dot_pixels: MERGED_DOT_SIZE,
                    ..CloudLook::new(height)
                });
                self.merged = Some(Shown::new(uploader, drawing, look)?);
                if std::mem::take(&mut self.is_just_opened) {
                    self.show_only(&BodyId::Merged);
                }
                self.show_new_view();
            }
            Ready::ToClick(scan, drawing) => {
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
            Ready::Added => {
                self.clicking = None;
                self.chosen = None;
                self.name.clear();
            }
        }
        Ok(())
    }

    /// The clouds that are not hidden.
    fn visible(&self) -> impl Iterator<Item = &Shown> {
        let scans = self.scans.iter();
        let scans = scans.filter(|(name, _)| self.is_there(name) && !self.hidden.contains(name));
        let merged = self.merged.iter().filter(|_| self.is_merged_visible);
        let all = scans.map(|(_, shown)| shown).chain(merged);
        all.filter(|_| self.is_folder_visible)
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
            self.camera
                .show(self.placement() * extent.center, extent.radius);
        }
    }

    pub fn camera(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// Every scan in its place, without the merged body.
    pub fn show_scans(&mut self) {
        self.is_folder_visible = true;
        self.hidden.clear();
        self.is_merged_visible = false;
    }

    pub fn show_only(&mut self, id: &BodyId) {
        if !matches!(id, BodyId::OfPart(name) if self.is_there(name)) {
            // It came after the marker.
            self.roll_to_end();
        }
        self.is_folder_visible = true;
        self.is_merged_visible = *id == BodyId::Merged;
        let scans = self.scans.iter().map(|(name, _)| name);
        let others = scans.filter(|name| *id != BodyId::OfPart((*name).clone()));
        self.hidden = others.cloned().collect();
    }

    pub fn set_visible(&mut self, item: &Item, is_visible: bool) {
        match item {
            Item::Bodies(_) => self.is_folder_visible = is_visible,
            Item::Body(BodyId::Merged) => self.is_merged_visible = is_visible,
            Item::Body(BodyId::OfPart(name)) if is_visible => {
                self.hidden.remove(name);
            }
            Item::Body(BodyId::OfPart(name)) => {
                self.hidden.insert(name.clone());
            }
            _ => {}
        }
    }

    pub fn cloud(&mut self, id: &BodyId) -> Option<&mut Shown> {
        match id {
            BodyId::Scan => None,
            BodyId::Merged => self.merged.as_mut(),
            BodyId::OfPart(name) => {
                let mut scans = self.scans.iter_mut();
                scans.find_map(|(n, shown)| (n == name).then_some(shown))
            }
        }
    }

    /// The part as SolidCraft shows one: its origin and its bodies. What was done
    /// to them is in the timeline.
    pub fn lines(&self, is_shown: bool, preferences: &Preferences) -> Vec<Line> {
        let Some(name) = self.name() else {
            return Vec::new();
        };
        let mut lines = vec![Line {
            folds: Some(true),
            is_shown: Some(is_shown),
            menu: vec![Action::ClosePart],
            ..Line::new(Item::Part, 0, name, "part")
        }];
        lines.extend(origin_lines(Owner::Part, preferences));
        lines.push(bodies_line(Owner::Part, self.is_folder_visible));
        let merged = self.merged.as_ref();
        let Some(merged) = merged.filter(|_| self.rolled_back.is_none()) else {
            lines.extend(self.scan_lines(2));
            return lines;
        };
        lines.push(Line {
            folds: Some(false),
            eye: Some(self.is_merged_visible),
            is_dimmed: !self.is_folder_visible,
            count: with_spaces(merged.cloud.len()),
            menu: vec![Action::EditBody, Action::ShowOnly],
            ..Line::new(Item::Body(BodyId::Merged), 2, "Merged Body", "merged")
        });
        // As with SolidCraft's Combine, the merge uses up the bodies it joins.
        lines.extend(self.scan_lines(3));
        lines
    }

    pub fn steps(&self) -> Vec<Line> {
        timeline::steps(self.desk.scans(), self.has_own_axes(), self.desk.merge())
    }

    fn scan_lines(&self, depth: usize) -> Vec<Line> {
        let scans = self.desk.scans().iter();
        let scans = scans.filter(|scan| self.is_there(&scan.name));
        let lines = scans.map(|scan| {
            let shown = self.scans.iter().find(|(name, _)| *name == scan.name);
            let shown = shown.map(|(_, shown)| shown);
            let color = shown.filter(|s| s.look.coloring == Coloring::Single);
            let count = shown.map(|shown| with_spaces(shown.cloud.len()));
            let item = Item::Body(BodyId::OfPart(scan.name.clone()));
            Line {
                eye: Some(!self.hidden.contains(&scan.name)),
                is_dimmed: !self.is_folder_visible,
                color: color.map(|s| rgb(s.look.single)),
                count: count.unwrap_or_default(),
                menu: vec![Action::EditBody, Action::ShowOnly, Action::TakeOut],
                ..Line::new(item, depth, &scan.name, "point")
            }
        });
        lines.collect()
    }

    /// Returns whether a part was started.
    pub fn new_part_rows(&mut self, ui: &mut Ui) -> bool {
        ui_kit::text_row(ui, "Name", &mut self.new_part, "Name of the part");
        let name = self.new_part.trim().to_owned();
        let create = Button::Enabled(is_file_name(&name) && !self.is_working());
        let is_clicked = ui_kit::button(ui, "Create", create).clicked();
        forms::note(
            ui,
            "A part keeps the scans of one part together. It is saved with its first scan. \
             You can also drop a part folder on the window.",
        );
        if is_clicked {
            self.open(library::home(Kind::Part).join(name));
            self.new_part.clear();
        }
        is_clicked
    }

    /// `scans` are the saved ones.
    pub fn add_rows(&mut self, ui: &mut Ui, scans: &[Entry]) {
        ui.add_enabled_ui(self.is_free(), |ui| {
            self.file_row(ui, scans);
            ui_kit::text_row(ui, "Name", &mut self.name, "Name in the part");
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

    fn add_buttons(&mut self, ui: &mut Ui) {
        let scan = self.new_scan();
        let has_scans = !self.desk.scans().is_empty();
        ui.horizontal(|ui| {
            let help = "Finds its place by the markers on the plate and by its shape. You may \
                        move the part between scans.";
            let button = ui_kit::button(ui, "Add and Align", Button::Enabled(scan.is_some()));
            let is_clicked = button.on_hover_text(help).clicked();
            if let (true, Some(scan)) = (is_clicked, scan.clone()) {
                self.add(scan);
            }
            let help = "When it finds no place by itself: click the same three \
                        places on the new scan and on the part.";
            let can_click = scan.is_some() && has_scans;
            let button = ui_kit::button(ui, "Click 3 Points", Button::Enabled(can_click));
            if let (true, Some(scan)) = (button.on_hover_text(help).clicked(), scan) {
                self.roll_to_end();
                self.desk.prepare_clicks(scan);
            }
        });
    }

    /// `None` until everything is filled in.
    fn new_scan(&self) -> Option<NewScan> {
        let name = self.name.trim();
        if name.is_empty() {
            return None;
        }
        Some(NewScan {
            file: self.chosen.clone()?,
            name: name.to_owned(),
        })
    }

    pub fn merge_rows(&mut self, ui: &mut Ui) {
        ui_kit::row(ui, "Point Spacing", |ui| {
            let field = egui::DragValue::new(&mut self.spacing).speed(0.01);
            ui.add(field.range(Spacing::LIMITS).suffix(" mm"))
        });
        let is_ready = self.is_free() && self.has_scans();
        if ui_kit::button(ui, "Update", Button::Enabled(is_ready)).clicked() {
            self.merge();
        }
        forms::note(
            ui,
            "All scans are joined into one body with less noise and evenly spaced points. It is \
             still a point cloud, not a mesh. The scans don't change, and the body is calculated \
             again when you add or take out a scan. To undo it, delete Merge Bodies in the History.",
        );
    }

    /// Returns whether the scans were still separate bodies.
    pub fn merge_if_separate(&mut self) -> bool {
        let is_separate = self.desk.merge().is_none();
        if is_separate {
            self.merge();
        }
        is_separate
    }

    fn merge(&mut self) {
        if let Some(spacing) = Spacing::new(self.spacing) {
            self.start(Task::Merge(Merge { spacing }));
            self.show_only(&BodyId::Merged);
        }
    }

    /// The 3D view. Two beside each other while places are clicked.
    pub fn view(&mut self, ui: &mut Ui, area: Rect, mouse: Mouse, guides: Guides) {
        if self.clicking.is_none() {
            self.part_view(ui, area, mouse, guides);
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
        self.part_view(ui, half(area.right() - width), mouse, Guides::NONE);
    }

    fn click_bar(&mut self, ui: &mut Ui) {
        let is_free = !self.is_working();
        let Some(clicking) = &mut self.clicking else {
            return;
        };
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
            placement: Isometry3::identity(),
            guides: Guides::NONE,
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

    fn part_view(&mut self, ui: &mut Ui, area: Rect, mouse: Mouse, guides: Guides) {
        let mut camera = self.camera;
        let clouds: Vec<_> = self.visible().collect();
        let is_empty = clouds.iter().all(|shown| shown.cloud.is_empty());
        let scene = Scene {
            place: Place::Main,
            clouds: clouds.clone(),
            markers: Vec::new(),
            placement: self.placement(),
            guides,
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
            let text = if self.is_working() {
                "Loading..."
            } else if self.scans.is_empty() {
                "Add the first scan with Add Scan above"
            } else if self.steps_done() == 0 {
                "Before the first step. Drag the marker of the history to the right"
            } else {
                "Everything is hidden"
            };
            draw_message(ui, area, text);
        }
    }

    /// For the status bar.
    pub fn status(&self) -> String {
        let count: usize = self.visible().map(|shown| shown.cloud.len()).sum();
        let work = if self.is_working() { "Working... " } else { "" };
        let step = match &self.rolled_back {
            Some(rolled_back) => {
                let (count, all) = (rolled_back.count, self.steps().len());
                format!(". Back at step {count} of {all}, the later ones are kept")
            }
            None => String::new(),
        };
        format!("{work}{} points shown{step}", with_spaces(count))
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
    fn a_part_name_can_not_leave_its_folder() {
        for bad in ["", "..", ".", "a/b", r"a\b", "C:", "what?", "end."] {
            assert!(!is_file_name(bad), "{bad}");
        }
        assert!(is_file_name("Bust 2.1 (März)"));
    }
}
