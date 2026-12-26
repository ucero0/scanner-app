//! The window: the bars, the Browser and the cards around the 3D view.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use device_api::{Button, LaserPattern, Scanners};
use eframe::egui::{self, Align2, Id, Rect, Ui, vec2};
use eframe::egui_wgpu::{RenderState, depth_format_from_bits};
use engine::library::{self, Entry, Kind};
use engine::{
    Adding, EngineError, Event, JoinNews, Method, Notice, PartCommand, Phase, Refusal, ScanCommand,
    Session, Source, Table, UpdateCommand,
};
use fusion::Cloud;
use nalgebra::Point3;
use recording::turn_of_result;
use scanning::{Progress, ShotUpdate};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, SHELL_GAP, window_chrome};
use turntable::{Connect, Status};
use update::{Staged, Updates};

use crate::browser_panel::{
    self, Action, BrowserPanel, Choice, CloudEntry, Contents, Feature, Item,
};
use crate::buttons::{Dial, Reaction, react};
use crate::camera::Camera;
use crate::camera_panel::CameraPanel;
use crate::closing::{Closing, Question};
use crate::cloud_view::Uploader;
use crate::commands::{BodyId, Card, Command, Placing};
use crate::deleting::{self, Answer, Deletion};
use crate::hd_panel::HdPanel;
use crate::last_scan::{self, LastScan};
use crate::mouse::{Motion, Mouse, Preset};
use crate::offers::Situation;
use crate::open_card::OpenCard;
use crate::part_panel::{self, PartPanel, draw_message};
use crate::preferences::Preferences;
use crate::preparing::{Preparing, wake};
use crate::ribbon::{self, Ribbon};
use crate::scan_scene::ScanScene;
use crate::scan_strip::{self, Strip};
use crate::scene::Drawing;
use crate::settings_file;
use crate::status_bar::{self, with_spaces};
use crate::timeline::{self, Timeline};
use crate::toolbar::Tab;
use crate::turntable_panel::TurntablePanel;
use crate::update_card::{self, UpdatePanel};
use crate::{
    DEPTH_BITS, cloud_card, distance_gauge, forms, look, navigation, scan_card, title_bar,
    tracking_warning,
};

const DISCARD_QUESTION: &str =
    "The last scan is not saved. Save it, or do the same again to discard it.";

const NEXT_TURN: &str = "The turn is done and the scan is paused. For another turn, tilt the table \
     or choose another object or method if you like, then press Resume. Stop ends the scan.";

