//! The steps that made the part, in order, in a strip below the 3D view. The
//! strip and its marker are SolidCraft's.

use eframe::egui::{Id, Pos2, Rect, Ui, Vec2};
use part::{Merge, Scan};
use solidcraft_theme::{AccentRamp, TabAccent, Tokens};
use solidcraft_ui_kit::history_bar::{self, Bar, Contents, Handles, Step, StepState, Strip};
use solidcraft_ui_kit::menu::Menu;
use solidcraft_ui_kit::{MenuAnchor, StatusTip, StripHeading};

use crate::browser_panel::{Action, Choice, Feature, Item, Line, menu_items};
use crate::commands::BodyId;

pub const HEIGHT: f32 = 40.0;
const MARKER_TIP: &str = "Drag to go back to an earlier step. The later steps are kept.";

#[derive(Default)]
pub struct Timeline {
    selected: Option<Item>,
    menu: Option<OpenMenu>,
}

struct OpenMenu {
    step: Line,
    at: Pos2,
    is_new: bool,
}

impl Timeline {
    /// The marker is behind the first `done` steps.
    pub fn show(&mut self, ui: &mut Ui, steps: &[Line], done: usize) -> Option<Choice> {
        let area = ui.max_rect();
        let heading = StripHeading::new(ui.painter(), "History");
        heading.paint(ui.painter(), area);
        let accent = TabAccent::for_ramp(&Tokens::get(), AccentRamp::Main);
        let bar = Bar {
            marker_tip: MARKER_TIP,
            accent,
            drag_accent: accent,
            marker: done,
            steps: steps.len(),
            floating: false,
            // Scans always come before what is calculated from them.
            reorder: false,
            handles: Handles {
                marker: "history:marker",
                step: "timeline:",
            },
        };
        let mut chips = Chips {
            steps,
            done,
            selected: self.selected.as_ref(),
        };
        let place = Rect::from_min_max(area.min + heading.width() * Vec2::X, area.max);
        let out = history_bar::strip(ui, &bar, area, place, "history", &mut chips);
        let mut choice = None;
        for action in out.actions {
            match action {
                history_bar::Action::Select { step, .. } => {
                    self.selected = step_at(steps, step).map(|s| s.item.clone());
                }
                history_bar::Action::Edit(step) => {
                    choice = step_at(steps, step).map(|s| Choice::Open(s.item.clone()));
                }
                history_bar::Action::Menu { step, at } => {
                    let step = step_at(steps, step).cloned();
                    self.selected = step.as_ref().map(|s| s.item.clone());
                    self.menu = step.map(|step| OpenMenu {
                        step,
                        at,
                        is_new: true,
                    });
                }
                history_bar::Action::Seek { slot, .. } => choice = Some(Choice::RollTo(slot)),
                history_bar::Action::Reorder { .. } => {}
            }
        }
        choice.or_else(|| self.show_menu(ui))
    }

    fn show_menu(&mut self, ui: &Ui) -> Option<Choice> {
        let menu = self.menu.as_mut()?;
        let is_new = std::mem::take(&mut menu.is_new);
        let (id, anchor) = (Id::unique("history menu"), MenuAnchor::Point(menu.at));
        let items = menu_items(&menu.step.menu);
        let out = Menu::popup(ui.ctx(), id, anchor, &items, is_new);
        let picked = out.picked.and_then(|picked| {
            let mut actions = menu.step.menu.iter();
            let action = actions.find(|a| a.name() == picked.id)?;
            Some(Choice::Menu(menu.step.item.clone(), *action))
        });
        if out.close || picked.is_some() {
            self.menu = None;
        }
        picked
    }
}

/// The strip knows a step by its place.
fn step_at(steps: &[Line], place: u64) -> Option<&Line> {
    steps.get(usize::try_from(place).ok()?)
}

struct Chips<'a> {
    steps: &'a [Line],
    done: usize,
    selected: Option<&'a Item>,
}

impl Contents for Chips<'_> {
    fn entries(&mut self, strip: &mut Strip<'_, '_>) {
        for (slot, step) in self.steps.iter().enumerate() {
            let tip = || StatusTip {
                head: step.label.clone(),
                error: None,
                warning: None,
                tail: step.count.clone(),
            };
            strip.step(&Step {
                id: slot as u64,
                slot,
                label: &step.label,
                icon: step.icon,
                icon_accent: None,
                state: StepState {
                    selected: self.selected == Some(&step.item),
                    rolled_back: slot >= self.done,
                    last_done: slot + 1 == self.done,
                    ..StepState::default()
                },
                error: false,
                warning: false,
                ink: None,
                tip: &tip,
                handle: None,
            });
        }
    }
}

