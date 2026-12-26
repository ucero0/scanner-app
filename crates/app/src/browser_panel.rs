//! The Browser: what is open, as a tree over the 3D view. It is built like
//! SolidCraft's (story J-05): one root, its origin, and a flat folder of point clouds.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{self, Id, Order, Rect, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::browser::{
    Browser, BrowserState, Event, FoldMemory, Header, How, Node, NodeId, NodeMenu, Selectable,
    Style,
};
use solidcraft_ui_kit::frame::Side;
use solidcraft_ui_kit::menu::Item as MenuItem;
use solidcraft_ui_kit::{Container, Row, SHELL_GAP, Surface};

use crate::commands::BodyId;
use crate::origin::OriginItem;
use crate::preferences::Preferences;

pub const WIDTH: f32 = 250.0;

/// What was done to the bodies of a part. Each can be deleted again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    AlignOrigin,
    Merge,
}

/// What a line of the tree stands for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    /// The part, or a saved scan that was opened by itself.
    Root,
    Origin,
    OriginPart(OriginItem),
    /// The folder of all point clouds. It hides them without closing their eyes.
    PointClouds,
    Body(BodyId),
    /// In the timeline, not in the tree.
    Feature(Feature),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    EditCloud,
    /// Finds a place for a scan of the part that has none yet.
    PlaceScan,
    EditFeature,
    /// Hides the other clouds.
    ShowOnly,
    /// Takes a scan out of the part, or undoes a feature. No scan file is lost.
    Delete,
    ShowHide,
    ClosePart,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::EditCloud => "Edit Point Cloud",
            Self::PlaceScan => "Place Scan",
            Self::EditFeature => "Edit Feature",
            Self::ShowOnly => "Show Only This",
            Self::Delete => "Delete",
            Self::ShowHide => "Show/Hide",
            Self::ClosePart => "Close Part",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::EditCloud => "cloud_edit",
            Self::PlaceScan => "add_scan",
            Self::EditFeature => "settings",
            Self::ShowOnly | Self::ShowHide => "eye",
            Self::Delete => "delete",
            Self::ClosePart => "close",
        }
    }
}

/// One line of the tree. A line belongs to the last one above it with less depth.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub item: Item,
    pub depth: usize,
    pub label: String,
    pub icon: &'static str,
    /// Whether it is open at first, for lines with others below them.
    pub folds: Option<bool>,
    /// Whether it is visible, for things in the 3D view.
    pub eye: Option<bool>,
    /// Hidden together with the folder that it is in.
    pub is_dimmed: bool,
    /// More about it, for the tip of a step in the timeline.
    pub detail: String,
    pub menu: Vec<Action>,
}

impl Line {
    pub fn new(item: Item, depth: usize, label: impl Into<String>, icon: &'static str) -> Self {
        Self {
            item,
            depth,
            label: label.into(),
            icon,
            folds: None,
            eye: None,
            is_dimmed: false,
            detail: String::new(),
            menu: Vec::new(),
        }
    }

    fn id(&self) -> NodeId {
        let mut hasher = DefaultHasher::new();
        self.item.hash(&mut hasher);
        hasher.finish()
    }

    fn key(&self) -> String {
        format!("{:?}", self.item)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// A double click.
    Open(Item),
    Eye(Item, bool),
    Menu(Item, Action),
    /// The selected clouds of the part.
    Delete(Vec<BodyId>),
    /// The marker of the timeline goes behind so many steps.
    RollTo(usize),
}

#[derive(Default)]
pub struct BrowserPanel {
    state: BrowserState,
    folds: FoldMemory,
    selected: Vec<Item>,
}

impl BrowserPanel {
    pub fn selected_bodies(&self) -> Vec<BodyId> {
        bodies(&self.selected).cloned().collect()
    }

    /// The selected clouds that can be deleted.
    pub fn deletable(&self) -> Vec<BodyId> {
        let can_go = |id: &&BodyId| cloud_menu(id).contains(&Action::Delete);
        bodies(&self.selected).filter(can_go).cloned().collect()
    }