pub struct Viewer {
    scans: Vec<Entry>,
    recordings: Vec<Entry>,
    parts: Vec<Entry>,
    /// The saved scan on screen.
    path: Option<PathBuf>,
    session: Session,
    /// A problem, a question or a confirmation for the user.
    notice: Option<Notice>,
    /// The user was asked whether the last scan may be lost. Doing the same
    /// again says yes.
    asks_to_discard: bool,
    closing: Closing,
    /// Several clouds, while the user is asked about them.
    deleting: Option<Deletion>,
    /// The finished or opened scan, on its way to the graphics card.
    preparing: Preparing<Arc<Cloud>, (Drawing, Vec<Point3<f32>>)>,
    turntable: TurntablePanel,
    hd: HdPanel,
    part: PartPanel,
    open_card: OpenCard,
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
    /// The scan settings that the next start gets.
    last_scan: LastScan,
    /// The chosen tool of the navigation bar.
    tool: Option<Motion>,
    uploader: Uploader,
    graphics_card: String,
    update: UpdatePanel,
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
        let session = Session::new(wake(&context.egui_ctx), scanners, connect_turntable);
        let hd = HdPanel::new();
        let last_scan = LastScan::new(&session, &hd, LaserPattern::Single);
        let mut viewer = Self {
            scans: Vec::new(),
            recordings: Vec::new(),
            parts: Vec::new(),
            path: None,
            session,
            notice: None,
            asks_to_discard: false,
            closing: Closing::No,
            deleting: None,
            preparing: Preparing::new(context.egui_ctx.clone(), |cloud| {
                (Drawing::new(&cloud, 0.0), cloud.markers.clone())
            }),
            turntable: TurntablePanel::new(),
            hd,
            part: PartPanel::new(context.egui_ctx.clone()),
            open_card: OpenCard::new(),
            dial: Dial::Zoom,
            scan: ScanScene::new(context.egui_ctx.clone()),
            progress: None,
            camera_panel: CameraPanel::default(),
            shows_cameras: true,
            shows_part: false,
            ribbon: Ribbon::new(),
            browser: BrowserPanel::default(),
            timeline: Timeline::default(),
            card: None,
            preferences,
            last_scan,
            tool: None,
            uploader: Uploader::new(render, depth_format),
            graphics_card: render.adapter.get_info().name,
            update: UpdatePanel::new(),
        };
        viewer.refresh();
        if let Some(problem) = problem {
            viewer.warn(format!("{problem:#}"));
        }
        viewer.restore_last_scan();
        if let Some(file) = file {
            viewer.open(file);
        }
        Ok(viewer)
    }

    /// See [`Session::offer_updates`].
    pub fn offer_updates(&mut self, updates: Updates, installer: Sender<Staged>) {
        self.session.offer_updates(updates, installer);
    }

    fn look_for_due_update(&mut self, context: &egui::Context) {
        if self.preferences.looks_for_updates
            && let Some(check) = self.update.due(context, &self.session)
        {
            self.send(check);
        }
    }

    /// The window closes as always, and `main.rs` installs the new version after that.
    fn install_update(&mut self, context: &egui::Context) {
        let discards = self.asks_to_discard;
        if self.send(UpdateCommand::Install { discards }) {
            self.closing = Closing::Allowed;
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn hide_update(&mut self, is_forever: bool) {
        self.card = None;
        if let Err(error) = self.update.hide(self.session.updater(), is_forever) {
            self.warn(format!("Could not save that choice: {error:#}"));
        }
    }

    /// **Connects the turntable if it was in use.** Nothing moves.
    fn restore_last_scan(&mut self) {
        let Some(last) = LastScan::load(&settings_file::place(last_scan::NAME)) else {
            return;
        };
        for command in last.commands(self.session.scan().model().id()) {
            self.send(command);
        }
        last.restore_hd(&mut self.hd);
        self.last_scan = LastScan::new(&self.session, &self.hd, last.laser());
    }

    /// A slider changes them many times, so they are saved when it is let go.
    fn keep_last_scan(&mut self, context: &egui::Context) {
        let now = LastScan::new(&self.session, &self.hd, self.last_scan.laser());
        if now == self.last_scan || context.input(|i| i.pointer.any_down()) {
            return;
        }
        let result = now.save(&settings_file::place(last_scan::NAME));
        // Also after a failure, so that it is told once and not in every picture.
        self.last_scan = now;
        if let Err(error) = result {
            self.warn(format!("Could not save the scan settings: {error:#}"));
        }
    }

    /// A turn in HD was the last method, but it needs a connected turntable.
    fn choose_awaited_hd_turn(&mut self) {
        if !self.hd.waits_for_table {
            return;
        }
        let choose = ScanCommand::SetMethod(Method::HdTurn);
        if self.session.scan().phase() != Phase::Ready {
            // The user scans with the laser instead.
            self.hd.waits_for_table = false;
        } else if self.can(choose.clone()) {
            self.send(choose);
        }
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
                    self.notice = Some(Notice::Problem(problem));
                }
            }
        }
    }

    fn warn(&mut self, problem: String) {
        self.notice = Some(Notice::Problem(problem));
    }

    /// Whether the engine would take it now.
    fn can(&self, command: impl Into<engine::Command>) -> bool {
        self.session.check(&command.into()).is_ok()
    }

    /// Returns whether the engine took it. If not, the user reads why.
    fn send(&mut self, command: impl Into<engine::Command>) -> bool {
        let command = command.into();
        let change = match &command {
            engine::Command::Part(change) => Some(change.clone()),
            _ => None,
        };
        let is_method = matches!(command, engine::Command::Scan(ScanCommand::SetMethod(_)));
        match self.session.execute(command) {
            Ok(()) => {
                if is_method {
                    self.hd.waits_for_table = false;
                }
                if let Some(change) = change {
                    self.part.changed(&change);
                }
                true
            }
            Err(EngineError::Refused(Refusal::UnsavedScan)) => {
                self.ask_to_discard();
                false
            }
            Err(error) => {
                self.warn(error.sentence());
                false
            }
        }
    }

    /// Not while places are clicked or the newest clouds are not shown yet.
    fn change_part(&mut self, command: PartCommand) {
        if self.part.is_free(self.session.part()) {
            self.send(command);
        }
    }

    fn ask_to_discard(&mut self) {
        self.asks_to_discard = true;
        self.warn(DISCARD_QUESTION.to_owned());
    }

    fn forget_question(&mut self) {
        self.asks_to_discard = false;
        self.notice = None;
    }

    /// Opens a saved scan or a part, or starts scanning from a recording. Returns
    /// whether that was possible.
    fn open(&mut self, path: PathBuf) -> bool {
        match Kind::of(&path) {
            Some(Kind::Scan) => {
                let has_part = self.session.part().folder().is_some();
                if has_part && !self.part.is_free(self.session.part()) {
                    self.warn(EngineError::from(Refusal::PartBusy).sentence());
                    return false;
                }
                let command = ScanCommand::Open {
                    path: path.clone(),
                    discards: self.asks_to_discard,
                };
                let is_opened = self.send(command);
                if is_opened {
                    self.forget_question();
                    self.clear();
                    self.path = Some(path);
                    if has_part {
                        // Only one thing is open, and the part is saved.
                        self.close_part();
                    }
                }
                is_opened
            }
            Some(Kind::Recording) => {
                let is_chosen = self.choose(Source::Recording(path));
                if is_chosen {
                    self.start();
                }
                is_chosen
            }
            Some(Kind::Part) => self.open_part(path),
            None => {
                let problem = "That is neither a PLY file nor a recording or a part";
                self.warn(problem.to_owned());
                false
            }
        }
    }

    fn close_part(&mut self) {
        self.change_part(PartCommand::Close);
        self.card = None;
    }

    fn open_part(&mut self, folder: PathBuf) -> bool {
        let is_opened = self.send(PartCommand::Open(folder));
        if is_opened && self.is_saved_scan_open() {
            // Only one thing is open. A new scan stays, because it can join the part.
            self.clear();
        }
        self.shows_part = true;
        is_opened
    }

    /// Returns whether the next scan comes from there now.
    fn choose(&mut self, source: Source) -> bool {
        let discards = self.asks_to_discard;
        let is_chosen = self.send(ScanCommand::New { source, discards });
        if is_chosen {
            self.forget_question();
            self.make_room();
        }
        is_chosen
    }

    /// Whether Start and Resume take a turn in HD.
    fn is_hd_chosen(&self) -> bool {
        let scan = self.session.scan();
        scan.method() == Method::HdTurn && scan.source() == Some(&Source::Scanner)
    }

    /// Also goes on with a paused scan, and when Play is pressed on the scanner.
    fn start(&mut self) {
        if self.is_hd_chosen() {
            self.start_hd_turn();
            return;
        }
        if self.session.scan().phase() == Phase::Paused {
            self.resume();
            return;
        }
        let discards = self.asks_to_discard;
        if self.send(ScanCommand::Start { discards }) {
            self.forget_question();
            self.make_room();
        }
    }

    fn resume(&mut self) {
        if self.send(ScanCommand::Resume) {
            // It may still tell about a lost scanner or the last turn.
            self.forget_question();
            self.camera_panel.forget_shot();
        }
    }

    /// **Turns the light on and moves the table.**
    fn start_hd_turn(&mut self) {
        if !self.session.table().is_connected() {
            self.warn(EngineError::from(Refusal::TableNotConnected).sentence());
            return;
        }
        // The turn belongs to the paused scan, or begins a new one.
        let is_first = self.session.scan().phase() != Phase::Paused;
        if self.session.scan().has_unique_scan() && !self.asks_to_discard {
            self.ask_to_discard();
            return;
        }
        match self.hd.turn(self.session.scan().hd_brightness()) {
            Ok(turn) => {
                if self.send(ScanCommand::HdTurn(turn.clone())) {
                    self.forget_question();
                    if is_first {
                        self.make_room();
                    }
                    self.scan.begin_turn();
                    self.hd.started(turn);
                }
            }
            Err(error) => self.warn(error.to_string()),
        }
    }

    fn show_stop(&mut self, context: &egui::Context, update: ShotUpdate) {
        self.hd.saw(&update);
        self.camera_panel
            .show_images(context, update.images.clone());
        self.camera_panel
            .show_shot(context, &update.photo, &update.depth);
        self.scan.show_stops(update);
    }

    /// The scan waits for its next part, unless the user ended it.
    fn end_turn(&mut self, result: &Result<(), EngineError>) {
        let problem = self.hd.ended(result);
        let is_paused = self.session.scan().phase() == Phase::Paused;
        self.notice = match problem {
            Some(problem) if is_paused => Some(Notice::Problem(format!(
                "{problem} The scan is paused: Resume takes another turn, and Stop ends the scan."
            ))),
            Some(problem) => Some(Notice::Problem(problem)),
            None => is_paused.then(|| Notice::Done(NEXT_TURN.to_owned())),
        };
        // A question about closing the window is settled.
        self.asks_to_discard = false;
    }

    /// Opens the dialog if something would be lost. **Turns the laser off and stops
    /// the table** during a laser scan, which can go on after Cancel.
    fn may_close(&mut self) -> bool {
        if self.closing != Closing::No {
            return self.closing == Closing::Allowed;
        }
        let scan = self.session.scan();
        let is_scanner = scan.source() == Some(&Source::Scanner);
        let is_scanning = is_scanner && scan.phase() == Phase::Scanning;
        let question = Question::about(scan.phase(), is_scanner, scan.has_unique_scan());
        let Some(question) = question else {
            return true;
        };
        if is_scanning {
            self.send(ScanCommand::Pause);
        }
        self.closing = Closing::Asking(question);
        // Only one question at a time.
        self.deleting = None;
        false
    }

    /// Shows the dialog, and closes the window once the scan is where it belongs.
    /// `is_added` tells once whether the part has it.
    fn follow_closing(&mut self, context: &egui::Context, is_added: Option<bool>) {
        let before = self.closing;
        self.closing = before.show(context);
        let scan = self.session.scan();
        match self.closing {
            Closing::Saving if before != self.closing => {
                self.send(ScanCommand::Stop);
            }
            Closing::Saving if scan.phase() == Phase::Ready && !scan.is_loading() => {
                self.closing = if !scan.can_save() {
                    // It often says already why there is no scan.
                    if self.notice.is_none() {
                        self.warn("There is nothing to save, so the window stays open.".to_owned());
                    }
                    Closing::No
                } else if self.save() {
                    Closing::Adding
                } else {
                    Closing::No
                };
            }
            // The scan is saved, but the user has to place it.
            Closing::Adding if is_added == Some(false) => self.closing = Closing::No,
            // The news that it is saved comes with the next picture.
            Closing::Adding if before == self.closing && !self.part.is_adding() => {
                self.closing = Closing::Allowed;
            }
            _ => {}
        }
        if self.closing == Closing::Allowed && before != self.closing {
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Whoever wants a new scan wants to see it, and not the part or what
    /// became of the scan before.
    fn make_room(&mut self) {
        self.shows_part = false;
        self.part.forget_notice();
        if matches!(
            self.card,
            Some(Card::AddScan(_) | Card::OriginFromFaces | Card::OriginFromSymmetry)
        ) {
            self.card = None;
        }
        self.clear();
    }

    /// Returns whether that was possible.
    fn save(&mut self) -> bool {
        let part = self.session.part();
        // Places are being clicked, or the newest clouds are not shown yet.
        let is_busy = part.folder().is_some() && !self.part.is_free(part);
        let command = ScanCommand::Save {
            folder: library::home(Kind::Scan),
            parts: (!is_busy).then(|| library::home(Kind::Part)),
        };
        let result = self.session.execute(command.into());
        if let Err(error) = &result {
            self.warn(format!("Could not save: {}", error.whole_text()));
        }
        result.is_ok()
    }

    fn show_saved(&mut self, path: PathBuf, adding: Adding) {
        self.forget_question();
        self.refresh();
        let place = path.display().to_string();
        self.part.saved(path.clone(), adding);
        if adding == Adding::No {
            self.warn(format!(
                "Saved {place}, but the part is busy. Add it later with Add Scan."
            ));
            self.path = Some(path);
        } else {
            self.notice = Some(Notice::Done(format!("Saved {place}")));
            // It is in the part now, and the view is free for the next one.
            self.clear();
            self.shows_part = true;
        }
    }

    /// Empties the view for something new.
    fn clear(&mut self) {
        self.path = None;
        self.preparing.forget();
        self.scan.clear();
        self.progress = None;
        self.camera_panel.clear();
        self.hd.forget_notice();
        if self.card == Some(Card::Body(BodyId::Scan)) {
            self.card = None;
        }
    }

    /// A button on the scanner, or its simulated one.
    fn react_to(&mut self, button: Button) {
        let scan = self.session.scan();
        let phase = scan.phase();
        match react(button, &mut self.dial, scan) {
            Reaction::Play => match phase {
                Phase::Ready => self.start(),
                Phase::Scanning => {
                    self.send(ScanCommand::Pause);
                }
                Phase::Paused => self.start(),
                Phase::HdTurn | Phase::Finishing => {}
            },
            Reaction::Zoom(steps) => {
                let before = *self.camera();
                self.camera().zoom_step(steps);
                if !self.is_part_shown() {
                    self.scan.camera_moved(&before);
                }
            }
            Reaction::Brightness(level) => {
                self.send(ScanCommand::SetBrightness(level));
            }
            Reaction::None => {}
        }
    }

    fn receive(&mut self, context: &egui::Context) {
        if let Some(images) = self.session.take_images() {
            self.camera_panel.show_images(context, images);
        }
        while let Some(event) = self.session.next_event() {
            match event {
                // Play must not light the laser behind the dialog.
                Event::Pressed(_) if self.is_asking() => {}
                Event::Pressed(button) => self.react_to(button),
                Event::Warning(problem) => self.warn(problem),
                Event::Growing(update) => {
                    self.progress = Some(update.progress);
                    if let Err(error) = self.scan.grow(&self.uploader, *update) {
                        self.send(ScanCommand::Stop);
                        self.warn(error.to_string());
                    }
                }
                // A part was opened before the saved scan was read.
                Event::Complete { .. } if self.scan_name().is_none() => {}
                Event::Complete { cloud, problem } => {
                    self.notice = problem.map(Notice::Problem);
                    self.preparing.add(cloud);
                }
                Event::Saved { path, adding } => self.show_saved(path, adding),
                Event::Part(news) => self.part.receive(news),
                Event::Join(JoinNews::StopSeen(update)) => self.show_stop(context, *update),
                Event::Join(news) => {
                    self.hd.receive(&news);
                    if let JoinNews::Saved { path, .. } = news {
                        self.path = Some(path);
                    }
                }
                Event::TurnEnded(result) => self.end_turn(&result),
            }
        }
        if let Err(error) = self.scan.show_prepared(&self.uploader) {
            // The shots are saved, and the turn goes on.
            self.warn(error.to_string());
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
                self.warn(problem);
            }
        }
    }

    fn is_part_shown(&self) -> bool {
        self.shows_part && self.session.part().folder().is_some()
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
            Command::NewScan => {
                self.choose(Source::Scanner);
            }
            Command::Start => self.start(),
            Command::Engine(command) => {
                self.send(command);
            }
            Command::Save => {
                self.save();
            }
            Command::Press(button) => self.react_to(button),
            Command::Toggle(card) => {
                if matches!(card, Card::Open | Card::AddScan(_)) {
                    // Files can have come or gone.
                    self.refresh();
                }
                // The faces are clicked there.
                self.shows_part |= matches!(card, Card::OriginFromFaces | Card::OriginFromSymmetry);
                let is_open = self
                    .card
                    .as_ref()
                    .is_some_and(|open| open.has_same_button(&card));
                self.card = (!is_open).then(|| self.with_selected_scan(card));
            }
            Command::ClosePart => self.close_part(),
            Command::MergeBodies => {
                self.shows_part = true;
                self.part.edit_merge(self.session.part());
                let is_new = self.session.part().merge().is_none();
                if let (true, Some(merge)) = (is_new, self.part.merge_command()) {
                    self.send(merge);
                }
                let is_open = self.card == Some(Card::Merge);
                self.card = (is_new || !is_open).then_some(Card::Merge);
            }
            Command::DeleteMerge => self.delete_clouds(&[BodyId::Merged]),
            Command::TakeOut(names) => {
                let scans: Vec<_> = names.into_iter().map(BodyId::OfPart).collect();
                self.delete_clouds(&scans);
            }
            Command::ShowOnly(id) => {
                self.shows_part = true;
                self.part.show_only(&id);
            }
            Command::AlignOrigin => {
                self.shows_part = true;
                self.change_part(PartCommand::AlignOrigin);
            }
            Command::ResetOrigin => {
                self.shows_part = true;
                self.change_part(PartCommand::ResetOrigin);
            }
            Command::ShowPartScans => {
                self.shows_part = true;
                self.part.show_scans();
            }
            Command::ShowMergedBody => {
                self.shows_part = true;
                self.part.show_only(&BodyId::Merged);
            }
            Command::LookFrom(side) => {
                self.camera().look_from(side);
                if !self.is_part_shown() {
                    self.scan.leave_scanner_view();
                }
            }
            Command::Fit => self.show_all(),
            Command::ToggleScannerView => self.scan.toggle_scanner_view(),
            Command::ToggleMarkers => {
                self.scan.are_markers_visible = !self.scan.are_markers_visible;
                self.scan.keep_in_view();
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
            Command::UseMouse(mouse) => self.prefer(Preferences {
                mouse,
                ..self.preferences
            }),
            Command::LookForUpdate => {
                if self.send(UpdateCommand::Check) {
                    self.card = Some(Card::Update);
                }
            }
            Command::ToggleUpdateChecks => {
                let looks_for_updates = !self.preferences.looks_for_updates;
                self.prefer(Preferences {
                    looks_for_updates,
                    ..self.preferences
                });
            }
            Command::SkipUpdate => self.hide_update(true),
            Command::PostponeUpdate => self.hide_update(false),
            Command::InstallUpdate => self.install_update(context),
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

    /// Asks first if there are several.
    fn delete_clouds(&mut self, clouds: &[BodyId]) {
        let is_free = self.part.is_free(self.session.part());
        match Deletion::of(clouds).filter(|_| is_free) {
            Some(deletion) if deletion.needs_question() => self.deleting = Some(deletion),
            Some(deletion) => self.delete(deletion),
            None => {}
        }
    }

    fn delete(&mut self, deletion: Deletion) {
        self.shows_part = true;
        if deletion.includes_merge() && self.card == Some(Card::Merge) {
            self.card = None;
        }
        self.change_part(deletion.command());
    }

    /// Whether a dialog waits for an answer. Its keys must not do anything else.
    fn is_asking(&self) -> bool {
        self.closing.is_open() || self.deleting.is_some()
    }

    fn follow_deleting(&mut self, context: &egui::Context) {
        let Some(deletion) = &self.deleting else {
            return;
        };
        let answer = deletion.show(context);
        // A scan may still be on its way into the part.
        let is_free = self.part.is_free(self.session.part());
        match answer {
            Answer::Delete if is_free => {
                if let Some(deletion) = self.deleting.take() {
                    self.delete(deletion);
                }
            }
            Answer::Keep => self.deleting = None,
            Answer::Delete | Answer::None => {}
        }
    }

    fn prefer(&mut self, preferences: Preferences) {
        self.preferences = preferences;
        if let Err(error) = preferences.save() {
            let problem = format!("Could not save the preferences: {error:#}");
            self.warn(problem);
        }
    }

    fn situation(&self) -> Situation<'_> {
        Situation {
            session: &self.session,
            part: &self.part,
            scan: &self.scan,
            preferences: &self.preferences,
            card: self.card.as_ref(),
            selected: self.browser.selected_bodies(),
            saved_scan: self.path.as_deref(),
            is_part_shown: self.is_part_shown(),
            shows_cameras: self.shows_cameras,
        }
    }

    fn scan_name(&self) -> Option<String> {
        if let Some(path) = &self.path {
            // Every turn in HD calls its result the same.
            let named = turn_of_result(path).map_or(path.file_stem(), Path::file_name);
            return Some(named?.to_string_lossy().into_owned());
        }
        match self.session.scan().source()? {
            Source::Scanner => Some("New Scan".to_owned()),
            Source::Recording(folder) => Some(folder.file_name()?.to_string_lossy().into_owned()),
        }
    }

    /// Opened from disk, and not a new scan.
    fn is_saved_scan_open(&self) -> bool {
        self.path.is_some() && self.session.scan().source().is_none()
    }

    /// The name of the root in the Browser.
    fn document(&self) -> String {
        let part = part_panel::name(self.session.part());
        let scan = || self.scan_name().filter(|_| self.is_saved_scan_open());
        // Save starts a part for the first scan.
        part.or_else(scan).unwrap_or_else(|| "New Part".to_owned())
    }

    /// The scan that is not in the part, if there is one or it is awaited.
    fn scan_entry(&self) -> Option<CloudEntry> {
        let is_part_shown = self.is_part_shown();
        let is_running = self.session.scan().phase() != Phase::Ready;
        let is_there = self.scan.len().is_some() || is_running || !is_part_shown;
        Some(CloudEntry {
            id: BodyId::Scan,
            name: self.scan_name().filter(|_| is_there)?,
            is_visible: !is_part_shown && self.scan.is_cloud_visible,
        })
    }

    fn contents(&self) -> Contents {
        let is_part_shown = self.is_part_shown();
        let clouds = self.part.entries(self.session.part()).into_iter();
        let clouds = clouds.map(|cloud| CloudEntry {
            is_visible: cloud.is_visible && is_part_shown,
            ..cloud
        });
        Contents {
            name: self.document(),
            is_part: self.session.part().folder().is_some(),
            clouds: clouds.chain(self.scan_entry()).collect(),
            is_folder_visible: if is_part_shown {
                self.part.is_folder_visible()
            } else {
                self.scan.is_folder_visible
            },
        }
    }

    fn react_to_browser(&mut self, choice: Choice) {
        match choice {
            Choice::Open(item) => self.open_item(item),
            Choice::Eye(Item::Body(BodyId::Scan), is_visible) => {
                // It has no place in the part yet, so only one of them can be shown.
                self.shows_part = !is_visible;
                self.scan.is_cloud_visible = is_visible || self.is_part_shown();
            }
            Choice::Eye(Item::PointClouds, is_visible) => {
                self.scan.is_folder_visible = is_visible;
                self.part.set_visible(&Item::PointClouds, is_visible);
            }
            Choice::Eye(Item::Origin, shows_origin) => self.prefer(Preferences {
                shows_origin,
                ..self.preferences
            }),
            Choice::Eye(Item::OriginPart(item), is_open) => self.prefer(Preferences {
                origin_eyes: self.preferences.origin_eyes.with(item, is_open),
                ..self.preferences
            }),
            Choice::Eye(item, is_visible) => {
                self.shows_part = true;
                self.part.set_visible(&item, is_visible);
            }
            Choice::Delete(clouds) => self.delete_clouds(&clouds),
            Choice::RollTo(count) => self.part.roll_to(self.session.part(), count),
            Choice::Menu(item, action) => match (action, item) {
                (Action::EditCloud | Action::PlaceScan | Action::EditFeature, item) => {
                    self.open_item(item)
                }
                (Action::Delete, Item::Body(id)) => self.delete_clouds(&[id]),
                (Action::Delete, Item::Feature(Feature::Merge)) => {
                    self.delete_clouds(&[BodyId::Merged]);
                }
                (Action::Delete, Item::Feature(Feature::AlignOrigin)) => {
                    self.shows_part = true;
                    self.change_part(PartCommand::ResetOrigin);
                }
                (Action::ShowOnly, Item::Body(id)) => {
                    self.shows_part = true;
                    self.part.show_only(&id);
                }
                (Action::ClosePart, _) => self.close_part(),
                // The Browser tells the last one as a click on the eye.
                (Action::Delete | Action::ShowOnly | Action::ShowHide, _) => {}
            },
        }
    }

    fn open_item(&mut self, item: Item) {
        match item {
            Item::Body(BodyId::Waiting(name)) => {
                self.part.choose_waiting(self.session.part(), &name);
                self.card = Some(self.placing_card());
            }
            Item::Body(id) => self.card = Some(Card::Body(id)),
            Item::Feature(Feature::Merge) => {
                self.part.edit_merge(self.session.part());
                self.card = Some(Card::Merge);
            }
            Item::Root
            | Item::Origin
            | Item::OriginPart(_)
            | Item::PointClouds
            | Item::Feature(Feature::AlignOrigin) => {}
        }
    }

    /// The form for adding starts with the scan chosen in the Browser, if that has no
    /// place yet.
    fn with_selected_scan(&mut self, card: Card) -> Card {
        let selected = self.browser.selected_bodies();
        let (Card::AddScan(placing), [BodyId::Waiting(name)]) = (&card, &selected[..]) else {
            return card;
        };
        self.part.choose_waiting(self.session.part(), name);
        match placing {
            Placing::ThreePoints => card,
            Placing::Automatic | Placing::Places => self.placing_card(),
        }
    }

    /// For a scan that found no place by itself.
    fn placing_card(&self) -> Card {
        let has_scans = !self.session.part().scans().is_empty();
        Card::AddScan(if has_scans {
            Placing::Places
        } else {
            Placing::Automatic
        })
    }

    /// The open form, below the compass.
    fn show_card(&mut self, context: &egui::Context, view: Rect) {
        let Some(mut card) = self.card.clone() else {
            return;
        };
        let (icon, title) = match &card {
            Card::Scan => ("settings", "Scan Settings"),
            Card::Turntable => ("turntable", "Turntable"),
            Card::Open => ("open", "Open"),
            Card::NewPart => ("new", "New Part"),
            Card::AddScan(Placing::Automatic | Placing::Places) => ("add_scan", "Add Scan"),
            Card::AddScan(Placing::ThreePoints) => ("points", "Align by 3 Points"),
            Card::OriginFromFaces => ("origin_faces", "Origin from Faces"),
            Card::OriginFromSymmetry => ("origin_symmetry", "Origin from Mirror Planes"),
            Card::Merge => ("merge", "Merge Bodies"),
            Card::Body(_) => ("cloud_edit", "Edit Point Cloud"),
            Card::Preferences => ("settings", "Preferences"),
            Card::Update => ("update", "Update"),
        };
        let corner = view.right_top() + vec2(-SHELL_GAP, navigation::COMPASS_ROOM);
        // Another id for another width, so that it stays at the edge of the view.
        let id = Id::unique(("card", title, view.right() as i32));
        let window = ui_kit::Window::new(id, icon, title).placed(Align2::RIGHT_TOP, corner);
        let window = match &card {
            Card::Open | Card::NewPart | Card::AddScan(_) => window,
            // Other choices can be tried afterwards.
            Card::OriginFromFaces | Card::OriginFromSymmetry => {
                window.actions("Set Origin", "Close", None)
            }
            // It has merged already, so there is nothing to cancel.
            Card::Merge => window.actions("Update", "Close", None),
            // These work at once. Enter must not do anything, above all not move the table.
            Card::Scan | Card::Turntable | Card::Body(_) | Card::Preferences | Card::Update => {
                window.fields().actions("", "Close", None)
            }
        };
        let is_ready = self.is_card_ready(&card);
        let bodies = self.situation().bodies();
        let mut commands = Vec::new();
        let (table, part) = (self.session.table(), self.session.part());
        let (is_closed, action) = window.show(context, is_ready, |ui| match &mut card {
            Card::Scan => scan_card::rows(ui, &self.session, &mut self.hd, &mut commands),
            Card::Turntable => self.turntable.rows(ui, table, &mut commands),
            Card::Open => {
                let entries = match self.open_card.kind {
                    Kind::Scan => &self.scans,
                    Kind::Recording => &self.recordings,
                    Kind::Part => &self.parts,
                };
                self.open_card.rows(ui, entries);
            }
            Card::NewPart => self.part.new_part_rows(ui),
            Card::AddScan(placing) => {
                let other = self.part.add_rows(ui, part, &self.scans, *placing);
                *placing = other.unwrap_or(*placing);
            }
            Card::OriginFromFaces => self.part.face_rows(ui, part),
            Card::OriginFromSymmetry => self.part.symmetry_rows(ui),
            Card::Merge => self.part.merge_rows(ui),
            Card::Body(id) => {
                choose_body(ui, &bodies, id);
                let shown = match id {
                    BodyId::Scan => self.scan.editable(),
                    id => self.part.cloud(id),
                };
                match shown {
                    Some(shown) => cloud_card::rows(ui, shown),
                    None => forms::note(ui, "This cloud is being read or is gone."),
                }
            }
            Card::Preferences => {
                commands.extend(preference_rows(ui, &self.preferences, &self.graphics_card));
                if self.session.updater().is_possible() {
                    commands.extend(update_rows(ui, &self.preferences));
                }
            }
            Card::Update => update_card::rows(ui, &self.session, &mut commands),
        });
        self.card = Some(card.clone());
        for command in commands {
            self.run(command, context);
        }
        let is_done = match action {
            ui_kit::Action::Ok => self.confirm(&card),
            ui_kit::Action::Cancel => true,
            ui_kit::Action::None | ui_kit::Action::Apply => false,
        };
        if is_closed || is_done {
            self.card = None;
        }
    }

    /// Whether the main button of the card can be pressed.
    fn is_card_ready(&self, card: &Card) -> bool {
        let part = self.session.part();
        match card {
            Card::Open => self.open_card.chosen().is_some(),
            Card::NewPart => self.part.new_part(part).is_some(),
            Card::AddScan(placing) => self.part.add_command(part, *placing).is_some(),
            Card::OriginFromFaces => self.part.face_command(part).is_some(),
            Card::OriginFromSymmetry | Card::Merge => {
                self.part.is_free(part) && !part.scans().is_empty()
            }
            Card::Scan | Card::Turntable | Card::Body(_) | Card::Preferences | Card::Update => true,
        }
    }

    /// The main button of the card was pressed. Returns whether the card is done.
    fn confirm(&mut self, card: &Card) -> bool {
        match card {
            Card::Open => {
                let chosen = self.open_card.chosen().map(Path::to_path_buf);
                chosen.is_some_and(|path| self.open(path))
            }
            Card::NewPart => {
                let folder = self.part.new_part(self.session.part());
                let is_opened = folder.is_some_and(|folder| self.open_part(folder));
                if is_opened {
                    self.part.forget_new_part();
                }
                is_opened
            }
            Card::AddScan(placing) => {
                let command = self.part.add_command(self.session.part(), *placing);
                let is_sent = command.is_some_and(|command| self.send(command));
                // The new scan appears there, and three points are clicked there.
                self.shows_part |= is_sent;
                is_sent
            }
            Card::OriginFromFaces => {
                if let Some(align) = self.part.face_command(self.session.part()) {
                    self.change_part(align);
                }
                false
            }
            Card::OriginFromSymmetry => {
                self.change_part(self.part.symmetry_command());
                false
            }
            Card::Merge => {
                if let Some(merge) = self.part.merge_command() {
                    self.change_part(merge);
                }
                // Another spacing can be tried.
                false
            }
            Card::Scan | Card::Turntable | Card::Body(_) | Card::Preferences | Card::Update => true,
        }
    }

    fn view(&mut self, ui: &mut Ui, view: Rect) {
        let mouse = Mouse {
            preset: self.preferences.mouse,
            tool: self.tool,
        };
        let guides = self.preferences.guides();
        if self.is_part_shown() {
            let picks_faces = self.card == Some(Card::OriginFromFaces);
            let part = self.session.part();
            let command = self.part.view(ui, part, view, mouse, guides, picks_faces);
            if let Some(command) = command {
                self.send(command);
            }
            if self.part.is_placing() {
                return;
            }
        } else {
            let is_scanning = self.session.scan().phase() == Phase::Scanning;
            let is_live = is_scanning || self.is_hd_turn_active();
            self.scan.view(ui, view, mouse, guides, is_live);
            if self.scan.is_empty() {
                draw_message(ui, view, self.empty_text());
            }
            if let (true, Some(progress)) = (is_scanning, &self.progress) {
                let free = Rect::from_min_max(
                    view.min + vec2(0.0, scan_strip::ROOM),
                    view.max - vec2(0.0, navigation::bar_room()),
                );
                let scan = self.session.scan();
                let range = scan.range();
                let working = scan.model().working_distance();
                // The Browser is on the left, and the cards open on the right.
                let left = browser_panel::WIDTH + 3.0 * SHELL_GAP;
                let beside = Rect::from_min_max(view.min + vec2(left, SHELL_GAP), free.max);
                distance_gauge::draw(ui.painter(), beside, progress, &range, &working);
                tracking_warning::draw(ui.painter(), free, progress);
            }
        }
        let before = *self.camera();
        let mut camera = before;
        navigation::show_compass(ui, view, &mut camera);
        *self.camera() = camera;
        let is_scan = !self.is_part_shown();
        if is_scan {
            self.scan.camera_moved(&before);
        }
        let follows_scanner = is_scan.then(|| self.scan.follows_scanner());
        let command = navigation::show_bar(ui, view, &mut self.tool, follows_scanner);
        if let Some(command) = command {
            self.run(command, ui.ctx());
        }
    }

    /// Whether its light can be on and the table can move.
    fn is_hd_turn_active(&self) -> bool {
        self.session.scan().phase() == Phase::HdTurn
    }

    fn empty_text(&self) -> &'static str {
        let is_hidden = self.scan.len().is_some_and(|count| count > 0);
        let scan = self.session.scan();
        match (scan.phase(), scan.source()) {
            _ if is_hidden => "Everything is hidden",
            (Phase::HdTurn, _) => "The points appear after the first stop",
            (Phase::Scanning, Some(Source::Scanner)) => {
                "Waiting for the first points. After Full-field HD this can take 15 seconds."
            }
            (Phase::Scanning, _) => "Waiting for the first points...",
            (Phase::Paused, _) => "Paused before the first points",
            (Phase::Finishing, _) => "Finishing...",
            (Phase::Ready, _) if scan.is_loading() || self.preparing.is_working() => "Loading...",
            (Phase::Ready, Some(_)) if scan.is_on_standby() => {
                "Press Start here, or Play on the scanner"
            }
            (Phase::Ready, Some(_)) => "Press Start to scan",
            (Phase::Ready, None) if self.path.is_some() => "There are no points to show",
            (Phase::Ready, None) => "Press New Scan or Open above",
        }
    }

    fn strip(&self) -> Strip<'_> {
        let scan = self.session.scan();
        let notices = self.notice.iter();
        Strip {
            phase: scan.phase(),
            laser: scan.laser_light(),
            is_table_moving: self.session.table().is_moving(),
            hd: self.hd.progress(),
            notices: notices
                .chain(self.hd.notice())
                .chain(self.part.notice())
                .collect(),
        }
    }

    fn status(&self) -> Vec<status_bar::Part> {
        use status_bar::Kind::{Plain, Warning};
        let phase = self.session.scan().phase();
        let mut parts = Vec::new();
        if self.is_part_shown() {
            parts.push((self.part.status(self.session.part()), Plain));
        } else {
            if let Some(count) = self.scan.len() {
                parts.push((format!("{} points", with_spaces(count)), Plain));
            }
            if let (false, Some(progress)) = (self.is_hd_turn_active(), &self.progress) {
                let found = self.scan.markers.len();
                parts.extend(status_bar::scan_parts(progress, found, phase));
            }
            parts.extend(self.hd.status());
        }
        if let Some((text, is_good)) = table_connection(self.session.table()) {
            let kind = if is_good { Plain } else { Warning };
            parts.push((text.to_owned(), kind));
        }
        if self.ribbon.tab == Tab::Scan && !self.is_part_shown() {
            let dial = self.dial.name();
            parts.push((format!("Plus and Minus change the {dial}"), Plain));
        }
        parts
    }
}

