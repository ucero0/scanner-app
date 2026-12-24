//! The buttons on the scanner (story U-09). Presses arrive through a queue, so
//! it does not matter who sends them: the scanner itself, or the simulated
//! buttons in the window.

use std::sync::mpsc::{Receiver, Sender, channel};

use device_api::Button;
use eframe::egui;
use engine::Controller;

/// How much one press of + or - changes it.
const BRIGHTNESS_STEP: i32 = 15;

/// What + and - change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dial {
    Zoom,
    Brightness,
}

impl Dial {
    fn next(self) -> Self {
        match self {
            Self::Zoom => Self::Brightness,
            Self::Brightness => Self::Zoom,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Zoom => "zoom",
            Self::Brightness => "laser brightness",
        }
    }
}

/// Sends button presses to the window, from any thread.
#[derive(Clone)]
pub struct Remote {
    presses: Sender<Button>,
    context: egui::Context,
}

impl Remote {
    pub fn new(context: egui::Context) -> (Self, Receiver<Button>) {
        let (presses, receiver) = channel();
        (Self { presses, context }, receiver)
    }

    pub fn press(&self, button: Button) {
        // Without a window there is nothing to control.
        _ = self.presses.send(button);
        self.context.request_repaint();
    }
}

/// What the window has to do after a button on the scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    None,
    /// Empty the view for a new scan.
    Started,
    /// Steps to zoom in, or out when negative.
    Zoom(i32),
}

/// Does what a button on the scanner stands for.
pub fn react(button: Button, dial: &mut Dial, controller: &mut Controller) -> Reaction {
    let step = match button {
        Button::Play if controller.play() => return Reaction::Started,
        Button::Play => return Reaction::None,
        Button::Mode => {
            *dial = dial.next();
            return Reaction::None;
        }
        Button::Plus => 1,
        Button::Minus => -1,
    };
    match dial {
        Dial::Zoom => Reaction::Zoom(step),
        Dial::Brightness => {
            let level = controller.brightness();
            controller.set_brightness(level.saturating_add_signed(step * BRIGHTNESS_STEP));
            Reaction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use device_api::other_scanner::NoScanners;

    use super::*;

    #[test]
    fn m_chooses_what_plus_and_minus_change() {
        let mut controller = Controller::new(Arc::new(|| {}), Arc::new(NoScanners), |_| {});
        let mut dial = Dial::Zoom;
        let mut press = |button| {
            let reaction = react(button, &mut dial, &mut controller);
            (reaction, controller.brightness())
        };
        assert_eq!(press(Button::Plus), (Reaction::Zoom(1), 40));
        assert_eq!(press(Button::Minus), (Reaction::Zoom(-1), 40));
        press(Button::Mode);
        assert_eq!(press(Button::Plus), (Reaction::None, 40 + 15));
        (0..20).for_each(|_| _ = press(Button::Minus));
        assert_eq!(press(Button::Minus).1, 1);
        (0..20).for_each(|_| _ = press(Button::Plus));
        assert_eq!(press(Button::Plus).1, 200);
        press(Button::Mode);
        assert_eq!(press(Button::Plus).0, Reaction::Zoom(1));
    }

    #[test]
    fn play_starts_nothing_before_something_is_chosen() {
        let mut controller = Controller::new(Arc::new(|| {}), Arc::new(NoScanners), |_| {});
        let reaction = react(Button::Play, &mut Dial::Zoom, &mut controller);
        assert_eq!(reaction, Reaction::None);
        assert!(controller.notice().unwrap().text().contains("New Scan"));
    }
}
