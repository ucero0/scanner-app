//! A part: its clouds in the Browser, its cards and its 3D view
//! (story A-08). What is in the part comes from the engine's [`Desk`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, FontId, Rect, Stroke, Ui};
use engine::library::{self, Entry, Kind};
use engine::{Adding, Desk, NewScan, News, Notice, PartCommand};
use nalgebra::{Isometry3, Point3, Vector2};
use part::{HeightZero, Merge, Pose, PossiblePlace, Spacing, SymmetryOrigin};
use rayon::prelude::*;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, Button};

use crate::browser_panel::{CloudEntry, Feature, Item, Line};
use crate::camera::{Camera, Side as View};
use crate::choosing::{Choosing, Pressed};
use crate::cloud_look::{Axis, CloudLook, Coloring};
use crate::cloud_view::{Place, TooManyPoints, Uploader};
use crate::commands::{BodyId, Placing};
use crate::face_card::FaceCard;
use crate::forms;
use crate::mouse::Mouse;
use crate::picking::{PLACES, Picks, Side, on_screen, point_at};
use crate::preparing::Preparing;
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
    Places(NewScan, Drawing, Vec<PossiblePlace>),
    Waits(NewScan),
    Added,
    Turned,
}

fn prepare(news: News) -> Option<Ready> {
    Some(match news {
        News::Scans(scans) => {
            let drawings = scans.into_par_iter();
            let drawings = drawings.map(|(name, cloud)| (name, Drawing::new(&cloud, 0.0)));
            Ready::Scans(drawings.collect())
        }
        News::Merged(body) => {
            Ready::Merged(body.map(|body| Drawing::new(&body.cloud, body.spacing)))
        }
        News::ToClick(scan, cloud) => Ready::ToClick(scan, Drawing::new(&cloud, 0.0)),
        News::Places(scan, cloud, places) => Ready::Places(scan, Drawing::new(&cloud, 0.0), places),
        News::Waits(scan) => Ready::Waits(scan),
        News::Added(_) => Ready::Added,
        News::Turned(_) => Ready::Turned,
        News::Done(_) => return None,
    })
}

pub struct PartPanel {
    preparing: Preparing<News, Option<Ready>>,
    /// What the last command did, or why not.
    notice: Option<Notice>,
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
    choosing: Option<Choosing>,
    rolled_back: Option<RolledBack>,
    faces: FaceCard,
    symmetry: SymmetryOrigin,
}

impl PartPanel {
    pub fn new(context: egui::Context) -> Self {
        Self {
            preparing: Preparing::new(context, prepare),
            notice: None,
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
            choosing: None,
            rolled_back: None,
            faces: FaceCard::new(),
            symmetry: SymmetryOrigin {
                pose: Pose::Lying,
                height: HeightZero::Bottom,
            },
        }
    }

    /// Also until the newest clouds are ready to be shown.
    fn is_working(&self, desk: &Desk) -> bool {
        desk.is_working() || self.preparing.is_working()
    }

    /// Whether the part can be changed now.
    pub fn is_free(&self, desk: &Desk) -> bool {
        desk.folder().is_some() && !self.is_working(desk) && !self.is_placing()
    }

    /// Whether the view is for placing a scan now: three points are clicked, or one of
    /// the possible places is chosen.
    pub fn is_placing(&self) -> bool {
        self.clicking.is_some() || self.choosing.is_some()
    }

    pub fn has_merged_body(&self) -> bool {
        self.merged.is_some() && self.rolled_back.is_none()
    }

