//! The buttons on the scanner (story U-09). Presses arrive through a queue, so
//! it does not matter who sends them: the scanner itself, or the simulated
//! buttons in the window.

use std::sync::mpsc::{Receiver, Sender, channel};

use device_api::Button;
use eframe::egui;

/// What + and - change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dial {
    Zoom,
    Brightness,
}

impl Dial {
    pub fn next(self) -> Self {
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
