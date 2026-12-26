//! The Browser: what is open, as a tree over the 3D view. It is built like
//! SolidCraft's (story J-05): one root, its origin, and a flat folder of point clouds.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{self, Id, Order, Rect, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::browser::{
    Browser, BrowserState, Event, FoldMemory, Header, Node, NodeId, NodeMenu, Selectable, Style,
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
    /// The marker of the timeline goes behind so many steps.
    RollTo(usize),
}

#[derive(Default)]
pub struct BrowserPanel {
    state: BrowserState,
    folds: FoldMemory,
    selected: Option<Item>,
}

impl BrowserPanel {
    /// The point cloud that was clicked last. It can be gone by now.
    pub fn selected_body(&self) -> Option<&BodyId> {
        match self.selected.as_ref()? {
            Item::Body(id) => Some(id),
            _ => None,
        }
    }

    /// Draws the card in the top left corner of the view.
    pub fn show(&mut self, context: &egui::Context, view: Rect, lines: &[Line]) -> Vec<Choice> {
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
        let choices = events.into_iter().filter_map(|e| self.react(e, lines));
        choices.collect()
    }

    fn tree(&mut self, ui: &mut egui::Ui, lines: &[Line]) -> Vec<Event> {
        let (folds, selected) = (&self.folds, self.selected.as_ref());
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
                rows.row(Node {
                    id,
                    key: &key,
                    row: Row {
                        depth: line.depth,
                        fold: line.folds.map(|open| folds.is_open(&key, open)),
                        eye: line.eye,
                        icon: line.icon,
                        label: &line.label,
                        name: true,
                        selected: selected == Some(&line.item),
                        dim: line.is_dimmed || line.eye == Some(false),
                        // There is only one, so it is always the active one.
                        radio: (line.item == Item::Root).then_some(true),
                        ..Default::default()
                    },
                    select: Selectable::Yes(0),
                    menu: if line.menu.is_empty() {
                        NodeMenu::None
                    } else {
                        NodeMenu::Items(&menu)
                    },
                    ..Default::default()
                });
            }
        });
        output.events
    }

    fn react(&mut self, event: Event, lines: &[Line]) -> Option<Choice> {
        let find = |id: NodeId| lines.iter().find(|line| line.id() == id);
        let item = |id: NodeId| find(id).map(|line| line.item.clone());
        match event {
            Event::Select { id, .. } => {
                self.selected = item(id);
                None
            }
            Event::Fold { id, open } => {
                let line = find(id)?;
                self.folds.set_open(&line.key(), line.folds?, open);
                None
            }
            Event::Open(id) => {
                let line = find(id)?;
                if let Some(is_open) = line.folds {
                    self.folds.toggle(&line.key(), is_open);
                    return None;
                }
                Some(Choice::Open(line.item.clone()))
            }
            Event::Eye { id, visible } => Some(Choice::Eye(item(id)?, visible)),
            Event::Action { id, action, .. } => {
                let line = find(id)?;
                let action = line.menu.iter().find(|a| a.name() == action)?;
                Some(match (action, line.eye) {
                    (Action::ShowHide, Some(is_visible)) => {
                        Choice::Eye(line.item.clone(), !is_visible)
                    }
                    _ => Choice::Menu(line.item.clone(), *action),
                })
            }
            _ => None,
        }
    }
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
            eye: Some(cloud.is_visible),
            is_dimmed: !self.is_folder_visible,
            menu: cloud_menu(&cloud.id),
            ..Line::new(Item::Body(cloud.id), 2, cloud.name, "point")
        }));
        lines
    }
}

fn cloud_menu(id: &BodyId) -> Vec<Action> {
    match id {
        // It is not in the part yet, so it can't be taken out.
        BodyId::Scan => vec![Action::EditCloud, Action::ShowHide],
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
        assert_eq!(panel.react(close, &lines), None);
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
            Some(Choice::Open(item.clone()))
        );
        let action = |id, name: &str| Event::Action {
            id,
            action: name.to_owned(),
            params: None,
        };
        let expected = Choice::Menu(item.clone(), Action::Delete);
        assert_eq!(panel.react(action(id, "Delete"), &lines), Some(expected));
        let hide = Choice::Eye(item, false);
        assert_eq!(panel.react(action(id, "Show/Hide"), &lines), Some(hide));
        assert_eq!(panel.react(action(id, "Close Part"), &lines), None);
        let new_scan = find(&lines, "New Scan").id();
        assert_eq!(
            panel.react(action(new_scan, "Delete"), &lines),
            None,
            "it is not in the part yet"
        );
        assert_eq!(panel.react(Event::Open(7), &lines), None, "gone meanwhile");
    }
}
