//! Draws the toolbar: tabs with groups of large buttons above the 3D view. What is
//! on it is in `toolbar.rs`, and what is possible now in `offers.rs`.

use eframe::egui::{self, Align2, Id, Pos2, Rect, Response, RichText, Ui, vec2};
use solidcraft_theme::{AccentRamp, TabAccent, Tokens};
use solidcraft_ui_kit::menu::{Item, Menu, MenuItem};
use solidcraft_ui_kit::ribbon::{self, Action, ButtonSize, TabAction, TabHandles};
use solidcraft_ui_kit::{BackingTooltipExt, type_face};

use crate::commands::Command;
use crate::offers::Offer;
use crate::toolbar::{Section, Spec, Tab, Tool, sections};

pub const HEIGHT: f32 = ribbon::TAB_ROW_HEIGHT + ribbon::GROUP_HEIGHT;
const MENU_WIDTH: f32 = 200.0;
const TIP_WIDTH: f32 = 280.0;

struct Entry {
    spec: Spec,
    offer: Offer,
}

/// A section with what its tools can do now.
struct Group {
    section: &'static Section,
    entries: Vec<Entry>,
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

    /// Returns the clicked command.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        offer: impl Fn(Tool) -> Offer,
    ) -> Option<Command> {
        let tokens = Tokens::get();
        ui.painter().rect_filled(area, 0.0, tokens.toolbar);
        let accent = TabAccent::for_ramp(&tokens, AccentRamp::Main);
        let (tabs, buttons) = area.split_top_bottom_at_y(area.top() + ribbon::TAB_ROW_HEIGHT);
        if let Some(tab) = show_tabs(ui, tabs, self.tab, accent) {
            self.menu = None;
            self.tab = tab;
        }
        let entry = |tool: &Tool| Entry {
            spec: tool.spec(),
            offer: offer(*tool),
        };
        let groups = sections(self.tab).map(|section| Group {
            section,
            entries: section.tools.iter().map(entry).collect(),
        });
        let groups: Vec<_> = groups.collect();
        let row = ribbon::Row {
            groups: groups
                .iter()
                .enumerate()
                .map(|(i, group)| self.group(i, group))
                .collect(),
            labels: true,
            small_icons: false,
            accent,
            exit: false,
            reveal: None,
            more_tip: "More",
            handles: HANDLES,
        };
        let mut more = |group: usize| groups.get(group).map(items);
        let out = ribbon::show(ui, &row, buttons, &mut more);
        for button in out.buttons {
            let group = groups.get(button.group);
            if let Some(entry) = group.and_then(|g| g.entries.get(button.index)) {
                explain(button.response, entry);
            }
        }
        let find = |id: &str| {
            let mut entries = groups.iter().flat_map(|group| &group.entries);
            entries.find(|entry| entry.spec.id == id)
        };
        for (item, response) in out.menu_rows {
            if let Some(entry) = find(&item.id) {
                explain(response, entry);
            }
        }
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
        let from_menu = self.show_menu(ui, &groups);
        let clicked = clicked.or(from_menu)?;
        self.menu = None;
        find(&clicked)?.offer.command.clone().ok()
    }

    fn group<'a>(&self, index: usize, group: &'a Group) -> ribbon::Group<'a> {
        let Section { name, promoted, .. } = *group.section;
        let promoted = group.entries.iter().take(promoted);
        let buttons = promoted.map(|Entry { spec, offer }| ribbon::Button {
            id: spec.id,
            run: spec.id,
            label: offer.label,
            name: offer.label,
            icon: spec.icon,
            size: ButtonSize {
                width: ribbon::BUTTON_MAX_WIDTH,
                min_width: ribbon::BUTTON_MIN_WIDTH,
            },
            enabled: offer.command.is_ok(),
            planned: false,
            pressed: offer.is_on,
            exit: false,
            split: None,
            app_paints: false,
            covers: &[],
        });
        ribbon::Group {
            key: name,
            name,
            label: name,
            tip: name,
            buttons: buttons.collect(),
            cells: Vec::new(),
            commands: group.entries.iter().map(|entry| entry.spec.id).collect(),
            icon: group.entries.first().map(|entry| entry.spec.icon),
            enabled: true,
            open: self.menu.is_some_and(|(open, _)| open == index),
            running: None,
            more: Vec::new(),
        }
    }

    /// Every tool of the group. Not all have a button, above all in a narrow window.
    fn show_menu(&mut self, ui: &Ui, groups: &[Group]) -> Option<String> {
        let (index, place) = self.menu?;
        let group = groups.get(index)?;
        let area = egui::Area::new(Id::unique("ribbon menu"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_TOP)
            .constrain(true)
            .fixed_pos(place + vec2(0.0, 2.0));
        let shown = area.show(ui.ctx(), |ui| {
            Menu::frame().show(ui, |ui| {
                Menu::show(ui, MENU_WIDTH, |ui| {
                    let mut picked = None;
                    for (item, entry) in items(group).iter().zip(&group.entries) {
                        let row = MenuItem::from_item(item, false).show(ui);
                        if row.clicked() && item.enabled {
                            picked = Some(item.id.clone());
                        }
                        explain(row, entry);
                    }
                    picked
                })
            })
        });
        let is_closed = ui.input_mut(|i| {
            let clicked = i.pointer.any_pressed().then(|| i.pointer.interact_pos());
            let is_outside = |p: Pos2| !shown.response.rect.contains(p);
            // An open card must not take the same Escape.
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                || clicked.flatten().is_some_and(is_outside)
        });
        if is_closed {
            self.menu = None;
        }
        shown.inner.inner
    }
}

