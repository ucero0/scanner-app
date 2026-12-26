//! The Browser: a tree of everything that is open or on disk, over the 3D view.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use eframe::egui::{self, Color32, Id, Order, Rect, vec2};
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

/// The two things that the 3D view can show. Each has its own origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    Scan,
    Part,
}

/// What was done to the bodies of a part. Each can be deleted again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    AlignOrigin,
    Merge,
}

/// What a line of the tree stands for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    /// The new or opened scan with its points and markers.
    Scan,
    Markers,
    Origin(Owner),
    OriginPart(Owner, OriginItem),
    /// The folder of all bodies. It hides them without closing their eyes.
    Bodies(Owner),
    Body(BodyId),
    /// In the timeline, not in the tree.
    Feature(Feature),
    /// The open part.
    Part,
    SavedScans,
    SavedScan(PathBuf),
    Recordings,
    Recording(PathBuf),
    SavedParts,
    SavedPart(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    EditBody,
    EditFeature,
    DeleteFeature,
    /// Hides the other clouds.
    ShowOnly,
    AddToPart,
    TakeOut,
    ClosePart,
    Refresh,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::EditBody => "Edit",
            Self::EditFeature => "Edit Feature",
            Self::DeleteFeature => "Delete",
            Self::ShowOnly => "Show Only This",
            Self::AddToPart => "Add to Part",
            Self::TakeOut => "Take Out of the Part",
            Self::ClosePart => "Close Part",
            Self::Refresh => "Refresh",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::EditBody | Self::EditFeature => "settings",
            Self::ShowOnly => "eye",
            Self::AddToPart => "add_scan",
            Self::DeleteFeature | Self::TakeOut | Self::ClosePart => "close",
            Self::Refresh => "refresh",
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
    /// Whether the 3D view shows it now, for the scan and the part.
    pub is_shown: Option<bool>,
    pub color: Option<Color32>,
    pub count: String,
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
            is_shown: None,
            color: None,
            count: String::new(),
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
    /// The round button in front of the scan and the part.
    Show(Item),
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
                        icon_ink: line.color,
                        label: &line.label,
                        name: true,
                        selected: selected == Some(&line.item),
                        dim: line.is_dimmed || line.eye == Some(false),
                        radio: line.is_shown,
                        count: &line.count,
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
                // The merged body has a form, although it has its scans below it.
                if let (Some(is_open), false) = (line.folds, matches!(line.item, Item::Body(_))) {
                    self.folds.toggle(&line.key(), is_open);
                    return None;
                }
                Some(Choice::Open(line.item.clone()))
            }
            Event::Eye { id, visible } => Some(Choice::Eye(item(id)?, visible)),
            Event::Activate(id) => Some(Choice::Show(item(id)?)),
            Event::Action { id, action, .. } => {
                let line = find(id)?;
                let action = line.menu.iter().find(|a| a.name() == action)?;
                Some(Choice::Menu(line.item.clone(), *action))
            }
            _ => None,
        }
    }
}

/// The Origin folder with the same lines as in SolidCraft.
pub fn origin_lines(owner: Owner, preferences: &Preferences) -> impl Iterator<Item = Line> {
    let is_shown = preferences.shows_origin;
    let eyes = preferences.origin_eyes;
    let folder = Line {
        folds: Some(false),
        eye: Some(is_shown),
        ..Line::new(Item::Origin(owner), 1, "Origin", "axes")
    };
    let items = OriginItem::ALL.into_iter().map(move |item| Line {
        eye: Some(eyes.is_open(item)),
        is_dimmed: !is_shown,
        ..Line::new(Item::OriginPart(owner, item), 2, item.name(), item.icon())
    });
    std::iter::once(folder).chain(items)
}

/// The folder that holds the bodies of a scan or a part.
pub fn bodies_line(owner: Owner, is_shown: bool) -> Line {
    Line {
        folds: Some(true),
        eye: Some(is_shown),
        ..Line::new(Item::Bodies(owner), 1, "Bodies", "folder")
    }
}

pub fn menu_items(actions: &[Action]) -> Vec<MenuItem> {
    let items = actions
        .iter()
        .map(|a| MenuItem::action(a.name(), a.name(), a.icon()));
    items.collect()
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

    fn tree() -> Vec<Line> {
        let folder = |item, depth, is_open| Line {
            folds: Some(is_open),
            ..Line::new(item, depth, "folder", "folder")
        };
        let scan = |name: &str| Line::new(Item::SavedScan(name.into()), 1, name, "point");
        vec![
            folder(Item::Part, 0, true),
            folder(Item::Bodies(Owner::Part), 1, false),
            Line::new(Item::Body(BodyId::OfPart("b".into())), 2, "b", "point"),
            folder(Item::SavedScans, 0, true),
            scan("one"),
            scan("two"),
        ]
    }

    #[test]
    fn closed_folders_hide_only_what_is_in_them() {
        let lines = tree();
        let mut panel = BrowserPanel::default();
        let labels = |panel: &BrowserPanel, is_searching| {
            let shown = lines_in_view(&lines, &panel.folds, is_searching);
            shown.map(|l| l.label.clone()).collect::<Vec<_>>()
        };
        let all = ["folder", "folder", "folder", "one", "two"];
        assert_eq!(labels(&panel, false), all);
        assert_eq!(labels(&panel, true).len(), lines.len());
        panel.react(Event::Open(lines[1].id()), &lines);
        assert_eq!(labels(&panel, false).len(), lines.len());
        let close = Event::Fold {
            id: lines[0].id(),
            open: false,
        };
        assert_eq!(panel.react(close, &lines), None);
        assert_eq!(labels(&panel, false), ["folder", "folder", "one", "two"]);
    }

    #[test]
    fn a_hidden_origin_keeps_the_eyes_of_its_items() {
        let lines = |shows_origin| {
            let preferences = Preferences {
                shows_origin,
                ..Preferences::default()
            };
            origin_lines(Owner::Part, &preferences).collect::<Vec<_>>()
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
        let mut lines = tree();
        lines[4].menu = vec![Action::Open, Action::AddToPart];
        let id = lines[4].id();
        let mut panel = BrowserPanel::default();
        let item = lines[4].item.clone();
        assert_eq!(
            panel.react(Event::Open(id), &lines),
            Some(Choice::Open(item.clone()))
        );
        let action = |name: &str| Event::Action {
            id,
            action: name.to_owned(),
            params: None,
        };
        let expected = Choice::Menu(item, Action::AddToPart);
        assert_eq!(panel.react(action("Add to Part"), &lines), Some(expected));
        assert_eq!(panel.react(action("Close Part"), &lines), None);
        assert_eq!(panel.react(Event::Open(7), &lines), None, "gone meanwhile");
    }
}
