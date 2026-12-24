//! The window: the bars, the Browser and the cards around the 3D view.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use device_api::{Button, Scanners};
use eframe::egui::{self, Align2, Id, Rect, Ui, vec2};
use eframe::egui_wgpu::{RenderState, depth_format_from_bits};
use engine::library::{self, Entry, Kind};
use engine::{Controller, Message, Phase, Source, Table};
use fusion::Cloud;
use nalgebra::Point3;
use scanning::Progress;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, SHELL_GAP, window_chrome};
use turntable::{Connect, Status};

use crate::browser_panel::{
    Action, BrowserPanel, Choice, Feature, Item, Line, Owner, bodies_line, origin_lines,
};
use crate::buttons::{Dial, Reaction, Remote, react};
use crate::camera::{Camera, Side};
use crate::camera_panel::CameraPanel;
use crate::cloud_view::Uploader;
use crate::commands::{BodyId, Card, Command};
use crate::mouse::{Motion, Mouse, Preset};
use crate::part_panel::{PartPanel, draw_message};
use crate::preferences::Preferences;
use crate::preparing::{Preparing, wake};
use crate::ribbon::{self, Group, Ribbon, Tab, Tool};
use crate::scan_scene::ScanScene;
use crate::scan_strip::{self, Strip};
use crate::scene::Drawing;
use crate::status_bar::{self, with_spaces};
use crate::timeline::{self, Timeline};
use crate::turntable_panel::TurntablePanel;
use crate::{
    DEPTH_BITS, cloud_card, distance_gauge, forms, look, navigation, scan_card, title_bar,
    tracking_warning,
};

pub struct Viewer {
    scans: Vec<Entry>,
    recordings: Vec<Entry>,
    parts: Vec<Entry>,
    /// The saved scan on screen.
    path: Option<PathBuf>,
    controller: Controller,
    /// The finished or opened scan, on its way to the graphics card.
    preparing: Preparing<Arc<Cloud>, (Drawing, Vec<Point3<f32>>)>,
    table: Table,
    turntable: TurntablePanel,
    part: PartPanel,
    /// For the simulated buttons. The controller has one for the real ones.
    remote: Remote,
    presses: Receiver<Button>,
    dial: Dial,
    scan: ScanScene,
    /// Only for new scans.
    progress: Option<Progress>,
    camera_panel: CameraPanel,
    shows_cameras: bool,
    /// The 3D view shows the part instead of the scan.
    shows_part: bool,
    ribbon: Ribbon,
    browser: BrowserPanel,
    timeline: Timeline,
    card: Option<Card>,
    preferences: Preferences,
    /// The chosen tool of the navigation bar.
    tool: Option<Motion>,
    uploader: Uploader,
    graphics_card: String,
}

