//! The tabs with their groups of large buttons above the 3D view.

use eframe::egui::{self, Align2, Id, Pos2, Rect, Ui, vec2};
use solidcraft_theme::{AccentRamp, TabAccent, Tokens};
use solidcraft_ui_kit::menu::{self, Item, Menu};
use solidcraft_ui_kit::ribbon::{self, Action, ButtonSize, TabAction, TabHandles};

use crate::commands::Command;

pub const HEIGHT: f32 = ribbon::TAB_ROW_HEIGHT + ribbon::GROUP_HEIGHT;
const MENU_WIDTH: f32 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Scan,
    Part,
    View,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Scan, Self::Part, Self::View];

    fn name(self) -> &'static str {
        match self {
            Self::Scan => "Scan",
            Self::Part => "Part",
            Self::View => "View",
        }
    }
}

pub struct Tool {
    pub command: Command,
    pub label: &'static str,
    pub icon: &'static str,
    pub is_enabled: bool,
    pub is_on: bool,
}

impl Tool {
    pub fn new(command: impl Into<Command>, label: &'static str, icon: &'static str) -> Self {
        Self {
            command: command.into(),
            label,
            icon,
            is_enabled: true,
            is_on: false,
        }
    }

    pub fn enabled(self, is_enabled: bool) -> Self {
        Self { is_enabled, ..self }
    }

    pub fn on(self, is_on: bool) -> Self {
        Self { is_on, ..self }
    }
}

pub struct Group {
    pub name: &'static str,
    pub tools: Vec<Tool>,
}

pub struct Ribbon {
    pub tab: Tab,
    /// The open menu of a group: which one, and where.
    menu: Option<(usize, Pos2)>,
}

impl Ribbon {
    pub fn new() -> Self {
        Self {
            tab: Tab::Scan,
            menu: None,
        }
    }

    /// Returns the clicked command. `groups` belong to the current tab.
    pub fn show(&mut self, ui: &mut Ui, area: Rect, groups: &[Group]) -> Option<Command> {
        let tokens = Tokens::get();
        ui.painter().rect_filled(area, 0.0, tokens.toolbar);
        let accent = TabAccent::for_ramp(&tokens, AccentRamp::Main);
        let (tabs, buttons) = area.split_top_bottom_at_y(area.top() + ribbon::TAB_ROW_HEIGHT);
        let chosen_tab = show_tabs(ui, tabs, self.tab, accent);
        if let Some(tab) = chosen_tab {
            self.menu = None;
            self.tab = tab;
        }
        let ids: Vec<Vec<String>> = groups
            .iter()
            .enumerate()
            .map(|(g, group)| (0..group.tools.len()).map(|t| format!("{g}.{t}")).collect())
            .collect();
        let find = |id: &str| {
            let (group, tool) = id.split_once('.')?;
            let group = groups.get(group.parse::<usize>().ok()?)?;
            group.tools.get(tool.parse::<usize>().ok()?)
        };
        let row = ribbon::Row {
            groups: groups
                .iter()
                .zip(&ids)
                .enumerate()
                .map(|(i, (group, ids))| self.group(i, group, ids))
                .collect(),
            labels: true,
            small_icons: false,
            accent,
            exit: false,
            reveal: None,
            more_tip: "More",
            handles: HANDLES,
        };
        let mut more = |group: usize| groups.get(group).map(|g| items(g, &ids[group]));
        let out = ribbon::show(ui, &row, buttons, &mut more);
        let mut clicked = out.menu_picked.first().map(|item| item.id.clone());
        for action in out.actions {
            match action {
                Action::Run { id, .. } => clicked = Some(id),
                Action::Section { group } | Action::Open { group } => {
                    let is_open = self.menu.is_some_and(|(open, _)| open == group);
                    let place = out.groups.iter().find(|g| g.group == group);
                    let place = place.filter(|_| !is_open);
                    self.menu = place.map(|g| (group, g.rect.left_bottom()));
                    // The same click must not close it again.
                    return None;
                }
                Action::Menu { .. } | Action::Drop { .. } => {}
            }
        }
        let from_menu = self.show_menu(ui, groups, &ids);
        let clicked = clicked.or(from_menu)?;
        self.menu = None;
        let tool = find(&clicked).filter(|t| t.is_enabled)?;
        Some(tool.command.clone())
    }

