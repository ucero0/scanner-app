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

use crate::commands::CloudId;

pub const WIDTH: f32 = 250.0;

/// What a line of the tree stands for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    /// The new or opened scan with its points and markers.
    Scan,
    Markers,
    Cloud(CloudId),
    /// The open project.
    Part,
    Position(String),
    SavedScans,
    SavedScan(PathBuf),
    Recordings,
    Recording(PathBuf),
    Projects,
    Project(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    EditCloud,
    /// Hides the other clouds.
    ShowOnly,
    AddToProject,
    TakeOut,
    CloseProject,
    Refresh,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::EditCloud => "Edit",
            Self::ShowOnly => "Show Only This",
            Self::AddToProject => "Add to Project",
            Self::TakeOut => "Take Out of the Project",
            Self::CloseProject => "Close Project",
            Self::Refresh => "Refresh",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::EditCloud => "settings",
            Self::ShowOnly => "eye",
            Self::AddToProject => "add_scan",
            Self::TakeOut | Self::CloseProject => "close",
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
    /// Whether the 3D view shows it now, for the scan and the project.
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
    /// The round button in front of the scan and the project.
    Show(Item),
    Menu(Item, Action),
}

#[derive(Default)]
pub struct BrowserPanel {
    state: BrowserState,
    folds: FoldMemory,
    selected: Option<NodeId>,
}

impl BrowserPanel {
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
        let (folds, selected) = (&self.folds, self.selected);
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
                        selected: selected == Some(id),
                        dim: line.eye == Some(false),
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
                self.selected = Some(id);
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

fn menu_items(actions: &[Action]) -> Vec<MenuItem> {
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
            folder(Item::Position("a".into()), 1, false),
            Line::new(Item::Cloud(CloudId::Part("b".into())), 2, "b", "point"),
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
    fn events_name_the_thing_that_was_meant() {
        let mut lines = tree();
        lines[4].menu = vec![Action::Open, Action::AddToProject];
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
        let expected = Choice::Menu(item, Action::AddToProject);
        assert_eq!(
            panel.react(action("Add to Project"), &lines),
            Some(expected)
        );
        assert_eq!(panel.react(action("Close Project"), &lines), None);
        assert_eq!(panel.react(Event::Open(7), &lines), None, "gone meanwhile");
    }
}