impl Viewer {
    pub fn new(
        context: &eframe::CreationContext<'_>,
        scanners: Arc<dyn Scanners>,
        connect_turntable: Connect,
        file: Option<PathBuf>,
        problem: Option<anyhow::Error>,
    ) -> Result<Self, &'static str> {
        let render: &RenderState = context
            .wgpu_render_state
            .as_ref()
            .ok_or("the graphics card is not available")?;
        let depth_format =
            depth_format_from_bits(DEPTH_BITS, 0).ok_or("the depth setting is not supported")?;
        let preferences = Preferences::load();
        look::install(&context.egui_ctx, preferences.is_dark);
        let (remote, presses) = Remote::new(context.egui_ctx.clone());
        let mut viewer = Self {
            scans: Vec::new(),
            recordings: Vec::new(),
            parts: Vec::new(),
            path: None,
            controller: Controller::new(wake(&context.egui_ctx), scanners, {
                let remote = remote.clone();
                move |button| remote.press(button)
            }),
            preparing: Preparing::new(context.egui_ctx.clone(), |cloud| {
                (Drawing::new(&cloud, 0.0), cloud.markers.clone())
            }),
            table: Table::new(wake(&context.egui_ctx), connect_turntable),
            turntable: TurntablePanel::new(),
            part: PartPanel::new(context.egui_ctx.clone()),
            remote,
            presses,
            dial: Dial::Zoom,
            scan: ScanScene::new(),
            progress: None,
            camera_panel: CameraPanel::default(),
            shows_cameras: true,
            shows_part: false,
            ribbon: Ribbon::new(),
            browser: BrowserPanel::default(),
            timeline: Timeline::default(),
            card: None,
            preferences,
            tool: None,
            uploader: Uploader::new(render, depth_format),
            graphics_card: render.adapter.get_info().name,
        };
        viewer.refresh();
        if let Some(problem) = problem {
            viewer.controller.warn(format!("{problem:#}"));
        }
        if let Some(file) = file {
            viewer.open(file);
        }
        Ok(viewer)
    }

    fn refresh(&mut self) {
        for (kind, entries) in [
            (Kind::Scan, &mut self.scans),
            (Kind::Recording, &mut self.recordings),
            (Kind::Part, &mut self.parts),
        ] {
            let Some(folder) = library::find_folder(kind) else {
                continue;
            };
            match library::list(&folder, kind) {
                Ok(found) => *entries = found,
                Err(error) => {
                    let folder = folder.display();
                    let problem = format!("Could not list {folder}: {error}");
                    self.controller.warn(problem);
                }
            }
        }
    }

    /// Opens a saved scan or a part, or starts scanning from a recording.
    fn open(&mut self, path: PathBuf) {
        match Kind::of(&path) {
            Some(Kind::Scan) => {
                // Opening something else would end a running scan by accident.
                if self.controller.phase() == Phase::Ready && self.controller.open(path.clone()) {
                    self.clear();
                    self.shows_part = false;
                    self.path = Some(path);
                }
            }
            Some(Kind::Recording) => {
                if self.controller.phase() == Phase::Ready {
                    self.choose(Source::Recording(path));
                    self.start();
                }
            }
            Some(Kind::Part) => {
                self.part.open(path);
                self.show_part();
            }
            None => {
                let problem = "That is neither a PLY file nor a recording or a part";
                self.controller.warn(problem.to_owned());
            }
        }
    }

    fn show_part(&mut self) {
        self.shows_part = true;
        self.ribbon.tab = Tab::Part;
    }

    fn choose(&mut self, source: Source) {
        if self.controller.choose(source) {
            self.controller.stand_by();
            self.make_room();
        }
    }

    fn start(&mut self) {
        if self.controller.start() {
            self.show_new_scan();
        }
    }

    fn show_new_scan(&mut self) {
        self.make_room();
        self.table.scan_started(self.controller.source());
    }

    /// Whoever wants a new scan wants to see it, and not the part or what
    /// became of the scan before.
    fn make_room(&mut self) {
        self.shows_part = false;
        self.part.forget_notice();
        if self.card == Some(Card::AddScan) {
            self.card = None;
        }
        self.clear();
    }

    fn save(&mut self) {
        match self.controller.save(&library::home(Kind::Scan)) {
            Ok(path) if self.part.add_saved(path.clone()) => {
                self.refresh();
                // It is in the part now, and the view is free for the next one.
                self.clear();
                self.shows_part = true;
            }
            Ok(path) => {
                self.refresh();
                let place = path.display();
                self.controller.warn(format!(
                    "Saved {place}, but the part is busy. Add it later with Add Scan."
                ));
                self.path = Some(path);
            }
            Err(error) => {
                let problem = error.whole_text();
                self.controller.warn(format!("Could not save: {problem}"));
            }
        }
    }

    /// Empties the view for something new.
    fn clear(&mut self) {
        self.path = None;
        self.preparing.forget();
        self.scan.clear();
        self.progress = None;
        self.camera_panel.clear();
        if self.card == Some(Card::Body(BodyId::Scan)) {
            self.card = None;
        }
    }

    fn react_to_buttons(&mut self) {
        while let Ok(button) = self.presses.try_recv() {
            match react(button, &mut self.dial, &mut self.controller) {
                Reaction::None => {}
                Reaction::Started => self.show_new_scan(),
                Reaction::Zoom(steps) => {
                    self.camera().zoom_step(steps);
                    self.scan.follows = false;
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
                    self.scan.grow(&self.uploader, *update)
                }
                Message::Complete { cloud, .. } => {
                    self.preparing.add(cloud);
                    Ok(())
                }
                Message::Lost(_) | Message::Failed(_) => Ok(()),
            };
            if let Err(error) = result {
                self.controller.stop();
                self.controller.warn(error.to_string());
            }
        }
        while let Some(ready) = self.preparing.next() {
            let problem = match ready {
                Ok((drawing, markers)) => {
                    let result = self.scan.complete(&self.uploader, drawing, markers);
                    result.err().map(|error| error.to_string())
                }
                Err(stopped) => Some(stopped.to_string()),
            };
            if let Some(problem) = problem {
                self.controller.warn(problem);
            }
        }
    }

    fn is_part_shown(&self) -> bool {
        self.shows_part && self.part.is_open()
    }

    /// The camera of the 3D view that is shown.
    fn camera(&mut self) -> &mut Camera {
        if self.is_part_shown() {
            self.part.camera()
        } else {
            &mut self.scan.camera
        }
    }

    fn show_all(&mut self) {
        if self.is_part_shown() {
            self.part.show_all();
        } else {
            self.scan.show_all();
        }
    }

    fn run(&mut self, command: Command, context: &egui::Context) {
        match command {
            Command::NewScan => self.choose(Source::Scanner),
            Command::Start if self.controller.phase() == Phase::Paused => self.controller.resume(),
            Command::Start => self.start(),
            Command::Pause => self.controller.pause(),
            Command::Stop => self.controller.stop(),
            Command::Save => self.save(),
            Command::Press(button) => self.remote.press(button),
            Command::UseTurntable => self.table.use_or_not(),
            Command::StopTurntable => self.table.stop(),
            Command::Toggle(card) => {
                self.card = (self.card.as_ref() != Some(&card)).then_some(card);
            }
            Command::ClosePart => {
                self.part.close();
                self.card = None;
            }
            Command::MergeBodies => {
                self.shows_part = true;
                self.part.edit_merge();
                let is_new = self.part.merge_if_separate();
                let is_open = self.card == Some(Card::Merge);
                self.card = (is_new || !is_open).then_some(Card::Merge);
            }
            Command::AlignOrigin => {
                self.shows_part = true;
                self.part.align_origin();
            }
            Command::ResetOrigin => {
                self.shows_part = true;
                self.part.reset_origin();
            }
            Command::ShowPartScans => {
                self.shows_part = true;
                self.part.show_scans();
            }
            Command::ShowMergedBody => {
                self.shows_part = true;
                self.part.show_only(&BodyId::Merged);
            }
            Command::LookFrom(side) => self.camera().look_from(side),
            Command::Fit => self.show_all(),
            Command::ToggleMarkers => {
                self.scan.are_markers_visible = !self.scan.are_markers_visible;
                if self.scan.follows {
                    self.scan.show_all();
                }
            }
            Command::ToggleCameras => self.shows_cameras = !self.shows_cameras,
            Command::ToggleGrid => {
                let shows_grid = !self.preferences.shows_grid;
                self.prefer(Preferences {
                    shows_grid,
                    ..self.preferences
                });
            }
            Command::ToggleOrigin => {
                let shows_origin = !self.preferences.shows_origin;
                self.prefer(Preferences {
                    shows_origin,
                    ..self.preferences
                });
            }
            Command::ToggleTheme => {
                let is_dark = !self.preferences.is_dark;
                look::set_dark(context, is_dark);
                self.prefer(Preferences {
                    is_dark,
                    ..self.preferences
                });
            }
        }
    }

    fn prefer(&mut self, preferences: Preferences) {
        self.preferences = preferences;
        if let Err(error) = preferences.save() {
            let problem = format!("Could not save the preferences: {error:#}");
            self.controller.warn(problem);
        }
    }

    fn groups(&self) -> Vec<Group> {
        match self.ribbon.tab {
            Tab::Scan => self.scan_groups(),
            Tab::Part => self.part_groups(),
            Tab::View => self.view_groups(),
        }
    }

    /// A button that opens a card.
    fn card_tool(&self, card: Card, label: &'static str, icon: &'static str) -> Tool {
        let is_open = self.card.as_ref() == Some(&card);
        Tool::new(Command::Toggle(card), label, icon).on(is_open)
    }

    fn scan_groups(&self) -> Vec<Group> {
        let phase = self.controller.phase();
        let is_ready = phase == Phase::Ready;
        let source = self.controller.source();
        let start = if phase == Phase::Paused {
            "Resume"
        } else {
            "Start"
        };
        let can_start = phase == Phase::Paused || (is_ready && source.is_some());
        let is_active = matches!(phase, Phase::Scanning | Phase::Paused);
        let press = |button, label, icon| Tool::new(Command::Press(button), label, icon);
        vec![
            Group {
                name: "Prepare",
                tools: vec![
                    Tool::new(Command::NewScan, "New Scan", "new_scan").enabled(is_ready),
                    self.card_tool(Card::Scan, "Laser Settings", "settings")
                        .enabled(source.is_some()),
                ],
            },
            Group {
                name: "Scan",
                tools: vec![
                    Tool::new(Command::Start, start, "play").enabled(can_start),
                    Tool::new(Command::Pause, "Pause", "pause").enabled(phase == Phase::Scanning),
                    Tool::new(Command::Stop, "Stop", "stop").enabled(is_active),
                    Tool::new(Command::Save, "Save", "save").enabled(self.controller.can_save()),
                ],
            },
            Group {
                name: "Turntable",
                tools: vec![
                    Tool::new(Command::UseTurntable, "Use Turntable", "turntable")
                        .enabled(is_ready)
                        .on(self.table.is_used()),
                    self.card_tool(Card::Turntable, "Move Table", "orbit"),
                ],
            },
            Group {
                name: "Scanner Buttons",
                tools: vec![
                    press(Button::Play, "Play", "remote"),
                    press(Button::Mode, "Mode", "refresh"),
                    press(Button::Plus, "Plus", "plus"),
                    press(Button::Minus, "Minus", "minus"),
                ],
            },
        ]
    }

    fn part_groups(&self) -> Vec<Group> {
        let is_free = self.part.is_free();
        let has_merged = self.part.has_merged_body() && !self.part.is_clicking();
        let shows_merged = self.part.is_merged_visible();
        vec![
            Group {
                name: "Part",
                tools: vec![
                    self.card_tool(Card::NewPart, "New Part", "new"),
                    Tool::new(Command::ClosePart, "Close Part", "close").enabled(is_free),
                ],
            },
            Group {
                name: "Build",
                tools: vec![
                    self.card_tool(Card::AddScan, "Add Scan", "add_scan")
                        .enabled(is_free),
                    Tool::new(Command::MergeBodies, "Merge Bodies", "merge")
                        .enabled(is_free && self.part.has_scans())
                        .on(self.card == Some(Card::Merge)),
                ],
            },
            Group {
                name: "Origin",
                tools: vec![
                    Tool::new(Command::AlignOrigin, "Align Origin", "origin")
                        .enabled(is_free && self.part.has_scans()),
                    Tool::new(Command::ResetOrigin, "Reset Origin", "origin_reset")
                        .enabled(is_free && self.part.has_own_axes()),
                ],
            },
            Group {
                name: "Show",
                tools: vec![
                    Tool::new(Command::ShowPartScans, "Scans", "layers")
                        .enabled(is_free)
                        .on(is_free && self.part.are_scans_visible()),
                    Tool::new(Command::ShowMergedBody, "Merged Body", "merged")
                        .enabled(has_merged)
                        .on(shows_merged),
                ],
            },
        ]
    }

    fn view_groups(&self) -> Vec<Group> {
        let look = |side, label, icon| Tool::new(Command::LookFrom(side), label, icon);
        vec![
            Group {
                name: "Look From",
                tools: vec![
                    look(Side::Corner, "Home", "view_corner"),
                    look(Side::Top, "Top", "view_top"),
                    look(Side::Front, "Front", "view_front"),
                    look(Side::Right, "Right", "view_right"),
                    Tool::new(Command::Fit, "Fit", "fit"),
                ],
            },
            Group {
                name: "Show",
                tools: vec![
                    Tool::new(Command::ToggleMarkers, "Markers", "markers")
                        .on(self.scan.are_markers_visible),
                    Tool::new(Command::ToggleCameras, "Camera Images", "camera")
                        .on(self.shows_cameras),
                    Tool::new(Command::ToggleGrid, "Grid", "grid").on(self.preferences.shows_grid),
                    Tool::new(Command::ToggleOrigin, "Origin", "axes")
                        .on(self.preferences.shows_origin),
                ],
            },
            Group {
                name: "Window",
                tools: vec![
                    Tool::new(Command::ToggleTheme, "Dark Theme", "theme")
                        .on(self.preferences.is_dark),
                    self.card_tool(Card::Preferences, "Preferences", "settings"),
                ],
            },
        ]
    }

    fn scan_name(&self) -> Option<String> {
        if let Some(path) = &self.path {
            return Some(path.file_stem()?.to_string_lossy().into_owned());
        }
        match self.controller.source()? {
            Source::Scanner => Some("New Scan".to_owned()),
            Source::Recording(folder) => Some(folder.file_name()?.to_string_lossy().into_owned()),
        }
    }

    fn document(&self) -> String {
        let name = if self.is_part_shown() {
            self.part.name()
        } else {
            self.scan_name()
        };
        name.unwrap_or_else(|| "Nothing open".to_owned())
    }

    fn lines(&self) -> Vec<Line> {
        let is_part_shown = self.is_part_shown();
        let mut lines = Vec::new();
        if let Some(name) = self.scan_name() {
            lines.push(Line {
                folds: Some(true),
                is_shown: Some(!is_part_shown),
                ..Line::new(Item::Scan, 0, name, "scanner")
            });
            lines.extend(origin_lines(Owner::Scan, &self.preferences));
            if let Some(count) = self.scan.len() {
                let is_folder_visible = self.scan.is_folder_visible;
                lines.push(bodies_line(Owner::Scan, is_folder_visible));
                lines.push(Line {
                    eye: Some(self.scan.is_cloud_visible),
                    is_dimmed: !is_folder_visible,
                    count: with_spaces(count),
                    menu: vec![Action::EditBody],
                    ..Line::new(Item::Body(BodyId::Scan), 2, "Points", "point")
                });
            }
            if !self.scan.markers.is_empty() {
                lines.push(Line {
                    eye: Some(self.scan.are_markers_visible),
                    count: self.scan.markers.len().to_string(),
                    ..Line::new(Item::Markers, 1, "Markers", "markers")
                });
            }
        }
        lines.extend(self.part.lines(is_part_shown, &self.preferences));
        let saved = |path: &PathBuf| Item::SavedScan(path.clone());
        let mut actions = vec![Action::Open];
        if self.part.is_free() {
            actions.push(Action::AddToPart);
        }
        let folder = (Item::SavedScans, "Saved Scans", true);
        lines.extend(folder_lines(folder, &self.scans, "point", saved, &actions));
        let recording = |path: &PathBuf| Item::Recording(path.clone());
        let folder = (Item::Recordings, "Recordings", false);
        let open = [Action::Open];
        lines.extend(folder_lines(
            folder,
            &self.recordings,
            "recording",
            recording,
            &open,
        ));
        let part = |path: &PathBuf| Item::SavedPart(path.clone());
        let folder = (Item::SavedParts, "Parts", true);
        lines.extend(folder_lines(folder, &self.parts, "part", part, &open));
        lines
    }

    fn react_to_browser(&mut self, choice: Choice) {
        match choice {
            Choice::Open(item) => self.open_item(item),
            Choice::Eye(Item::Body(BodyId::Scan), is_visible) => {
                self.scan.is_cloud_visible = is_visible;
            }
            Choice::Eye(Item::Bodies(Owner::Scan), is_visible) => {
                self.scan.is_folder_visible = is_visible;
            }
            Choice::Eye(Item::Origin(_), shows_origin) => self.prefer(Preferences {
                shows_origin,
                ..self.preferences
            }),
            Choice::Eye(Item::OriginPart(_, item), is_open) => self.prefer(Preferences {
                origin_eyes: self.preferences.origin_eyes.with(item, is_open),
                ..self.preferences
            }),
            Choice::Eye(Item::Markers, is_visible) => self.scan.are_markers_visible = is_visible,
            Choice::Eye(item, is_visible) => self.part.set_visible(&item, is_visible),
            Choice::Show(item) => self.shows_part = item == Item::Part,
            Choice::RollTo(count) => self.part.roll_to(count),
            Choice::Menu(item, action) => match (action, item) {
                (Action::Open | Action::EditBody | Action::EditFeature, item) => {
                    self.open_item(item);
                }
                (Action::DeleteFeature, Item::Feature(feature)) => {
                    self.shows_part = true;
                    match feature {
                        Feature::AlignOrigin => self.part.reset_origin(),
                        Feature::Merge => self.part.delete_merge(),
                    }
                }
                (Action::ShowOnly, Item::Body(id)) => {
                    self.shows_part = true;
                    self.part.show_only(&id);
                }
                (Action::AddToPart, Item::SavedScan(path)) => {
                    self.part.suggest(path);
                    self.show_part();
                    self.card = Some(Card::AddScan);
                }
                (Action::TakeOut, Item::Body(BodyId::OfPart(name))) => self.part.take_out(name),
                (Action::ClosePart, _) => self.part.close(),
                (Action::Refresh, _) => self.refresh(),
                (
                    Action::ShowOnly | Action::AddToPart | Action::TakeOut | Action::DeleteFeature,
                    _,
                ) => {}
            },
        }
    }

    fn open_item(&mut self, item: Item) {
        match item {
            Item::Body(id) => self.card = Some(Card::Body(id)),
            Item::SavedScan(path) | Item::Recording(path) | Item::SavedPart(path) => {
                self.open(path)
            }
            Item::Feature(Feature::Merge) => {
                self.part.edit_merge();
                self.card = Some(Card::Merge);
            }
            Item::Scan
            | Item::Feature(Feature::AlignOrigin)
            | Item::Markers
            | Item::Origin(_)
            | Item::OriginPart(..)
            | Item::Bodies(_)
            | Item::Part
            | Item::SavedScans
            | Item::Recordings
            | Item::SavedParts => {}
        }
    }

    /// The open form, below the compass.
    fn show_card(&mut self, context: &egui::Context, view: Rect) {
        let Some(card) = self.card.clone() else {
            return;
        };
        let (icon, title) = match &card {
            Card::Scan => ("settings", "Laser Settings"),
            Card::Turntable => ("turntable", "Turntable"),
            Card::NewPart => ("new", "New Part"),
            Card::AddScan => ("add_scan", "Add Scan"),
            Card::Merge => ("merge", "Merge Bodies"),
            Card::Body(_) => ("point", "Edit Point Cloud"),
            Card::Preferences => ("settings", "Preferences"),
        };
        let corner = view.right_top() + vec2(-SHELL_GAP, navigation::COMPASS_ROOM);
        // Another id for another width, so that it stays at the edge of the view.
        let id = Id::unique(("card", title, view.right() as i32));
        let window = ui_kit::Window::new(id, icon, title).placed(Align2::RIGHT_TOP, corner);
        let mut is_done = false;
        let is_closed = window.show_body(context, |ui| match &card {
            Card::Scan => scan_card::rows(ui, &mut self.controller),
            Card::Turntable => self.turntable.rows(ui, &mut self.table),
            Card::NewPart => {
                if self.part.new_part_rows(ui) {
                    self.show_part();
                    is_done = true;
                }
            }
            Card::AddScan => {
                self.part.add_rows(ui, &self.scans);
                // The places are clicked where the card is.
                is_done = self.part.is_clicking();
            }
            Card::Merge => self.part.merge_rows(ui),
            Card::Body(id) => {
                let shown = match id {
                    BodyId::Scan => self.scan.shown.as_mut(),
                    id => self.part.cloud(id),
                };
                match shown {
                    Some(shown) => cloud_card::rows(ui, cloud_name(id), shown),
                    None => forms::note(ui, "This cloud is being read or is gone."),
                }
            }
            Card::Preferences => self.preference_rows(ui),
        });
        if is_closed || is_done {
            self.card = None;
        }
    }

    fn preference_rows(&mut self, ui: &mut Ui) {
        let current = self.preferences.mouse;
        let mouse = forms::choice(ui, "Mouse", current, &Preset::ALL, Preset::name);
        if let Some(mouse) = mouse {
            self.prefer(Preferences {
                mouse,
                ..self.preferences
            });
        }
        forms::note(
            ui,
            "The wheel zooms at the pointer. Ctrl and the left button always orbit. A double \
             click shows everything.",
        );
        for (key, label, is_on, command) in [
            (
                "theme",
                "Dark Theme",
                self.preferences.is_dark,
                Command::ToggleTheme,
            ),
            (
                "grid",
                "Grid",
                self.preferences.shows_grid,
                Command::ToggleGrid,
            ),
            (
                "origin",
                "Origin",
                self.preferences.shows_origin,
                Command::ToggleOrigin,
            ),
        ] {
            if ui_kit::checkbox_row(ui, key, label, is_on) {
                self.run(command, ui.ctx());
            }
        }
        ui_kit::value_row(ui, "Graphics", &self.graphics_card);
    }

    fn view(&mut self, ui: &mut Ui, view: Rect) {
        let mouse = Mouse {
            preset: self.preferences.mouse,
            tool: self.tool,
        };
        let guides = self.preferences.guides();
        if self.is_part_shown() {
            self.part.view(ui, view, mouse, guides);
            if self.part.is_clicking() {
                return;
            }
        } else {
            let is_scanning = self.controller.phase() == Phase::Scanning;
            self.scan.view(ui, view, mouse, guides, is_scanning);
            if self.scan.is_empty() {
                draw_message(ui, view, self.empty_text());
            }
            if let (true, Some(progress)) = (is_scanning, &self.progress) {
                let free = Rect::from_min_max(
                    view.min + vec2(0.0, scan_strip::ROOM),
                    view.max - vec2(0.0, navigation::bar_room()),
                );
                let range = self.controller.range();
                let working = self.controller.model().working_distance();
                distance_gauge::draw(ui.painter(), free, progress, &range, &working);
                tracking_warning::draw(ui.painter(), free, progress);
            }
        }
        let before = *self.camera();
        let mut camera = before;
        navigation::show_compass(ui, view, &mut camera);
        *self.camera() = camera;
        self.scan.follows &= self.is_part_shown() || camera == before;
        let command = navigation::show_bar(ui, view, &mut self.tool);
        if let Some(command) = command {
            self.run(command, ui.ctx());
        }
    }

    fn empty_text(&self) -> &'static str {
        let is_hidden = self.scan.len().is_some_and(|count| count > 0);
        match (self.controller.phase(), self.controller.source()) {
            _ if is_hidden => "Everything is hidden",
            (Phase::Scanning, _) => "Waiting for the first points...",
            (Phase::Paused, _) => "Paused before the first points",
            (Phase::Finishing, _) => "Finishing...",
            (Phase::Ready, _) if self.controller.is_loading() || self.preparing.is_working() => {
                "Loading..."
            }
            (Phase::Ready, Some(_)) if self.controller.is_on_standby() => {
                "Press Start here, or Play on the scanner"
            }
            (Phase::Ready, Some(_)) => "Press Start to scan",
            (Phase::Ready, None) if self.path.is_some() => "There are no points to show",
            (Phase::Ready, None) => "Press New Scan above, or open something in the Browser",
        }
    }

    fn strip(&self) -> Strip<'_> {
        let notices = self.controller.notice().into_iter();
        Strip {
            phase: self.controller.phase(),
            laser: self.controller.laser_light(),
            is_table_moving: self.table.is_moving(),
            notices: notices.chain(self.part.notice()).collect(),
        }
    }

    fn status(&self) -> Vec<status_bar::Part> {
        use status_bar::Kind::{Plain, Warning};
        let phase = self.controller.phase();
        let mut parts = Vec::new();
        if self.is_part_shown() {
            parts.push((self.part.status(), Plain));
        } else {
            if let Some(count) = self.scan.len() {
                parts.push((format!("{} points", with_spaces(count)), Plain));
            }
            if let Some(progress) = &self.progress {
                let found = self.scan.markers.len();
                parts.extend(status_bar::scan_parts(progress, found, phase));
            }
        }
        if let Some((text, is_good)) = table_connection(&self.table) {
            let kind = if is_good { Plain } else { Warning };
            parts.push((text.to_owned(), kind));
        }
        if self.ribbon.tab == Tab::Scan {
            let dial = self.dial.name();
            parts.push((format!("Plus and Minus change the {dial}"), Plain));
        }
        parts
    }
}

