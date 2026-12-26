//! What each tool of the toolbar does now, or why it can't (story U-14). Without
//! `egui`, because it only decides; `ribbon.rs` draws.

use std::path::Path;

use engine::{
    EngineError, Method, PartCommand, Phase, Refusal, ScanCommand, Session, Source,
    TurntableCommand,
};
use part::Merge;
use turntable::Status;

use crate::commands::{BodyId, Card, Command, Placing};
use crate::part_panel::PartPanel;
use crate::preferences::Preferences;
use crate::scan_scene::ScanScene;
use crate::toolbar::Tool;

/// A tool as it is now.
pub struct Offer {
    pub label: &'static str,
    /// What a click does, or a sentence that says why it is not possible.
    pub command: Result<Command, String>,
    pub is_on: bool,
}

/// Everything that decides about the tools.
pub struct Situation<'a> {
    pub session: &'a Session,
    pub part: &'a PartPanel,
    pub scan: &'a ScanScene,
    pub preferences: &'a Preferences,
    pub card: Option<&'a Card>,
    /// The bodies chosen in the Browser.
    pub selected: Vec<BodyId>,
    /// The saved scan on screen.
    pub saved_scan: Option<&'a Path>,
    pub is_part_shown: bool,
    pub shows_cameras: bool,
}

