//! Asks about a scan that would be lost when the window closes, in SolidCraft's
//! dialog (story U-15).

use eframe::egui::{self, Id};
use engine::Phase;
use solidcraft_ui_kit::{Action, Confirm, Tone};

use crate::forms;

/// What closing now would end or lose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    LaserScan,
    HdTurn,
    Unsaved,
}

impl Question {
    /// `None` when nothing would be lost. `is_unique` as in
    /// [`engine::Controller::has_unique_scan`].
    pub fn about(phase: Phase, is_scanner: bool, is_unique: bool) -> Option<Self> {
        match phase {
            Phase::HdTurn => Some(Self::HdTurn),
            Phase::Scanning | Phase::Paused if is_scanner => Some(Self::LaserScan),
            Phase::Finishing if is_scanner => Some(Self::Unsaved),
            _ => is_unique.then_some(Self::Unsaved),
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::LaserScan => {
                "The scan is paused and the laser is off. Save ends the scan and keeps what it \
                 has so far. Cancel lets you go on with it."
            }
            Self::HdTurn => {
                "The turn in HD is still running. Save and Don't Save both stop it. Its pictures \
                 so far stay in the recordings folder either way."
            }
            Self::Unsaved => "The last scan is not saved. It is lost if you don't save it.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    /// Nobody wants to close the window.
    No,
    Asking(Question),
    /// The scan ends first.
    Saving,
    /// It is saved, and the part gets it.
    Adding,
    /// Nothing is lost any more, or the user doesn't mind.
    Allowed,
}

impl Closing {
    /// The dialog is open.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Asking(_) | Self::Saving | Self::Adding)
    }

    /// Draws the dialog, and returns what comes after it.
    pub fn show(self, context: &egui::Context) -> Self {
        let (text, save, others) = match self {
            Self::No | Self::Allowed => return self,
            Self::Asking(question) => (question.text(), "Save", Some("Don't Save")),
            Self::Saving | Self::Adding => ("Saving the scan...", "", None),
        };
        let dialog = Confirm::new(
            Id::unique("closing"),
            "save",
            "Save the scan before closing?",
        )
        .tone(Tone::Warning)
        .actions(save, "Cancel", others)
        .secondary_left();
        let is_question = matches!(self, Self::Asking(_));
        match dialog.show(context, is_question, |ui| forms::note(ui, text)) {
            (true, _) | (_, Action::Cancel) => Self::No,
            (_, Action::Ok) if is_question => Self::Saving,
            (_, Action::Apply) if is_question => Self::Allowed,
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

    use super::*;

    const ASKING: Closing = Closing::Asking(Question::Unsaved);

    /// What the dialog becomes after this key.
    fn press(closing: Closing, key: Key) -> Closing {
        let context = egui::Context::default();
        crate::look::install(&context, true);
        let mut after = closing;
        // It needs a picture to find its size before it answers.
        for (time, is_pressed) in [(0.0, false), (0.1, false), (0.2, true)] {
            let event = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 700.0))),
                time: Some(time),
                events: is_pressed.then_some(event).into_iter().collect(),
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| after = after.show(ui.ctx()));
            output.textures_delta.clear();
        }
        after
    }

    #[test]
    fn enter_saves_and_escape_keeps_the_window_open() {
        assert_eq!(press(ASKING, Key::Enter), Closing::Saving);
        assert_eq!(press(ASKING, Key::Escape), Closing::No);
        assert_eq!(press(ASKING, Key::A), ASKING);
        // Nothing can be pressed twice while it saves, but it can be called off.
        for closing in [Closing::Saving, Closing::Adding] {
            assert_eq!(press(closing, Key::Enter), closing);
            assert_eq!(press(closing, Key::Escape), Closing::No);
        }
    }

    #[test]
    fn it_only_asks_when_something_would_be_lost() {
        let about = Question::about;
        assert_eq!(about(Phase::Ready, true, false), None);
        assert_eq!(about(Phase::Ready, true, true), Some(Question::Unsaved));
        for phase in [Phase::Scanning, Phase::Paused] {
            assert_eq!(about(phase, true, false), Some(Question::LaserScan));
            assert_eq!(about(phase, false, false), None, "a recording stays");
        }
        assert_eq!(
            about(Phase::Finishing, true, false),
            Some(Question::Unsaved)
        );
        assert_eq!(about(Phase::HdTurn, true, false), Some(Question::HdTurn));
    }
}