fn preference_rows(ui: &mut Ui, preferences: &Preferences, graphics_card: &str) -> Option<Command> {
    let mut command = None;
    let mouse = forms::choice(ui, "Mouse", preferences.mouse, &Preset::ALL, Preset::name);
    if let Some(mouse) = mouse {
        command = Some(Command::UseMouse(mouse));
    }
    forms::note(
        ui,
        "The wheel zooms at the pointer. Ctrl and the left button always orbit. A double click \
         shows everything.",
    );
    let (is_dark, grid, origin) = (
        preferences.is_dark,
        preferences.shows_grid,
        preferences.shows_origin,
    );
    for (key, label, is_on, toggle) in [
        ("theme", "Dark Theme", is_dark, Command::ToggleTheme),
        ("grid", "Grid", grid, Command::ToggleGrid),
        ("origin", "Origin", origin, Command::ToggleOrigin),
    ] {
        if ui_kit::checkbox_row(ui, key, label, is_on) {
            command = Some(toggle);
        }
    }
    ui_kit::value_row(ui, "Graphics", graphics_card);
    command
}

fn update_rows(ui: &mut Ui, preferences: &Preferences) -> Option<Command> {
    ui_kit::value_row(ui, "Version", env!("CARGO_PKG_VERSION"));
    let mut command = None;
    let is_on = preferences.looks_for_updates;
    if ui_kit::checkbox_row(ui, "updates", "Look for Updates", is_on) {
        command = Some(Command::ToggleUpdateChecks);
    }
    forms::note(
        ui,
        "Asks GitHub at the start and once a day. Nothing is loaded by itself.",
    );
    if ui_kit::button(ui, "Check for Updates", ui_kit::Button::Normal).clicked() {
        command = Some(Command::LookForUpdate);
    }
    command
}