impl Situation<'_> {
    pub fn offer(&self, tool: Tool) -> Offer {
        let is_paused = self.session.scan().phase() == Phase::Paused;
        let label = match tool {
            Tool::Start if is_paused => "Resume",
            tool => tool.spec().label,
        };
        Offer {
            label,
            command: self.command(tool),
            is_on: self.is_on(tool),
        }
    }

    fn command(&self, tool: Tool) -> Result<Command, String> {
        Ok(match tool {
            Tool::NewScan => {
                let (source, discards) = (Source::Scanner, true);
                self.check(ScanCommand::New { source, discards })?;
                Command::NewScan
            }
            Tool::ScanSettings => {
                // They make no difference to a saved scan. Before New Scan they do,
                // because that lights the laser unless the method is a turn in HD.
                if self.session.scan().source().is_none() && self.saved_scan.is_some() {
                    return Err("They don't change a saved scan. Press New Scan first.".to_owned());
                }
                Command::Toggle(Card::Scan)
            }
            Tool::Start => {
                self.check(self.start_check())?;
                Command::Start
            }
            Tool::Pause => self.engine(ScanCommand::Pause)?,
            Tool::Stop => match self.session.scan().phase() {
                Phase::Scanning | Phase::Paused | Phase::HdTurn => ScanCommand::Stop.into(),
                Phase::Ready | Phase::Finishing => return Err(sentence(Refusal::NotScanning)),
            },
            Tool::Save if self.session.scan().can_save() => Command::Save,
            Tool::Save => return Err(sentence(Refusal::NothingToSave)),
            Tool::Press(button) => Command::Press(button),
            Tool::UseTable => {
                let is_used = self.session.table().is_used();
                self.engine(TurntableCommand::Use(!is_used))?
            }
            Tool::MoveTable => Command::Toggle(Card::Turntable),
            Tool::StopTable | Tool::DisconnectTable if !self.session.table().is_connected() => {
                return Err(sentence(Refusal::TableNotConnected));
            }
            // Also while it seems to stand still, because its news can be late.
            Tool::StopTable => self.engine(TurntableCommand::Stop)?,
            Tool::DisconnectTable => self.engine(TurntableCommand::Disconnect)?,
            Tool::ConnectTable => match self.session.table().status() {
                None | Some(Status::Ended(_)) => self.engine(TurntableCommand::Connect)?,
                Some(Status::Connecting) => return Err("It is being connected.".to_owned()),
                Some(Status::Connected(_)) => return Err("It is connected already.".to_owned()),
            },
            Tool::NewPart => self.card(Card::NewPart)?,
            Tool::Open => self.card(Card::Open)?,
            Tool::ClosePart => {
                self.check_part(PartCommand::Close)?;
                Command::ClosePart
            }
            Tool::AddScan => {
                // The part takes a scan whenever it could be closed.
                self.check_part(PartCommand::Close)?;
                Command::Toggle(Card::AddScan(Placing::Automatic))
            }
            Tool::AlignByPoints => {
                // Like a merge, it needs a scan to fit to.
                self.check_part(PartCommand::Merge(Merge::default()))?;
                Command::Toggle(Card::AddScan(Placing::ThreePoints))
            }
            Tool::EditCloud => match (self.card, self.cloud_to_edit()) {
                (Some(Card::Body(open)), _) => Command::Toggle(Card::Body(open.clone())),
                (_, Some(id)) => self.card(Card::Body(id))?,
                (_, None) => return Err("There is no point cloud. Scan or open one.".to_owned()),
            },
            Tool::ShowOnly => {
                self.check_part(PartCommand::Close)?;
                match &self.selected[..] {
                    [id] if self.part.bodies().contains(id) => Command::ShowOnly(id.clone()),
                    _ => return Err("Choose a cloud of the part in the Browser first.".to_owned()),
                }
            }
            Tool::TakeOut => {
                self.check_part(PartCommand::Close)?;
                let bodies = self.part.bodies();
                let chosen = self.selected.iter();
                let scans = chosen.filter_map(|id| match id {
                    BodyId::OfPart(name) if bodies.contains(id) => Some(name.clone()),
                    BodyId::Waiting(name) => Some(name.clone()),
                    BodyId::OfPart(_) | BodyId::Merged | BodyId::Scan => None,
                });
                let scans: Vec<_> = scans.collect();
                if scans.is_empty() {
                    return Err("Choose a scan of the part in the Browser first.".to_owned());
                }
                Command::TakeOut(scans)
            }
            Tool::AlignOrigin => {
                self.check_part(PartCommand::AlignOrigin)?;
                Command::AlignOrigin
            }
            Tool::OriginFromFaces => {
                // It needs the same, and the faces are clicked later.
                self.check_part(PartCommand::AlignOrigin)?;
                Command::Toggle(Card::OriginFromFaces)
            }
            Tool::OriginFromSymmetry => {
                self.check_part(PartCommand::AlignOrigin)?;
                Command::Toggle(Card::OriginFromSymmetry)
            }
            Tool::ResetOrigin => {
                self.check_part(PartCommand::ResetOrigin)?;
                Command::ResetOrigin
            }
            Tool::MergeBodies => {
                self.check_part(PartCommand::Merge(Merge::default()))?;
                Command::MergeBodies
            }
            Tool::DeleteMerge => {
                self.check_part(PartCommand::DeleteMerge)?;
                Command::DeleteMerge
            }
            Tool::ShowScans => {
                self.check_part(PartCommand::Close)?;
                Command::ShowPartScans
            }
            Tool::ShowMerged => {
                self.check_part(PartCommand::DeleteMerge)?;
                if !self.part.has_merged_body() {
                    let text = "The History is at an earlier step. Drag its marker to the end.";
                    return Err(text.to_owned());
                }
                Command::ShowMergedBody
            }
            Tool::LookFrom(side) => Command::LookFrom(side),
            Tool::Fit => Command::Fit,
            Tool::ScannerView if self.is_part_shown => {
                return Err("It is for scans, and a part is shown.".to_owned());
            }
            Tool::ScannerView => Command::ToggleScannerView,
            Tool::Markers => Command::ToggleMarkers,
            Tool::Cameras => Command::ToggleCameras,
            Tool::Grid => Command::ToggleGrid,
            Tool::Origin => Command::ToggleOrigin,
            Tool::DarkTheme => Command::ToggleTheme,
            Tool::Preferences => Command::Toggle(Card::Preferences),
        })
    }

    fn is_on(&self, tool: Tool) -> bool {
        let is_open = |card: Card| self.card.is_some_and(|open| open.has_same_button(&card));
        match tool {
            Tool::ScanSettings => is_open(Card::Scan),
            Tool::UseTable => self.session.table().is_used(),
            Tool::MoveTable => is_open(Card::Turntable),
            Tool::NewPart => is_open(Card::NewPart),
            Tool::Open => is_open(Card::Open),
            Tool::AddScan => is_open(Card::AddScan(Placing::Automatic)),
            Tool::AlignByPoints => is_open(Card::AddScan(Placing::ThreePoints)),
            Tool::EditCloud => matches!(self.card, Some(Card::Body(_))),
            Tool::OriginFromFaces => is_open(Card::OriginFromFaces),
            Tool::OriginFromSymmetry => is_open(Card::OriginFromSymmetry),
            Tool::MergeBodies => is_open(Card::Merge),
            Tool::ShowScans => self.is_part_shown && self.part.are_scans_visible(),
            Tool::ShowMerged => {
                self.is_part_shown && self.part.has_merged_body() && self.part.is_merged_visible()
            }
            Tool::ScannerView => !self.is_part_shown && self.scan.follows_scanner(),
            Tool::Markers => self.scan.are_markers_visible,
            Tool::Cameras => self.shows_cameras,
            Tool::Grid => self.preferences.shows_grid,
            Tool::Origin => self.preferences.shows_origin,
            Tool::DarkTheme => self.preferences.is_dark,
            Tool::Preferences => is_open(Card::Preferences),
            _ => false,
        }
    }

    /// What decides whether Start, or Resume, is possible.
    fn start_check(&self) -> ScanCommand {
        let scan = self.session.scan();
        if scan.method() == Method::HdTurn && scan.source() == Some(&Source::Scanner) {
            // A turn in HD needs the same as choosing it.
            ScanCommand::SetMethod(Method::HdTurn)
        } else if scan.phase() == Phase::Paused {
            ScanCommand::Resume
        } else {
            // The window asks about an unsaved scan when it is pressed.
            ScanCommand::Start { discards: true }
        }
    }

    /// The one chosen in the Browser, or else the first one on screen.
    fn cloud_to_edit(&self) -> Option<BodyId> {
        let bodies = self.bodies();
        let selected = match &self.selected[..] {
            [id] => Some(id).filter(|id| bodies.contains(id)),
            _ => None,
        };
        let is_merged_shown = self.part.is_merged_visible();
        let on_screen = bodies.iter().find(|id| match id {
            BodyId::Scan => !self.is_part_shown,
            BodyId::Merged => self.is_part_shown && is_merged_shown,
            BodyId::OfPart(_) => self.is_part_shown && !is_merged_shown,
            BodyId::Waiting(_) => false,
        });
        selected.or(on_screen).or(bodies.first()).cloned()
    }

    /// Every point cloud that is open.
    pub fn bodies(&self) -> Vec<BodyId> {
        let scan = self.scan.len().map(|_| BodyId::Scan);
        scan.into_iter().chain(self.part.bodies()).collect()
    }

    fn check(&self, command: impl Into<engine::Command>) -> Result<(), String> {
        self.session.check(&command.into()).map_err(sentence)
    }

    fn engine(&self, command: impl Into<engine::Command>) -> Result<Command, String> {
        let command = command.into();
        self.check(command.clone())?;
        Ok(Command::Engine(command))
    }

    /// The part also waits for the window.
    fn check_part(&self, command: PartCommand) -> Result<(), String> {
        self.check(command)?;
        self.check_clicking()?;
        if self.part.is_free(self.session.part()) {
            Ok(())
        } else {
            Err(sentence(Refusal::PartBusy))
        }
    }

    /// No card is shown while a scan is being placed.
    fn check_clicking(&self) -> Result<(), String> {
        if self.part.is_placing() {
            return Err("A scan is being placed. Finish that or press Cancel first.".to_owned());
        }
        Ok(())
    }

    fn card(&self, card: Card) -> Result<Command, String> {
        self.check_clicking()?;
        Ok(Command::Toggle(card))
    }
}