    /// The eye of the folder.
    pub fn is_folder_visible(&self) -> bool {
        self.is_folder_visible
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

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub fn forget_notice(&mut self) {
        self.notice = None;
    }

    /// Follows a command that the engine took.
    pub fn changed(&mut self, command: &PartCommand) {
        self.notice = None;
        if matches!(command, PartCommand::Open(_) | PartCommand::Close) {
            self.forget_view();
            return;
        }
        // Every change is made to the whole part, so the marker goes to the end.
        self.roll_to_end();
        match command {
            PartCommand::AddScan(_) => self.is_adding = true,
            PartCommand::Merge(_) => self.show_only(&BodyId::Merged),
            // The next first scan has other axes.
            PartCommand::RemoveScans { .. } => self.faces.forget_places(),
            _ => {}
        }
    }

    /// The next one to add, such as a scan that was just saved.
    pub fn suggest(&mut self, file: PathBuf) {
        let name = file.file_stem().unwrap_or_default();
        self.name = name.to_string_lossy().into_owned();
        self.chosen = Some(file);
    }

    /// The form for adding has this scan of the part, which has no place yet.
    pub fn choose_waiting(&mut self, desk: &Desk, name: &str) {
        if let Some(scan) = desk.waiting().iter().find(|scan| scan.name == name) {
            self.choose(scan.clone());
        }
    }

    fn choose(&mut self, scan: NewScan) {
        self.name = scan.name;
        self.chosen = Some(scan.file);
    }

    /// A scan was just saved, and perhaps the engine adds it already.
    pub fn saved(&mut self, file: PathBuf, adding: Adding) {
        self.suggest(file);
        match adding {
            Adding::No => return,
            Adding::ToOpenPart => self.roll_to_end(),
            Adding::ToNewPart => self.forget_view(),
        }
        self.notice = None;
        self.is_adding = true;
    }

    /// Whether [`Self::take_added`] has something to tell later.
    pub fn is_adding(&self) -> bool {
        self.is_adding
    }

    /// Once after every try to add a scan: whether it is in the part now.
    pub fn take_added(&mut self, desk: &Desk) -> Option<bool> {
        if !self.is_adding || self.is_working(desk) {
            return None;
        }
        self.is_adding = false;
        // Only a scan that was added is no longer suggested.
        Some(self.chosen.is_none())
    }

    /// How many steps of the timeline are before its marker.
    pub fn steps_done(&self, desk: &Desk) -> usize {
        let rolled_back = self.rolled_back.as_ref();
        rolled_back.map_or_else(|| steps(desk).len(), |r| r.count)
    }

    /// Shows the part as it was after so many steps.
    pub fn roll_to(&mut self, desk: &Desk, count: usize) {
        if !self.is_free(desk) || count == self.steps_done(desk) {
            return;
        }
        let placement = self.placement();
        self.roll_to_end();
        let steps = steps(desk);
        if count < steps.len() {
            let (before, after) = steps.split_at(count);
            let scans = before.iter().filter_map(|step| match &step.item {
                Item::Body(BodyId::OfPart(name)) => Some(name.clone()),
                _ => None,
            });
            let align = Item::Feature(Feature::AlignOrigin);
            let own_axes = desk.own_axes();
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
    pub fn edit_merge(&mut self, desk: &Desk) {
        let spacing = desk.merge().unwrap_or_default().spacing;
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
        self.choosing = None;
        self.rolled_back = None;
        self.faces = FaceCard::new();
        self.is_new_view = true;
        self.is_just_opened = true;
        self.camera.look_from(View::Corner);
    }

    pub fn receive(&mut self, news: News) {
        match news {
            News::Done(notice) => self.notice = notice,
            news => self.preparing.add(news),
        }
    }

    /// Shows what is ready by now.
    pub fn show_ready(&mut self, uploader: &Uploader) {
        if let Some(Err(problem)) = self.choosing.as_mut().map(|c| c.follow(uploader)) {
            self.notice = Some(Notice::Problem(problem.to_string()));
            self.choosing = None;
        }
        while let Some(ready) = self.preparing.next() {
            let problem = match ready {
                Ok(Some(ready)) => self.show(ready, uploader).err().map(|e| e.to_string()),
                Ok(None) => None,
                Err(stopped) => Some(stopped.to_string()),
            };
            if let Some(problem) = problem {
                self.notice = Some(Notice::Problem(problem));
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
                self.hide_merged(scans.iter().map(|(name, _)| name));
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
            Ready::Places(scan, drawing, places) => {
                self.show_scans();
                let look = CloudLook::single(NEW_SCAN_COLOR);
                let choosing = Choosing::new(uploader, scan, drawing, places, look)?;
                self.choosing = Some(choosing);
                self.show_all();
            }
            Ready::Waits(scan) => {
                if let Some(clicking) = &mut self.clicking {
                    // The next try is with the part's own copy.
                    clicking.scan = scan.clone();
                }
                self.choose(scan);
            }
            Ready::Added => {
                self.clicking = None;
                self.choosing = None;
                self.chosen = None;
                self.name.clear();
            }
        }
        Ok(())
    }

    /// Hides scans that just came, because the merged body on screen has them already.
    fn hide_merged<'a>(&mut self, scans: impl Iterator<Item = &'a String>) {
        if self.is_merged_visible {
            let is_new = |name: &&String| self.scans.iter().all(|(known, _)| known != *name);
            let new: Vec<_> = scans.filter(is_new).cloned().collect();
            self.hidden.extend(new);
        }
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
            Item::PointClouds => self.is_folder_visible = is_visible,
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
            BodyId::Scan | BodyId::Waiting(_) => None,
            BodyId::Merged => self.merged.as_mut(),
            BodyId::OfPart(name) => {
                let mut scans = self.scans.iter_mut();
                scans.find_map(|(n, shown)| (n == name).then_some(shown))
            }
        }
    }

    /// The scans in the order in which they were added, then the merged body. What
    /// was done to them is in the timeline.
    pub fn entries(&self, desk: &Desk) -> Vec<CloudEntry> {
        let scans = desk.scans().iter();
        let scans = scans.filter(|scan| self.is_there(&scan.name));
        let scans = scans.map(|scan| CloudEntry {
            id: BodyId::OfPart(scan.name.clone()),
            name: scan.name.clone(),
            is_visible: !self.hidden.contains(&scan.name),
        });
        let waiting = desk.waiting().iter().map(|scan| CloudEntry {
            id: BodyId::Waiting(scan.name.clone()),
            name: format!("{} (no place yet)", scan.name),
            is_visible: false,
        });
        let merged = self.has_merged_body().then(|| CloudEntry {
            id: BodyId::Merged,
            name: "Merged Body".to_owned(),
            is_visible: self.is_merged_visible,
        });
        scans.chain(waiting).chain(merged).collect()
    }

    /// The point clouds of the part that can be shown now.
    pub fn bodies(&self) -> Vec<BodyId> {
        let merged = self.has_merged_body().then_some(BodyId::Merged);
        let names = self.scans.iter().map(|(name, _)| name);
        let scans = names.filter(|name| self.is_there(name)).cloned();
        merged
            .into_iter()
            .chain(scans.map(BodyId::OfPart))
            .collect()
    }

    pub fn new_part_rows(&mut self, ui: &mut Ui) {
        ui_kit::text_row(ui, "Name", &mut self.new_part, "Name of the part");
        forms::note(
            ui,
            "A part keeps the scans of one part together. It is saved with its first scan. \
             You can also drop a part folder on the window.",
        );
    }

    /// The folder of the part to start, once it can be.
    pub fn new_part(&self, desk: &Desk) -> Option<PathBuf> {
        let name = self.new_part.trim();
        let is_possible = is_file_name(name) && !self.is_working(desk);
        is_possible.then(|| library::home(Kind::Part).join(name))
    }

    /// The form for the next part is empty.
    pub fn forget_new_part(&mut self) {
        self.new_part.clear();
    }

    /// `scans` are the saved ones. Returns another way to place the scan if the user
    /// chose one.
    pub fn add_rows(
        &mut self,
        ui: &mut Ui,
        desk: &Desk,
        scans: &[Entry],
        placing: Placing,
    ) -> Option<Placing> {
        let mut other = None;
        let waiting = desk.waiting().iter();
        let waiting = waiting.map(|scan| (scan.name.as_str(), scan.file.as_path()));
        let files: Vec<_> = waiting
            .chain(scans.iter().map(|e| (e.name.as_str(), e.path.as_path())))
            .collect();
        ui.add_enabled_ui(self.is_free(desk), |ui| {
            let is_changed = ui_kit::row(ui, "Saved Scan", |ui| {
                forms::file_choice(ui, "scan to add", &files, &mut self.chosen)
            });
            if is_changed {
                match self.chosen.take() {
                    Some(file) => match self.waiting_at(desk, &file) {
                        Some(scan) => self.choose(scan),
                        None => self.suggest(file),
                    },
                    None => self.name.clear(),
                }
            }
            let chosen = self.chosen.as_deref();
            let is_named = chosen.is_some_and(|file| self.waiting_at(desk, file).is_some());
            ui.add_enabled_ui(!is_named, |ui| {
                ui_kit::text_row(ui, "Name", &mut self.name, "Name in the part");
            });
            other = forms::choice(ui, "Align By", placing, &Placing::ALL, Placing::name);
        });
        forms::note(
            ui,
            match placing {
                Placing::Automatic => {
                    "Finds its place by the markers on the plate and by its shape. You may move \
                     the part between scans."
                }
                Placing::Places => {
                    "For a part that looks the same from several sides, such as a profile: shows \
                     every place where the scan fits, and you choose the right one."
                }
                Placing::ThreePoints => {
                    "When it finds no place by itself: click the same three places on the new \
                     scan and on the part. They are asked for after OK."
                }
            },
        );
        other
    }

    /// The scan of the part without a place that has this file.
    fn waiting_at(&self, desk: &Desk, file: &Path) -> Option<NewScan> {
        let mut waiting = desk.waiting().iter();
        waiting.find(|scan| scan.file == file).cloned()
    }

    /// Adds the chosen scan. `None` until everything is filled in.
    pub fn add_command(&self, desk: &Desk, placing: Placing) -> Option<PartCommand> {
        let scan = self.new_scan().filter(|_| self.is_free(desk))?;
        match placing {
            Placing::Automatic => Some(PartCommand::AddScan(scan)),
            // There must be something to fit it to.
            Placing::Places | Placing::ThreePoints if desk.scans().is_empty() => None,
            Placing::Places => Some(PartCommand::FindPlaces(scan)),
            Placing::ThreePoints => Some(PartCommand::ReadToClick(scan)),
        }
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

    pub fn face_rows(&mut self, ui: &mut Ui, desk: &Desk) {
        let is_free = self.is_free(desk);
        self.faces.rows(ui, is_free);
    }

    /// Puts the clicked faces on their planes. `None` until enough are clicked.
    pub fn face_command(&self, desk: &Desk) -> Option<PartCommand> {
        let origin = self.faces.origin(&to_axes(desk))?;
        self.is_free(desk)
            .then_some(PartCommand::OriginFromFaces(origin))
    }

    pub fn symmetry_rows(&mut self, ui: &mut Ui) {
        let SymmetryOrigin { pose, height } = &mut self.symmetry;
        let poses = [Pose::Lying, Pose::Standing];
        let name = |pose| match pose {
            Pose::Lying => "Largest Face Down",
            Pose::Standing => "Long Side Up",
        };
        *pose = forms::choice(ui, "Position", *pose, &poses, name).unwrap_or(*pose);
        let heights = [HeightZero::Bottom, HeightZero::SymmetryPlane];
        let name = |height| match height {
            HeightZero::Bottom => "At the Bottom",
            HeightZero::SymmetryPlane => "Half Way Up",
        };
        *height = forms::choice(ui, "Zero Height", *height, &heights, name).unwrap_or(*height);
        forms::note(
            ui,
            "Finds the planes that the part is symmetric about and puts the coordinate planes \
             there. The whole surface counts, so this is good for profiles and other parts with \
             small or badly scanned ends.",
        );
    }

    pub fn symmetry_command(&self) -> PartCommand {
        PartCommand::OriginFromSymmetry(self.symmetry)
    }

    pub fn merge_rows(&mut self, ui: &mut Ui) {
        ui_kit::row(ui, "Point Spacing", |ui| {
            let field = egui::DragValue::new(&mut self.spacing).speed(0.01);
            ui.add(field.range(Spacing::LIMITS).suffix(" mm"))
        });
        forms::note(
            ui,
            "All scans are joined into one body with less noise and evenly spaced points. It is \
             still a point cloud, not a mesh. The scans don't change, and the body is calculated \
             again when you add or take out a scan. To undo it, use Delete Merge.",
        );
    }

    /// Joins the scans as the form says.
    pub fn merge_command(&self) -> Option<PartCommand> {
        let spacing = Spacing::new(self.spacing)?;
        Some(PartCommand::Merge(Merge { spacing }))
    }

    /// The 3D view. Two beside each other while three points are clicked.
    /// `picks_faces` while the card for aligning to faces is open.
    pub fn view(
        &mut self,
        ui: &mut Ui,
        desk: &Desk,
        area: Rect,
        mouse: Mouse,
        guides: Guides,
        picks_faces: bool,
    ) -> Option<PartCommand> {
        if !self.is_placing() {
            let response = self.part_view(ui, desk, area, mouse, guides);
            if picks_faces && self.is_free(desk) {
                self.pick_faces(ui, desk, area, &response);
            }
            return None;
        }
        let bar = Rect::from_min_size(area.min, egui::vec2(area.width(), CLICK_BAR));
        let area = area.with_min_y(bar.bottom());
        ui.painter().rect_filled(bar, 0.0, Tokens::get().panel);
        let inside = egui::UiBuilder::new().max_rect(bar.shrink(6.0));
        let command = ui
            .scope_builder(inside, |ui| self.placing_bar(ui, desk))
            .inner;
        if self.clicking.is_none() {
            self.part_view(ui, desk, area, mouse, guides);
            return command;
        }
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        let width = (area.width() - GAP) / 2.0;
        let half = |left: f32| {
            let corner = egui::pos2(left, area.top());
            Rect::from_min_size(corner, egui::vec2(width, area.height()))
        };
        self.new_scan_view(ui, half(area.left()), mouse);
        self.part_view(ui, desk, half(area.right() - width), mouse, Guides::NONE);
        command
    }

    fn pick_faces(&mut self, ui: &Ui, desk: &Desk, area: Rect, response: &egui::Response) {
        let to_axes = to_axes(desk);
        let placement = self.placement();
        // The second click of a double click shows everything.
        if !response.double_clicked() {
            let clouds: Vec<_> = self.visible().collect();
            let place = clicked_point(response, area, &self.camera, &placement, &clouds);
            if let Some(place) = place {
                self.faces.click(place, &to_axes);
            }
        }
        let places = self.faces.places(&to_axes).into_iter();
        let places: Vec<_> = places.map(|p| placement * p.cast::<f32>()).collect();
        draw_picks(ui, area, &self.camera, places.iter());
    }

    fn placing_bar(&mut self, ui: &mut Ui, desk: &Desk) -> Option<PartCommand> {
        let is_free = !self.is_working(desk);
        let Some(choosing) = &mut self.choosing else {
            return self.click_bar(ui, desk);
        };
        match choosing.bar(ui, is_free) {
            Pressed::Nothing => None,
            Pressed::Use(command) => Some(command),
            Pressed::Cancel => {
                self.choosing = None;
                None
            }
        }
    }

    fn click_bar(&mut self, ui: &mut Ui, desk: &Desk) -> Option<PartCommand> {
        let is_free = !self.is_working(desk);
        let clicking = self.clicking.as_mut()?;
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
        let command = matches.map(|m| PartCommand::AddByPoints(clicking.scan.clone(), m));
        if is_over {
            self.clicking = None;
        }
        command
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
        if let Some(place) = clicked_point(
            &response,
            area,
            camera,
            &Isometry3::identity(),
            &[&clicking.shown],
        ) {
            clicking.picks.add(Side::New, place);
        }
        draw_picks(ui, area, camera, clicking.picks.on(Side::New));
        let title = format!("New scan: {}", clicking.scan.name);
        draw_title(ui, area, &title);
    }

    fn part_view(
        &mut self,
        ui: &mut Ui,
        desk: &Desk,
        area: Rect,
        mouse: Mouse,
        guides: Guides,
    ) -> egui::Response {
        let mut camera = self.camera;
        let placement = self.placement();
        let new = self.choosing.iter().map(Choosing::shown);
        let clouds: Vec<_> = self.visible().chain(new).collect();
        let is_empty = clouds.iter().all(|shown| shown.cloud.is_empty());
        let scene = Scene {
            place: Place::Main,
            clouds: clouds.clone(),
            markers: Vec::new(),
            placement,
            guides,
            mouse,
        };
        let response = scene.show(ui, area, &mut camera);
        let is_clicking = self.clicking.is_some();
        let clicked =
            is_clicking.then(|| clicked_point(&response, area, &camera, &placement, &clouds));
        self.camera = camera;
        if let Some(clicking) = &mut self.clicking {
            if let Some(place) = clicked.flatten() {
                clicking.picks.add(Side::Part, place);
            }
            draw_picks(ui, area, &camera, clicking.picks.on(Side::Part));
            draw_title(ui, area, "The part so far");
            return response;
        }
        if wants_everything(&response) {
            self.show_all();
        }
        if is_empty {
            let text = if self.is_working(desk) {
                "Loading..."
            } else if self.scans.is_empty() {
                "Add the first scan with Add Scan above"
            } else if self.steps_done(desk) == 0 {
                "Before the first step. Drag the marker of the history to the right"
            } else {
                "Everything is hidden"
            };
            draw_message(ui, area, text);
        }
        response
    }

    /// For the status bar.
    pub fn status(&self, desk: &Desk) -> String {
        let count: usize = self.visible().map(|shown| shown.cloud.len()).sum();
        let work = if self.is_working(desk) {
            "Working... "
        } else {
            ""
        };
        let step = match &self.rolled_back {
            Some(rolled_back) => {
                let (count, all) = (rolled_back.count, steps(desk).len());
                format!(". Back at step {count} of {all}, the later ones are kept")
            }
            None => String::new(),
        };
        format!("{work}{} points shown{step}", with_spaces(count))
    }
}

/// The name of the open part.
pub fn name(desk: &Desk) -> Option<String> {
    Some(desk.folder()?.file_name()?.to_string_lossy().into_owned())
}

pub fn steps(desk: &Desk) -> Vec<Line> {
    timeline::steps(desk.scans(), desk.own_axes().is_some(), desk.merge())
}

/// Moves the part from the axes of its first scan to where it is shown.
fn to_axes(desk: &Desk) -> Isometry3<f64> {
    desk.own_axes().unwrap_or_else(Isometry3::identity)
}

/// The point under the mouse, when it was clicked. Hidden points don't count.
/// `placement` moves the clouds, but not the point that is returned.
fn clicked_point(
    view: &egui::Response,
    area: Rect,
    camera: &Camera,
    placement: &Isometry3<f32>,
    clouds: &[&Shown],
) -> Option<Point3<f32>> {
    let clicked = view.clicked().then(|| view.interact_pointer_pos());
    let clicked = clicked.flatten()? - area.min;
    let points = clouds.par_iter().flat_map(|shown| {
        let style = shown.style();
        let dots = shown.drawing.dots.par_iter().map(|dot| &dot.position);
        dots.filter(move |position| style.keeps(position))
    });
    let matrix = camera.matrix(area.aspect_ratio()) * placement.to_homogeneous();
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

/// Whether Windows accepts it as the name of one folder.
fn is_file_name(name: &str) -> bool {
    let is_allowed = |c: char| !c.is_control() && !r#"<>:"/\|?*"#.contains(c);
    !name.is_empty() && !name.ends_with('.') && name.chars().all(is_allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_scan_does_not_cover_the_merged_body() {
        let mut panel = PartPanel::new(egui::Context::default());
        let scans = ["one".to_owned()];
        panel.hide_merged(scans.iter());
        assert!(panel.hidden.is_empty(), "separate scans are all visible");
        panel.show_only(&BodyId::Merged);
        panel.hide_merged(scans.iter());
        assert!(panel.hidden.contains("one"));
        panel.show_scans();
        assert!(panel.hidden.is_empty());
    }

    #[test]
    fn a_part_name_can_not_leave_its_folder() {
        for bad in ["", "..", ".", "a/b", r"a\b", "C:", "what?", "end."] {
            assert!(!is_file_name(bad), "{bad}");
        }
        assert!(is_file_name("Bust 2.1 (März)"));
    }
}