/// For the status bar, while a scan would use the table.
fn table_connection(table: &Table) -> Option<(&'static str, bool)> {
    table.is_used().then(|| match table.status() {
        Some(Status::Connecting) => ("Turntable: connecting...", true),
        Some(Status::Connected(_)) => ("Turntable connected", true),
        Some(Status::Ended(_)) | None => ("Turntable not connected", false),
    })
}

/// A row to go on with another cloud, as long as the current one is there.
fn choose_body(ui: &mut Ui, bodies: &[BodyId], id: &mut BodyId) {
    let Some(current) = bodies.iter().position(|body| body == id) else {
        return;
    };
    let names: Vec<_> = bodies.iter().map(cloud_name).collect();
    let mut index = current;
    ui_kit::row(ui, "Cloud", |ui| {
        ui_kit::dropdown_with_keyboard_close(ui, "cloud to edit", &mut index, &names)
    });
    if let Some(body) = bodies.get(index) {
        *id = body.clone();
    }
}

fn cloud_name(id: &BodyId) -> &str {
    match id {
        BodyId::Scan => "New or opened scan",
        BodyId::Merged => "Merged body",
        BodyId::OfPart(name) | BodyId::Waiting(name) => name,
    }
}

impl eframe::App for Viewer {
    /// Also runs while the window is hidden, so that the laser goes off when
    /// the turntable is done.
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        self.session.follow_table();
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.receive(ui.ctx());
        self.choose_awaited_hd_turn();
        self.look_for_due_update(ui.ctx());
        self.part.show_ready(&self.uploader);
        let is_added = self.part.take_added(self.session.part());
        match is_added {
            // The part can be a new one.
            Some(true) => self.refresh(),
            // The form has the scan, and there are other ways to place it.
            Some(false) => {
                self.shows_part = true;
                self.card = Some(self.placing_card());
            }
            None => {}
        }
        let is_closing = ui.input(|i| i.viewport().close_requested());
        if is_closing && !self.may_close() {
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
            let can_save = self.session.scan().can_save();
            let update = self.update.offer(self.session.updater());
            let (document, update) = (self.document(), update.as_deref());
            commands.extend(title_bar::show(ui, area, &document, can_save, update));
        });
        bar("ribbon", ribbon::HEIGHT).show(ui, |ui| {
            let area = ui.max_rect();
            // Its open menu changes while the rest is read.
            let mut ribbon = std::mem::replace(&mut self.ribbon, Ribbon::new());
            let situation = self.situation();
            commands.extend(ribbon.show(ui, area, |tool| situation.offer(tool)));
            self.ribbon = ribbon;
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
            let part = self.session.part();
            let steps = part_panel::steps(part);
            let done = self.part.steps_done(part);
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
            let scan = self.session.scan();
            let is_live = scan.phase() == Phase::Scanning || self.is_hd_turn_active();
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
        // Both would cover the scan that is being placed.
        if !(self.is_part_shown() && self.part.is_placing()) {
            let lines = self.contents().lines(&self.preferences);
            for choice in self.browser.show(&context, area, &lines) {
                self.react_to_browser(choice);
            }
            // Its keys would answer too.
            if !self.is_asking() {
                self.show_card(&context, area);
                if deleting::is_key_pressed(&context) {
                    self.delete_clouds(&self.browser.deletable());
                }
            }
        }
        commands.extend(self.strip().show(&context, area));
        for command in commands {
            self.run(command, &context);
        }
        self.follow_closing(&context, is_added);
        self.follow_deleting(&context);
        self.keep_last_scan(&context);
        window_chrome::resize_zones(ui);
    }
}