/// For the status bar, while a scan would use the table.
fn table_connection(table: &Table) -> Option<(&'static str, bool)> {
    table.is_used().then(|| match table.status() {
        Some(Status::Connecting) => ("Turntable: connecting...", true),
        Some(Status::Connected(_)) => ("Turntable connected", true),
        Some(Status::Ended(_)) | None => ("Turntable not connected", false),
    })
}

fn cloud_name(id: &BodyId) -> &str {
    match id {
        BodyId::Scan => "New or opened scan",
        BodyId::Merged => "Merged body",
        BodyId::OfPart(name) => name,
    }
}

/// A folder of files as lines of the Browser. `folder` is the item, its name
/// and whether it is open at first.
fn folder_lines(
    folder: (Item, &str, bool),
    entries: &[Entry],
    icon: &'static str,
    item: impl Fn(&PathBuf) -> Item,
    actions: &[Action],
) -> Vec<Line> {
    let (folder, name, is_open) = folder;
    let first = Line {
        folds: Some(is_open),
        count: entries.len().to_string(),
        menu: vec![Action::Refresh],
        ..Line::new(folder, 0, name, "folder")
    };
    let files = entries.iter().map(|entry| Line {
        menu: actions.to_vec(),
        ..Line::new(item(&entry.path), 1, &entry.name, icon)
    });
    std::iter::once(first).chain(files).collect()
}