fn sentence(refusal: Refusal) -> String {
    EngineError::from(refusal).sentence()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use device_api::other_scanner::NoScanners;
    use eframe::egui;
    use turntable::simulator::Simulator;

    use super::*;
    use crate::toolbar::SECTIONS;

    struct Window {
        session: Session,
        part: PartPanel,
        scan: ScanScene,
        preferences: Preferences,
        card: Option<Card>,
        selected: Vec<BodyId>,
    }

    impl Window {
        fn new() -> Self {
            let scanners = Arc::new(NoScanners);
            Self {
                session: Session::new(Arc::new(|| {}), scanners, |_| {
                    Ok(Box::new(Simulator::new().0))
                }),
                part: PartPanel::new(egui::Context::default()),
                scan: ScanScene::new(egui::Context::default()),
                preferences: Preferences::default(),
                card: None,
                selected: Vec::new(),
            }
        }

        fn situation(&self) -> Situation<'_> {
            Situation {
                session: &self.session,
                part: &self.part,
                scan: &self.scan,
                preferences: &self.preferences,
                card: self.card.as_ref(),
                selected: self.selected.clone(),
                saved_scan: None,
                is_part_shown: self.session.part().folder().is_some(),
                shows_cameras: true,
            }
        }

        fn command(&self, tool: Tool) -> Result<Command, String> {
            self.situation().offer(tool).command
        }

        fn why_not(&self, tool: Tool) -> String {
            self.command(tool).expect_err("it is possible")
        }

        fn wait_until(&mut self, is_done: impl Fn(&Self) -> bool) {
            let end = Instant::now() + Duration::from_secs(20);
            while !is_done(self) {
                assert!(Instant::now() < end, "it takes too long");
                while self.session.next_event().is_some() {}
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn at_the_start_every_grey_tool_says_what_is_missing() {
        let window = Window::new();
        for (tools, reason) in [
            (
                &[Tool::Start][..],
                "Press New Scan or choose a recording first.",
            ),
            (&[Tool::Pause, Tool::Stop], "No scan is running."),
            (&[Tool::Save], "There is nothing to save."),
            (
                &[Tool::StopTable, Tool::DisconnectTable],
                "The turntable is not connected.",
            ),
            (
                &[
                    Tool::ClosePart,
                    Tool::AddScan,
                    Tool::ShowOnly,
                    Tool::TakeOut,
                    Tool::AlignOrigin,
                    Tool::OriginFromFaces,
                    Tool::OriginFromSymmetry,
                    Tool::AlignByPoints,
                    Tool::ResetOrigin,
                    Tool::MergeBodies,
                    Tool::DeleteMerge,
                    Tool::ShowScans,
                    Tool::ShowMerged,
                ],
                "No part is open.",
            ),
            (
                &[Tool::EditCloud],
                "There is no point cloud. Scan or open one.",
            ),
        ] {
            for tool in tools {
                assert_eq!(window.why_not(*tool), reason, "{tool:?}");
            }
        }
        for tool in [
            Tool::NewScan,
            Tool::ScanSettings,
            Tool::UseTable,
            Tool::MoveTable,
            Tool::ConnectTable,
            Tool::NewPart,
            Tool::Open,
            Tool::ScannerView,
        ] {
            assert!(window.command(tool).is_ok(), "{tool:?}");
        }
    }

    #[test]
    fn a_part_without_scans_only_takes_new_ones() {
        let mut window = Window::new();
        let folder = tempfile::tempdir().unwrap();
        let open = PartCommand::Open(folder.path().join("new"));
        window.session.execute(open.into()).unwrap();
        window.wait_until(|w| w.part.is_free(w.session.part()));
        let add = Command::Toggle(Card::AddScan(Placing::Automatic));
        assert_eq!(window.command(Tool::AddScan), Ok(add));
        assert_eq!(window.command(Tool::ClosePart), Ok(Command::ClosePart));
        for tool in [
            Tool::MergeBodies,
            Tool::AlignOrigin,
            Tool::OriginFromFaces,
            Tool::OriginFromSymmetry,
            Tool::AlignByPoints,
        ] {
            assert_eq!(window.why_not(tool), "The part has no scans yet.");
        }
        assert_eq!(
            window.why_not(Tool::ShowMerged),
            "The scans of the part are not merged."
        );
        // It was taken out, but the Browser still remembers the click.
        window.selected = vec![BodyId::OfPart("gone".to_owned())];
        for tool in [Tool::ShowOnly, Tool::TakeOut] {
            assert!(window.why_not(tool).starts_with("Choose a"), "{tool:?}");
        }
        assert!(window.command(Tool::ScannerView).is_err());
    }

    #[test]
    fn the_table_can_be_stopped_whenever_it_is_connected() {
        let mut window = Window::new();
        window
            .session
            .execute(TurntableCommand::Connect.into())
            .unwrap();
        window.wait_until(|w| w.session.table().is_connected());
        let stop = Command::from(TurntableCommand::Stop);
        assert_eq!(window.command(Tool::StopTable), Ok(stop));
        let disconnect = Command::from(TurntableCommand::Disconnect);
        assert_eq!(window.command(Tool::DisconnectTable), Ok(disconnect));
        assert_eq!(
            window.why_not(Tool::ConnectTable),
            "It is connected already."
        );
    }

    /// The toolbar only has names for tools. What moves the table by itself needs a
    /// button that names the movement, which is in the card.
    #[test]
    fn no_tool_moves_the_table_by_itself() {
        let mut window = Window::new();
        window
            .session
            .execute(TurntableCommand::Connect.into())
            .unwrap();
        window.wait_until(|w| w.session.table().is_connected());
        for tool in SECTIONS.iter().flat_map(|section| section.tools) {
            if let Ok(Command::Engine(engine::Command::Turntable(command))) = window.command(*tool)
            {
                let is_still = matches!(
                    command,
                    TurntableCommand::Use(_)
                        | TurntableCommand::Stop
                        | TurntableCommand::Disconnect
                );
                assert!(is_still, "{tool:?}");
            }
        }
    }

    #[test]
    fn a_tool_that_is_one_command_has_its_id() {
        let mut window = Window::new();
        window
            .session
            .execute(TurntableCommand::Connect.into())
            .unwrap();
        window.wait_until(|w| w.session.table().is_connected());
        for tool in SECTIONS.iter().flat_map(|section| section.tools) {
            if let Ok(Command::Engine(command)) = window.command(*tool) {
                assert_eq!(tool.spec().id, command.id());
            }
        }
    }

    #[test]
    fn a_click_on_an_open_card_closes_it() {
        let mut window = Window::new();
        for (tool, card) in [
            (Tool::ScanSettings, Card::Scan),
            (Tool::Open, Card::Open),
            (Tool::EditCloud, Card::Body(BodyId::Scan)),
        ] {
            window.card = Some(card.clone());
            let offer = window.situation().offer(tool);
            assert!(offer.is_on, "{tool:?}");
            assert_eq!(offer.command, Ok(Command::Toggle(card)));
        }
        assert!(!window.situation().offer(Tool::MoveTable).is_on);
    }
}