fn items(group: &Group) -> Vec<Item> {
    let items = group.entries.iter().map(|Entry { spec, offer }| {
        let why_not = offer.command.as_ref().err().cloned();
        let item = Item::action(spec.id, offer.label, spec.icon).off_because(why_not);
        if offer.is_on {
            item.checked(true)
        } else {
            item
        }
    });
    items.collect()
}

/// Says what the tool does while the mouse is on it, and why it is grey.
fn explain(response: Response, entry: &Entry) {
    let Entry { spec, offer } = entry;
    response.backing_on_hover_ui(|ui| {
        ui.set_max_width(TIP_WIDTH);
        let tokens = Tokens::get();
        let font = type_face::semibold(tokens.font_body);
        ui.label(RichText::new(offer.label).font(font));
        ui.label(spec.help);
        if let Err(why_not) = &offer.command {
            ui.label(RichText::new(why_not).color(tokens.warning));
        }
    });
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

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput, pos2};

    use super::*;

    const WIDTH: f32 = 1600.0;

    struct Screen {
        context: egui::Context,
        ribbon: Ribbon,
        time: f64,
    }

    impl Screen {
        fn new() -> Self {
            let context = egui::Context::default();
            crate::look::install(&context, true);
            Self {
                context,
                ribbon: Ribbon::new(),
                time: 0.0,
            }
        }

        /// One picture. Pause is grey.
        fn frame(&mut self, events: Vec<Event>) -> Option<Command> {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 700.0))),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let mut clicked = None;
            let ribbon = &mut self.ribbon;
            let mut output = self.context.run_ui(input, |ui| {
                let area = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, HEIGHT));
                let offer = |tool: Tool| Offer {
                    label: tool.spec().label,
                    command: match tool {
                        Tool::Pause => Err("No scan is running.".to_owned()),
                        Tool::Start => Ok(Command::Start),
                        Tool::DeleteMerge => Ok(Command::DeleteMerge),
                        _ => Ok(Command::Fit),
                    },
                    is_on: false,
                };
                clicked = clicked.take().or(ribbon.show(ui, area, offer));
            });
            output.textures_delta.clear();
            clicked
        }

        fn click(&mut self, pos: Pos2) -> Option<Command> {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            let pressed = self.frame(vec![button(true)]);
            let released = self.frame(vec![button(false)]);
            pressed.or(released)
        }

        /// Everything that a row of clicks this high reaches.
        fn click_along(&mut self, y: f32) -> Vec<Command> {
            let places = (0..WIDTH as usize).step_by(20);
            places
                .filter_map(|x| {
                    self.ribbon.menu = None;
                    self.click(pos2(x as f32, y))
                })
                .collect()
        }
    }

    #[test]
    fn a_button_runs_its_command_and_a_grey_one_nothing() {
        let mut screen = Screen::new();
        let clicked = screen.click_along(ribbon::TAB_ROW_HEIGHT + 25.0);
        assert!(clicked.contains(&Command::Start));
        assert!(clicked.contains(&Command::Fit));
        // It has no button, only a place in the menu.
        assert!(!clicked.contains(&Command::DeleteMerge));
    }

    #[test]
    fn the_menu_of_a_group_has_the_tools_without_a_button() {
        let mut screen = Screen::new();
        let combine = sections(Tab::Scan).position(|s| s.name == "Combine");
        let place = pos2(300.0, HEIGHT);
        let mut clicked = Vec::new();
        for y in (0..90).step_by(6) {
            screen.ribbon.menu = Some((combine.unwrap(), place));
            clicked.extend(screen.click(place + vec2(60.0, y as f32)));
        }
        assert!(clicked.contains(&Command::DeleteMerge), "{clicked:?}");
        screen.ribbon.menu = Some((combine.unwrap(), place));
        assert_eq!(screen.click(pos2(900.0, 500.0)), None);
        assert!(screen.ribbon.menu.is_none(), "a click beside it closes it");
    }

    #[test]
    fn escape_closes_an_open_menu() {
        let mut screen = Screen::new();
        screen.ribbon.menu = Some((0, pos2(100.0, HEIGHT)));
        screen.frame(Vec::new());
        assert!(screen.ribbon.menu.is_some());
        screen.frame(vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(screen.ribbon.menu.is_none());
    }
}