/// The scans as they were added, then what is calculated from them, in the
/// order in which that happens.
pub fn steps(scans: &[Scan], has_own_axes: bool, merge: Option<Merge>) -> Vec<Line> {
    let scans = scans.iter().map(|scan| Line {
        count: "Scan".to_owned(),
        menu: vec![Action::EditBody, Action::ShowOnly, Action::TakeOut],
        ..Line::new(
            Item::Body(BodyId::OfPart(scan.name.clone())),
            0,
            &scan.name,
            "point",
        )
    });
    let mut steps: Vec<_> = scans.collect();
    if has_own_axes {
        steps.push(Line {
            count: "The part has its own origin".to_owned(),
            menu: vec![Action::DeleteFeature],
            ..Line::new(
                Item::Feature(Feature::AlignOrigin),
                0,
                "Align Origin",
                "origin",
            )
        });
    }
    if let Some(Merge { spacing }) = merge {
        steps.push(Line {
            count: format!("One body, {} mm between points", spacing.millimetres()),
            menu: vec![Action::EditFeature, Action::DeleteFeature],
            ..Line::new(Item::Feature(Feature::Merge), 0, "Merge Bodies", "merge")
        });
    }
    steps
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, Event, Modifiers, PointerButton, RawInput, pos2, vec2};
    use nalgebra::Isometry3;
    use part::Motion;

    use super::*;

    #[test]
    fn scans_come_as_they_were_added_and_then_the_features() {
        let scans = ["one", "two"];
        let added = scans.map(|name| Scan {
            name: name.to_owned(),
            file: format!("{name}.ply"),
            setup: 1,
            to_part: Motion(Isometry3::identity()),
        });
        let names = |has_own_axes, merge| {
            let steps = steps(&added, has_own_axes, merge);
            steps.into_iter().map(|s| s.label).collect::<Vec<_>>()
        };
        assert_eq!(names(false, None), scans);
        let all = names(true, Some(Merge::default()));
        assert_eq!(all[..2], scans);
        assert_eq!(all[2..], ["Align Origin", "Merge Bodies"]);
    }

    /// Moves the pointer along the places, a tenth of a second apart, with the
    /// button down where that is said. Returns what was chosen.
    fn point(moves: &[(f32, bool)]) -> Vec<Choice> {
        let context = Context::default();
        crate::look::install(&context, true);
        let mut timeline = Timeline::default();
        let steps = steps(&[], true, Some(Merge::default()));
        let mut done = steps.len();
        let mut chosen = Vec::new();
        let mut was_down = false;
        // The first frame only finds out where everything is.
        let first = moves[0].0;
        let moves = [(first, false), (first, false)]
            .into_iter()
            .chain(moves.iter().copied());
        for (frame, (x, pressed)) in moves.enumerate() {
            let pos = pos2(x, HEIGHT / 2.0);
            let mut events = vec![Event::PointerMoved(pos)];
            if pressed != was_down {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            was_down = pressed;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, HEIGHT))),
                time: Some(frame as f64 * 0.1),
                events,
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let choice = timeline.show(ui, &steps, done);
                if let Some(Choice::RollTo(count)) = choice {
                    done = count;
                }
                chosen.extend(choice);
            });
            output.textures_delta.clear();
        }
        chosen
    }

    #[test]
    fn a_double_click_opens_the_step_that_was_hit() {
        let opened = |x| point(&[(x, true), (x, false), (x, true), (x, false)]);
        let places = || (0..400).step_by(8).map(|x| x as f32);
        let is_open = |choice: &Choice| matches!(choice, Choice::Open(_));
        let hits: Vec<_> = places().flat_map(opened).filter(is_open).collect();
        let merge = Choice::Open(Item::Feature(Feature::Merge));
        let origin = Choice::Open(Item::Feature(Feature::AlignOrigin));
        assert_eq!(hits.first(), Some(&origin));
        assert_eq!(hits.last(), Some(&merge));
        let on_merge = places().rfind(|x| opened(*x).iter().any(is_open)).unwrap();
        let once = point(&[(on_merge, true), (on_merge, false)]);
        assert_eq!(once, [], "one click only selects");
    }

    #[test]
    fn the_marker_is_dragged_back_and_forth_over_the_steps() {
        let drag = |from| {
            let start = 40.0;
            point(&[
                (from, true),
                (from - 8.0, true),
                (start, true),
                (390.0, true),
                (390.0, false),
            ])
        };
        let dragged = (100..390).map(|x| drag(x as f32)).find(|c| !c.is_empty());
        let dragged = dragged.expect("the marker can be caught");
        assert!(dragged.contains(&Choice::RollTo(0)), "{dragged:?}");
        assert_eq!(dragged.last(), Some(&Choice::RollTo(2)));
    }
}