    /// Draws the card in the top left corner of the view.
    pub fn show(&mut self, context: &egui::Context, view: Rect, lines: &[Line]) -> Vec<Choice> {
        // A new cloud with the name of a deleted one must not be selected.
        self.selected
            .retain(|item| lines.iter().any(|line| line.item == *item));
        let tokens = Tokens::get();
        let frame =
            Container::new(context, Surface::Panel).frame(context, tokens.panel, Side::Left);
        let area = egui::Area::new(Id::unique("browser"))
            .order(Order::Middle)
            .constrain(false)
            .fixed_pos(view.min + vec2(SHELL_GAP, SHELL_GAP));
        let events = area.show(context, |ui| {
            frame.show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.set_max_height(view.height() - 2.0 * SHELL_GAP);
                self.tree(ui, lines)
            })
        });
        let events = events.inner.inner;
        let choices = events.into_iter().flat_map(|e| self.react(e, lines));
        choices.collect()
    }

    fn tree(&mut self, ui: &mut egui::Ui, lines: &[Line]) -> Vec<Event> {
        let (folds, selected) = (&self.folds, &self.selected);
        let mut right_clicked = None;
        let header = Header {
            title: "Browser",
            count: "",
            collapsible: true,
            search: Some("Search"),
        };
        let browser = Browser::new(&mut self.state, Style::default(), 0)
            .header(header)
            .scroll(true)
            .shrink(true);
        let output = browser.show(ui, |rows| {
            let is_searching = rows.searching().is_some();
            for line in lines_in_view(lines, folds, is_searching) {
                let key = line.key();
                let id = line.id();
                let menu = || menu_items(&line.menu);
                let row = rows.row(Node {
                    id,
                    key: &key,
                    row: Row {
                        depth: line.depth,
                        fold: line.folds.map(|open| folds.is_open(&key, open)),
                        eye: line.eye,
                        icon: line.icon,
                        label: &line.label,
                        name: true,
                        selected: selected.contains(&line.item),
                        dim: line.is_dimmed || line.eye == Some(false),
                        // There is only one, so it is always the active one.
                        radio: (line.item == Item::Root).then_some(true),
                        ..Default::default()
                    },
                    // Shift only takes lines of one kind.
                    select: Selectable::Yes(u32::from(matches!(line.item, Item::Body(_)))),
                    menu: if line.menu.is_empty() {
                        NodeMenu::None
                    } else {
                        NodeMenu::Items(&menu)
                    },
                    ..Default::default()
                });
                if row.secondary.is_some() {
                    right_clicked = Some(&line.item);
                }
            }
        });
        if let Some(item) = right_clicked {
            self.select_for_menu(item);
        }
        output.events
    }

    /// A menu is about the whole selection if it belongs to one of the selected lines.
    fn select_for_menu(&mut self, item: &Item) {
        if !self.selected.contains(item) {
            self.selected = vec![item.clone()];
        }
    }

    /// Changes the selection as in SolidCraft. The kit has read Shift and Ctrl.
    fn select(&mut self, clicked: Item, how: How, lines: &[Line]) {
        let range = |ids: Vec<NodeId>| {
            let lines = lines.iter().filter(move |line| ids.contains(&line.id()));
            lines.map(|line| line.item.clone())
        };
        match how {
            How::Only => self.selected = vec![clicked],
            How::Toggle if self.selected.contains(&clicked) => {
                self.selected.retain(|item| *item != clicked);
            }
            How::Toggle => self.selected.push(clicked),
            How::Range(ids) => self.selected = range(ids).collect(),
            How::RangeAdd(ids) => {
                let new = range(ids).filter(|item| !self.selected.contains(item));
                let new: Vec<_> = new.collect();
                self.selected.extend(new);
            }
        }
    }

    fn react(&mut self, event: Event, lines: &[Line]) -> Vec<Choice> {
        let find = |id: NodeId| lines.iter().find(|line| line.id() == id);
        match event {
            Event::Select { id, how } => {
                if let Some(line) = find(id) {
                    self.select(line.item.clone(), how, lines);
                }
            }
            Event::Fold { id, open } => {
                if let Some((line, is_open)) = find(id).and_then(|l| Some((l, l.folds?))) {
                    self.folds.set_open(&line.key(), is_open, open);
                }
            }
            Event::Open(id) => {
                let Some(line) = find(id) else {
                    return Vec::new();
                };
                match line.folds {
                    Some(is_open) => self.folds.toggle(&line.key(), is_open),
                    None => return vec![Choice::Open(line.item.clone())],
                };
            }
            Event::Eye { id, visible } => {
                let line = find(id).into_iter();
                return line.map(|l| Choice::Eye(l.item.clone(), visible)).collect();
            }
            Event::Action { id, action, .. } => {
                let action = find(id).and_then(|line| {
                    let action = line.menu.iter().find(|a| a.name() == action)?;
                    Some((line, *action))
                });
                if let Some((line, action)) = action {
                    self.select_for_menu(&line.item);
                    return self.act(line, action, lines);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Does what the menu of a selected line says.
    fn act(&self, line: &Line, action: Action, lines: &[Line]) -> Vec<Choice> {
        match action {
            Action::Delete => vec![Choice::Delete(self.deletable())],
            Action::ShowHide => {
                let is_several = self.selected.len() > 1;
                let eyes = lines.iter().filter(|l| self.selected.contains(&l.item));
                // The scan can't be seen together with the part.
                let eyes = eyes.filter(|l| !is_several || l.item != Item::Body(BodyId::Scan));
                let eyes: Vec<_> = eyes.filter(|l| l.menu.contains(&action)).collect();
                // As in SolidCraft, mixed ones are all hidden first.
                let is_visible = eyes.iter().all(|line| line.eye == Some(false));
                let choices = eyes.iter().map(|l| Choice::Eye(l.item.clone(), is_visible));
                choices.collect()
            }
            _ => vec![Choice::Menu(line.item.clone(), action)],
        }
    }
}

fn bodies(items: &[Item]) -> impl Iterator<Item = &BodyId> {
    items.iter().filter_map(|item| match item {
        Item::Body(id) => Some(id),
        _ => None,
    })
}

/// A point cloud in the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudEntry {
    pub id: BodyId,
    pub name: String,
    /// Whether its eye is open.
    pub is_visible: bool,
}

/// What is open.
pub struct Contents {
    pub name: String,
    pub is_part: bool,
    pub clouds: Vec<CloudEntry>,
    /// The eye of their folder.
    pub is_folder_visible: bool,
}

impl Contents {
    /// The tree, in the same order as in SolidCraft.
    pub fn lines(self, preferences: &Preferences) -> Vec<Line> {
        let mut lines = vec![Line {
            folds: Some(true),
            menu: self
                .is_part
                .then_some(Action::ClosePart)
                .into_iter()
                .collect(),
            ..Line::new(Item::Root, 0, self.name, "component")
        }];
        lines.extend(origin_lines(preferences));
        if !self.clouds.is_empty() {
            lines.push(Line {
                folds: Some(true),
                eye: Some(self.is_folder_visible),
                ..Line::new(Item::PointClouds, 1, "Point Clouds", "folder")
            });
        }
        lines.extend(self.clouds.into_iter().map(|cloud| Line {
            // Without a place it can't be drawn on the part.
            eye: (!is_waiting(&cloud.id)).then_some(cloud.is_visible),
            is_dimmed: !self.is_folder_visible || is_waiting(&cloud.id),
            menu: cloud_menu(&cloud.id),
            ..Line::new(Item::Body(cloud.id), 2, cloud.name, "point")
        }));
        lines
    }
}

fn is_waiting(id: &BodyId) -> bool {
    matches!(id, BodyId::Waiting(_))
}

fn cloud_menu(id: &BodyId) -> Vec<Action> {
    match id {
        // It is not in the part yet, so it can't be taken out.
        BodyId::Scan => vec![Action::EditCloud, Action::ShowHide],
        BodyId::Waiting(_) => vec![Action::PlaceScan, Action::Delete],
        BodyId::Merged | BodyId::OfPart(_) => {
            vec![Action::EditCloud, Action::Delete, Action::ShowHide]
        }
    }
}

/// The Origin folder with the same lines as in SolidCraft.
fn origin_lines(preferences: &Preferences) -> impl Iterator<Item = Line> {
    let is_shown = preferences.shows_origin;
    let eyes = preferences.origin_eyes;
    let folder = Line {
        folds: Some(false),
        eye: Some(is_shown),
        ..Line::new(Item::Origin, 1, "Origin", "axes")
    };
    let items = OriginItem::ALL.into_iter().map(move |item| Line {
        eye: Some(eyes.is_open(item)),
        is_dimmed: !is_shown,
        ..Line::new(Item::OriginPart(item), 2, item.name(), item.icon())
    });
    std::iter::once(folder).chain(items)
}

pub fn menu_items(actions: &[Action]) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for action in actions {
        if matches!(action, Action::Delete | Action::ShowHide) && !items.is_empty() {
            items.push(MenuItem::sep());
        }
        items.push(MenuItem::action(
            action.name(),
            action.name(),
            action.icon(),
        ));
    }
    items
}

/// Leaves out the lines below closed ones. A search looks everywhere.
fn lines_in_view<'a>(
    lines: &'a [Line],
    folds: &FoldMemory,
    is_searching: bool,
) -> impl Iterator<Item = &'a Line> {
    let mut closed_at = None;
    lines.iter().filter(move |line| {
        if closed_at.is_some_and(|depth| line.depth > depth) {
            return false;
        }
        let is_open = line
            .folds
            .is_none_or(|open| folds.is_open(&line.key(), open));
        closed_at = (!is_open && !is_searching).then_some(line.depth);
        true
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use egui::{Event as Input, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    fn cloud(id: BodyId, name: &str) -> CloudEntry {
        CloudEntry {
            id,
            name: name.to_owned(),
            is_visible: true,
        }
    }

    fn tree() -> Vec<Line> {
        let contents = Contents {
            name: "bust".to_owned(),
            is_part: true,
            clouds: vec![
                cloud(BodyId::OfPart("one".to_owned()), "one"),
                cloud(BodyId::Merged, "Merged Body"),
                cloud(BodyId::Scan, "New Scan"),
            ],
            is_folder_visible: true,
        };
        contents.lines(&Preferences::default())
    }

    fn find<'a>(lines: &'a [Line], label: &str) -> &'a Line {
        lines.iter().find(|line| line.label == label).unwrap()
    }

    #[test]
    fn the_part_is_the_only_root_and_its_clouds_are_one_flat_list() {
        let lines = tree();
        let roots: Vec<_> = lines.iter().filter(|line| line.depth == 0).collect();
        assert_eq!(roots.len(), 1);
        assert_eq!(
            (roots[0].label.as_str(), roots[0].icon),
            ("bust", "component")
        );
        let folders: Vec<_> = lines.iter().filter(|line| line.depth == 1).collect();
        let folders: Vec<_> = folders.iter().map(|line| line.label.as_str()).collect();
        assert_eq!(folders, ["Origin", "Point Clouds"]);
        let at = lines.iter().position(|line| line.item == Item::PointClouds);
        let clouds: Vec<_> = lines[at.unwrap() + 1..].iter().collect();
        assert!(
            clouds
                .iter()
                .all(|line| line.depth == 2 && line.folds.is_none())
        );
        let clouds: Vec<_> = clouds.iter().map(|line| line.label.as_str()).collect();
        assert_eq!(clouds, ["one", "Merged Body", "New Scan"]);
    }

    #[test]
    fn a_scan_without_a_place_can_only_be_placed_or_deleted() {
        let contents = Contents {
            name: "Bar".to_owned(),
            is_part: true,
            clouds: vec![cloud(
                BodyId::Waiting("two".to_owned()),
                "two (no place yet)",
            )],
            is_folder_visible: true,
        };
        let lines = contents.lines(&Preferences::default());
        let line = find(&lines, "two (no place yet)");
        assert_eq!(line.menu, [Action::PlaceScan, Action::Delete]);
        assert_eq!(line.eye, None, "it is not drawn");
        assert!(line.is_dimmed);
    }

    #[test]
    fn nothing_open_has_no_folder_of_clouds() {
        let contents = Contents {
            name: "New Part".to_owned(),
            is_part: false,
            clouds: Vec::new(),
            is_folder_visible: true,
        };
        let lines = contents.lines(&Preferences::default());
        assert!(lines.iter().all(|line| line.item != Item::PointClouds));
        assert!(lines[0].menu.is_empty(), "there is no part to close");
    }

    #[test]
    fn closed_folders_hide_only_what_is_in_them() {
        let lines = tree();
        let mut panel = BrowserPanel::default();
        let labels = |panel: &BrowserPanel, is_searching| {
            let shown = lines_in_view(&lines, &panel.folds, is_searching);
            shown.map(|l| l.label.clone()).collect::<Vec<_>>()
        };
        let clouds = ["one", "Merged Body", "New Scan"];
        let all = [&["bust", "Origin", "Point Clouds"][..], &clouds].concat();
        assert_eq!(labels(&panel, false), all);
        assert_eq!(labels(&panel, true).len(), lines.len());
        panel.react(Event::Open(find(&lines, "Origin").id()), &lines);
        assert_eq!(labels(&panel, false).len(), lines.len());
        let close = Event::Fold {
            id: find(&lines, "Point Clouds").id(),
            open: false,
        };
        assert_eq!(panel.react(close, &lines), []);
        assert_eq!(labels(&panel, false).len(), lines.len() - clouds.len());
    }

    #[test]
    fn a_hidden_origin_keeps_the_eyes_of_its_items() {
        let lines = |shows_origin| {
            let preferences = Preferences {
                shows_origin,
                ..Preferences::default()
            };
            origin_lines(&preferences).collect::<Vec<_>>()
        };
        let (shown, hidden) = (lines(true), lines(false));
        let labels: Vec<_> = shown.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["Origin", "O", "X", "Y", "Z", "XY", "XZ", "YZ"]);
        assert_eq!(shown[0].folds, Some(false), "closed at first");
        assert_eq!((shown[0].eye, hidden[0].eye), (Some(true), Some(false)));
        for (shown, hidden) in shown.iter().zip(&hidden).skip(1) {
            assert_eq!(shown.eye, hidden.eye);
            assert!(!shown.is_dimmed && hidden.is_dimmed);
        }
    }

    #[test]
    fn events_name_the_thing_that_was_meant() {
        let lines = tree();
        let mut panel = BrowserPanel::default();
        let line = find(&lines, "one");
        let (id, item) = (line.id(), line.item.clone());
        assert_eq!(
            panel.react(Event::Open(id), &lines),
            [Choice::Open(item.clone())]
        );
        let action = |id, name: &str| Event::Action {
            id,
            action: name.to_owned(),
            params: None,
        };
        let expected = Choice::Delete(vec![BodyId::OfPart("one".to_owned())]);
        assert_eq!(panel.react(action(id, "Delete"), &lines), [expected]);
        let edit = Choice::Menu(item.clone(), Action::EditCloud);
        assert_eq!(panel.react(action(id, "Edit Point Cloud"), &lines), [edit]);
        let hide = Choice::Eye(item, false);
        assert_eq!(panel.react(action(id, "Show/Hide"), &lines), [hide]);
        assert_eq!(panel.react(action(id, "Close Part"), &lines), []);
        let new_scan = find(&lines, "New Scan").id();
        assert_eq!(
            panel.react(action(new_scan, "Delete"), &lines),
            [],
            "it is not in the part yet"
        );
        assert_eq!(panel.react(Event::Open(7), &lines), [], "gone meanwhile");
    }

    fn scans(names: &[&str]) -> Vec<Line> {
        let scans = names.iter().map(|&name| BodyId::OfPart(name.to_owned()));
        let scans = scans.zip(names).map(|(id, name)| cloud(id, name));
        let others = [cloud(BodyId::Merged, "Merged"), cloud(BodyId::Scan, "New")];
        let contents = Contents {
            name: "bust".to_owned(),
            is_part: true,
            clouds: scans.chain(others).collect(),
            is_folder_visible: true,
        };
        contents.lines(&Preferences::default())
    }

    fn selected(panel: &BrowserPanel, lines: &[Line]) -> Vec<String> {
        let lines = lines.iter().filter(|l| panel.selected.contains(&l.item));
        lines.map(|line| line.label.clone()).collect()
    }

    #[test]
    fn clicks_select_as_in_solidcraft() {
        let lines = scans(&["a", "b", "c"]);
        let id = |label: &str| find(&lines, label).id();
        let mut panel = BrowserPanel::default();
        let mut click = |label: &str, how: How| {
            let id = id(label);
            assert_eq!(panel.react(Event::Select { id, how }, &lines), []);
            selected(&panel, &lines)
        };
        assert_eq!(click("a", How::Only), ["a"]);
        assert_eq!(click("c", How::Toggle), ["a", "c"]);
        assert_eq!(click("a", How::Toggle), ["c"]);
        let range = vec![id("a"), id("b")];
        assert_eq!(click("b", How::RangeAdd(range.clone())), ["a", "b", "c"]);
        assert_eq!(click("b", How::Range(range)), ["a", "b"]);
        assert_eq!(click("Merged", How::Only), ["Merged"]);
    }

    #[test]
    fn a_menu_is_about_the_whole_selection_only_on_a_selected_line() {
        let mut lines = scans(&["a", "b", "c"]);
        let mut panel = BrowserPanel::default();
        let all = ["a", "b", "Merged", "New"].map(|label| find(&lines, label).item.clone());
        panel.selected = all.to_vec();
        let action = |line: &Line, action: Action| Event::Action {
            id: line.id(),
            action: action.name().to_owned(),
            params: None,
        };
        let scan = |name: &str| BodyId::OfPart(name.to_owned());

        let delete = action(find(&lines, "b"), Action::Delete);
        let expected = Choice::Delete(vec![scan("a"), scan("b"), BodyId::Merged]);
        assert_eq!(panel.react(delete, &lines), [expected], "not the new scan");

        // One is hidden already, so the others follow. Then all come back.
        let clouds = [scan("a"), scan("b"), BodyId::Merged].map(Item::Body);
        for (hidden, is_visible) in [(&clouds[..1], false), (&clouds[..], true)] {
            for line in &mut lines {
                line.eye = line.eye.map(|_| !hidden.contains(&line.item));
            }
            let toggle = action(find(&lines, "a"), Action::ShowHide);
            let eyes = clouds.clone().map(|item| Choice::Eye(item, is_visible));
            assert_eq!(panel.react(toggle, &lines), eyes);
        }

        let delete = action(find(&lines, "c"), Action::Delete);
        let expected = Choice::Delete(vec![scan("c")]);
        assert_eq!(panel.react(delete, &lines), [expected]);
        assert_eq!(selected(&panel, &lines), ["c"]);
    }

    /// The panel in a window of its own, for real clicks and keys.
    struct Window {
        context: egui::Context,
        panel: BrowserPanel,
        time: f64,
    }

    impl Window {
        fn new(lines: &[Line]) -> Self {
            let context = egui::Context::default();
            crate::look::install(&context, true);
            let mut window = Self {
                context,
                panel: BrowserPanel::default(),
                time: 0.0,
            };
            for _ in 0..3 {
                window.frame(lines, Modifiers::NONE, Vec::new());
            }
            window
        }

        fn frame(
            &mut self,
            lines: &[Line],
            modifiers: Modifiers,
            events: Vec<Input>,
        ) -> Vec<Choice> {
            // Short enough for a click, too long for a double click.
            self.time += 0.5;
            let view = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0));
            let modifiers = Input::ModifiersChanged(modifiers);
            let input = RawInput {
                screen_rect: Some(view),
                time: Some(self.time),
                events: std::iter::once(modifiers).chain(events).collect(),
                ..RawInput::default()
            };
            let mut choices = Vec::new();
            let panel = &mut self.panel;
            let mut output = self.context.run_ui(input, |ui| {
                choices.extend(panel.show(ui.ctx(), view, lines));
            });
            output.textures_delta.clear();
            choices
        }

        fn click(
            &mut self,
            lines: &[Line],
            pos: Pos2,
            button: PointerButton,
            modifiers: Modifiers,
        ) -> Vec<Choice> {
            let press = |pressed| Input::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            };
            let mut choices = Vec::new();
            for event in [Input::PointerMoved(pos), press(true), press(false)] {
                choices.extend(self.frame(lines, modifiers, vec![event]));
            }
            choices
        }

        /// Where the clouds are, found by clicking up the card, not as far as its title.
        fn places(&mut self, lines: &[Line], top: &str) -> HashMap<String, Pos2> {
            let mut places = HashMap::new();
            for y in (0..500).rev().step_by(8) {
                let at = Pos2::new(130.0, y as f32);
                self.panel.selected.clear();
                self.click(lines, at, PointerButton::Primary, Modifiers::NONE);
                for label in selected(&self.panel, lines) {
                    places.insert(label, at);
                }
                if places.contains_key(top) {
                    break;
                }
            }
            places
        }
    }

    #[test]
    fn shift_and_ctrl_reach_the_selection_and_deleted_clouds_leave_it() {
        let lines = scans(&["a", "b", "c", "d"]);
        let mut window = Window::new(&lines);
        let places = window.places(&lines, "a");
        let mut click = |label: &str, modifiers| {
            window.click(&lines, places[label], PointerButton::Primary, modifiers);
            selected(&window.panel, &lines)
        };
        assert_eq!(click("a", Modifiers::NONE), ["a"]);
        assert_eq!(click("c", Modifiers::SHIFT), ["a", "b", "c"]);
        assert_eq!(click("b", Modifiers::CTRL), ["a", "c"]);
        assert_eq!(click("d", Modifiers::CTRL), ["a", "c", "d"]);
        window.frame(&scans(&["a", "b"]), Modifiers::NONE, Vec::new());
        let left = window.panel.selected_bodies();
        assert_eq!(left, [BodyId::OfPart("a".to_owned())]);
    }

    #[test]
    fn the_menu_of_a_selected_line_is_about_all_of_them() {
        let lines = scans(&["a", "b", "c"]);
        let scan = |name: &str| BodyId::OfPart(name.to_owned());
        let chosen = [scan("a"), scan("c")];
        let hide = chosen
            .clone()
            .map(|id| Choice::Eye(Item::Body(id), false))
            .to_vec();
        let mut found = Vec::new();
        // Each time the menu is opened on "a" and clicked a bit further down.
        for down in (10..150).step_by(10) {
            let mut window = Window::new(&lines);
            let place = window.places(&lines, "a")["a"];
            window.panel.selected = chosen.clone().map(Item::Body).to_vec();
            window.click(&lines, place, PointerButton::Secondary, Modifiers::NONE);
            assert_eq!(window.panel.selected.len(), 2, "the click keeps them");
            window.frame(&lines, Modifiers::NONE, Vec::new());
            let entry = place + vec2(40.0, down as f32);
            let choices = window.click(&lines, entry, PointerButton::Primary, Modifiers::NONE);
            if !choices.is_empty() && !found.contains(&choices) {
                found.push(choices);
            }
        }
        assert!(
            found.contains(&vec![Choice::Delete(chosen.to_vec())]),
            "{found:?}"
        );
        assert!(found.contains(&hide), "{found:?}");
    }
}