    fn group<'a>(&self, index: usize, group: &'a Group, ids: &'a [String]) -> ribbon::Group<'a> {
        let buttons = group
            .tools
            .iter()
            .zip(ids)
            .map(|(tool, id)| ribbon::Button {
                id,
                run: id,
                label: tool.label,
                name: tool.label,
                icon: tool.icon,
                size: ButtonSize {
                    width: ribbon::BUTTON_MAX_WIDTH,
                    min_width: ribbon::BUTTON_MIN_WIDTH,
                },
                enabled: tool.is_enabled,
                planned: false,
                pressed: tool.is_on,
                exit: false,
                split: None,
                app_paints: false,
                covers: &[],
            });
        ribbon::Group {
            key: group.name,
            name: group.name,
            label: group.name,
            tip: group.name,
            buttons: buttons.collect(),
            cells: Vec::new(),
            commands: ids.iter().map(String::as_str).collect(),
            icon: group.tools.first().map(|t| t.icon),
            enabled: true,
            open: self.menu.is_some_and(|(open, _)| open == index),
            running: None,
            more: Vec::new(),
        }
    }

    /// The same commands as a list. In a narrow window, not all have a button.
    fn show_menu(&mut self, ui: &Ui, groups: &[Group], ids: &[Vec<String>]) -> Option<String> {
        let (index, place) = self.menu?;
        let items = items(groups.get(index)?, &ids[index]);
        let area = egui::Area::new(Id::unique("ribbon menu"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_TOP)
            .constrain(true)
            .fixed_pos(place + vec2(0.0, 2.0));
        let shown = area.show(ui.ctx(), |ui| {
            Menu::frame().show(ui, |ui| {
                Menu::show(ui, MENU_WIDTH, |ui| {
                    let picked = items.iter().filter_map(|item| menu::list_row(ui, item));
                    picked.last().map(|item| item.id)
                })
            })
        });
        let is_closed = ui.input(|i| {
            let clicked = i.pointer.any_pressed().then(|| i.pointer.interact_pos());
            let is_outside = |p: Pos2| !shown.response.rect.contains(p);
            i.key_pressed(egui::Key::Escape) || clicked.flatten().is_some_and(is_outside)
        });
        if is_closed {
            self.menu = None;
        }
        shown.inner.inner
    }
}

fn items(group: &Group, ids: &[String]) -> Vec<Item> {
    let tools = group.tools.iter().zip(ids);
    let items = tools.map(|(tool, id)| {
        let item = Item::action(id, tool.label, tool.icon).on(tool.is_enabled);
        if tool.is_on { item.checked(true) } else { item }
    });
    items.collect()
}

fn show_tabs(ui: &mut Ui, area: Rect, active: Tab, accent: TabAccent) -> Option<Tab> {
    let tabs = Tab::ALL.map(|tab| ribbon::Tab {
        id: tab.name(),
        label: tab.name(),
        accent,
        contextual: false,
        aliases: &[],
    });
    let row = ribbon::Tabs {
        tabs: tabs.into(),
        active: active.name(),
        add: None,
        menu_open_from: &|_| false,
        search_width: 0.0,
        fold_search: false,
        buttons: Vec::new(),
        floating: false,
        underline: None,
        handles: TabHandles {
            tab: "tab:",
            tab_rect: "tab_rect:",
            add: "tab_add",
            action: "tab_action:",
        },
    };
    let out = ribbon::tabs(ui, &row, area);
    let chosen = out.actions.into_iter().find_map(|action| match action {
        TabAction::Select { index, .. } => Some(index),
        _ => None,
    });
    Tab::ALL.get(chosen?).copied()
}

/// Names of the parts for test programs of the kit.
const HANDLES: ribbon::Handles<'static> = ribbon::Handles {
    button: &["ribbon:"],
    button_rect: "ribbon_rect:",
    split: "ribbon_split:",
    cell: &["ribbon_cell:"],
    collapsed: "ribbon_collapsed:",
    section: "ribbon_section:",
    section_target: "ribbon_section_target:",
    group: "ribbon_group:",
    running: "ribbon_running:",
    reveal: "ribbon_reveal",
    more: "ribbon_more",
    more_row: "ribbon_more:",
    collapsed_count: "ribbon_collapsed_count",
    more_count: "ribbon_more_count",
    trimmed_count: "ribbon_trimmed_count",
    drag: "ribbon_drag",
    drag_remove: "ribbon_drag_remove",
};
