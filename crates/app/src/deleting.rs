//! Asks before several point clouds are taken out of a part at once, in
//! SolidCraft's dialog (story U-16). There is no undo.

use eframe::egui::{self, Id, Key, Modifiers};
use engine::PartCommand;
use solidcraft_ui_kit::{Action, Confirm, Tone};

use crate::commands::BodyId;
use crate::forms;

/// More names than this would make the dialog too tall.
const MOST_NAMES: usize = 8;

/// What is deleted together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    scans: Vec<String>,
    and_merge: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    None,
    Delete,
    Keep,
}

impl Deletion {
    /// `None` if nothing of it is in the part.
    pub fn of(clouds: &[BodyId]) -> Option<Self> {
        let scans = clouds.iter().filter_map(|id| match id {
            BodyId::OfPart(name) | BodyId::Waiting(name) => Some(name.clone()),
            BodyId::Merged | BodyId::Scan => None,
        });
        let deletion = Self {
            scans: scans.collect(),
            and_merge: clouds.contains(&BodyId::Merged),
        };
        (deletion.count() > 0).then_some(deletion)
    }

    fn count(&self) -> usize {
        self.scans.len() + usize::from(self.and_merge)
    }

    /// One alone is deleted at once.
    pub fn needs_question(&self) -> bool {
        self.count() > 1
    }

    pub fn includes_merge(&self) -> bool {
        self.and_merge
    }

    pub fn command(self) -> PartCommand {
        if self.scans.is_empty() {
            return PartCommand::DeleteMerge;
        }
        PartCommand::RemoveScans {
            names: self.scans,
            and_merge: self.and_merge,
        }
    }

    fn text(&self) -> String {
        let merged = self.and_merge.then_some("Merged Body");
        let names = self.scans.iter().map(String::as_str).chain(merged);
        let mut lines: Vec<_> = names.take(MOST_NAMES).map(str::to_owned).collect();
        if let Some(more) = self.count().checked_sub(MOST_NAMES + 1) {
            lines.push(format!("and {} more", more + 1));
        }
        let names = lines.join("\n");
        format!("{names}\n\nThe files of the scans are kept in the part's folder.")
    }

    pub fn show(&self, context: &egui::Context) -> Answer {
        let title = format!("Delete {} point clouds?", self.count());
        let dialog = Confirm::new(Id::unique("deleting"), "delete", &title)
            .tone(Tone::Danger)
            .actions("Delete", "Cancel", None);
        match dialog.show(context, true, |ui| forms::note(ui, &self.text())) {
            (true, _) | (_, Action::Cancel) => Answer::Keep,
            (_, Action::Ok) => Answer::Delete,
            _ => Answer::None,
        }
    }
}

/// Del or Backspace, unless a field has the keyboard.
pub fn is_key_pressed(context: &egui::Context) -> bool {
    !context.egui_wants_keyboard_input()
        && context.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Delete)
                || input.consume_key(Modifiers::NONE, Key::Backspace)
        })
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Pos2, RawInput, Rect, vec2};

    use super::*;

    fn scans(count: usize) -> Vec<BodyId> {
        let names = (0..count).map(|i| format!("scan-{i}"));
        names.map(BodyId::OfPart).collect()
    }

    /// One picture, with this key pressed.
    fn draw(context: &egui::Context, time: f64, key: Option<Key>, run: impl FnMut(&mut egui::Ui)) {
        let event = key.map(|key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 700.0))),
            time: Some(time),
            events: event.into_iter().collect(),
            ..RawInput::default()
        };
        context.run_ui(input, run).textures_delta.clear();
    }

    #[test]
    fn only_several_clouds_need_a_question() {
        assert_eq!(Deletion::of(&[]), None);
        assert_eq!(Deletion::of(&[BodyId::Scan]), None, "not in the part yet");
        let waiting = Deletion::of(&[BodyId::Waiting("scan".to_owned())]).unwrap();
        assert_eq!(waiting.scans, ["scan"]);
        let one = Deletion::of(&scans(1)).unwrap();
        assert!(!one.needs_question());
        let names = vec!["scan-0".to_owned()];
        let expected = PartCommand::RemoveScans {
            names: names.clone(),
            and_merge: false,
        };
        assert_eq!(one.command(), expected);
        let merge = Deletion::of(&[BodyId::Merged]).unwrap();
        assert!(!merge.needs_question());
        assert_eq!(merge.command(), PartCommand::DeleteMerge);
        let both = Deletion::of(&[&scans(1)[..], &[BodyId::Merged]].concat()).unwrap();
        assert!(both.needs_question());
        let expected = PartCommand::RemoveScans {
            names,
            and_merge: true,
        };
        assert_eq!(both.command(), expected);
    }

    #[test]
    fn a_long_list_is_cut() {
        let text = |count| Deletion::of(&scans(count)).unwrap().text();
        assert!(!text(MOST_NAMES).contains("more"));
        assert!(text(MOST_NAMES + 1).contains("and 1 more"));
        assert!(text(MOST_NAMES + 3).contains("and 3 more"));
    }

    #[test]
    fn enter_deletes_and_escape_keeps() {
        let deletion = Deletion::of(&scans(2)).unwrap();
        for (key, expected) in [
            (Key::Enter, Answer::Delete),
            (Key::Escape, Answer::Keep),
            (Key::Delete, Answer::None),
        ] {
            let context = egui::Context::default();
            crate::look::install(&context, true);
            let mut answer = Answer::None;
            // It needs a picture to find its size before it answers.
            for (time, key) in [(0.0, None), (0.1, None), (0.2, Some(key))] {
                draw(&context, time, key, |ui| {
                    let now = deletion.show(ui.ctx());
                    if now != Answer::None {
                        answer = now;
                    }
                });
            }
            assert_eq!(answer, expected, "{key:?}");
        }
    }

    #[test]
    fn typing_in_a_field_deletes_no_cloud() {
        for (is_typing, key, expected) in [
            (false, Key::Delete, true),
            (false, Key::Backspace, true),
            (false, Key::A, false),
            (true, Key::Delete, false),
            (true, Key::Backspace, false),
        ] {
            let context = egui::Context::default();
            let (mut text, mut is_pressed) = ("name".to_owned(), false);
            for (time, key) in [(0.0, None), (0.1, Some(key))] {
                draw(&context, time, key, |ui| {
                    let field = ui.text_edit_singleline(&mut text);
                    if is_typing {
                        field.request_focus();
                    }
                    is_pressed |= is_key_pressed(ui.ctx());
                });
            }
            assert_eq!(is_pressed, expected, "{key:?}, typing: {is_typing}");
        }
    }
}