impl eframe::App for Viewer {
    /// Also runs while the window is hidden, so that the laser goes off when
    /// the turntable is done.
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        let tracked = self.progress.as_ref().map_or(0, |p| p.tracked);
        self.table.follow_scan(&mut self.controller, tracked);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.react_to_buttons();
        self.receive(ui.ctx());
        self.controller.check_standby();
        self.part.receive(&self.uploader);
        match self.part.take_added() {
            // The part can be a new one.
            Some(true) => self.refresh(),
            // The form has the scan, and three points can place it.
            Some(false) => {
                self.shows_part = true;
                self.card = Some(Card::AddScan);
            }
            None => {}
        }
        let is_closing = ui.input(|i| i.viewport().close_requested());
        if is_closing && !self.controller.may_close() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let dropped = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(path);
        }
        let context = ui.ctx().clone();
        let tokens = Tokens::get();
        let bar = |id, height| {
            let panel = egui::Panel::top(id).exact_size(height);
            panel.frame(egui::Frame::NONE).show_separator_line(false)
        };
        let mut commands = Vec::new();
        bar("title", title_bar::HEIGHT).show(ui, |ui| {
            let area = ui.max_rect();
            let can_save = self.controller.can_save();
            commands.extend(title_bar::show(ui, area, &self.document(), can_save));
        });
        bar("ribbon", ribbon::HEIGHT).show(ui, |ui| {
            let area = ui.max_rect();
            let groups = self.groups();
            commands.extend(self.ribbon.show(ui, area, &groups));
        });
        egui::Panel::bottom("status")
            .exact_size(status_bar::HEIGHT)
            .frame(
                egui::Frame::NONE
                    .fill(tokens.toolbar)
                    .inner_margin(vec2(10.0, 0.0)),
            )
            .show(ui, |ui| status_bar::show(ui, self.status()));
        if self.is_part_shown() {
            let steps = self.part.steps();
            let done = self.part.steps_done();
            let choice = egui::Panel::bottom("timeline")
                .exact_size(timeline::HEIGHT)
                .frame(
                    egui::Frame::NONE
                        .fill(tokens.timeline)
                        .inner_margin(vec2(10.0, 0.0)),
                )
                .show(ui, |ui| self.timeline.show(ui, &steps, done));
            if let Some(choice) = choice.inner {
                self.react_to_browser(choice);
            }
        }
        if self.shows_cameras && !self.camera_panel.is_empty() && !self.is_part_shown() {
            let is_live = self.controller.phase() == Phase::Scanning;
            egui::Panel::bottom("cameras")
                .resizable(true)
                .default_size(260.0)
                .min_size(120.0)
                .show(ui, |ui| self.camera_panel.ui(ui, is_live));
        }
        let mut area = Rect::NOTHING;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            area = ui.max_rect();
            self.view(ui, area);
        });
        // Both would cover the places to click.
        if !(self.is_part_shown() && self.part.is_clicking()) {
            for choice in self.browser.show(&context, area, &self.lines()) {
                self.react_to_browser(choice);
            }
            self.show_card(&context, area);
        }
        commands.extend(self.strip().show(&context, area));
        for command in commands {
            self.run(command, &context);
        }
        window_chrome::resize_zones(ui);
    }
}
