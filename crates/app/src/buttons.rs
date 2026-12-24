//! The buttons on the scanner (story U-09). It does not matter who presses them:
//! somebody at the scanner, or the simulated buttons in the window.

use device_api::Button;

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

/// What the window has to do after a button on the scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    /// Start, pause or go on with the scan.
    Play,
    /// Steps to zoom in, or out when negative.
    Zoom(i32),
    /// The scan's brightness, still to be limited by the engine.
    Brightness(u32),
    None,
}

/// What a button on the scanner stands for now.
pub fn react(button: Button, dial: &mut Dial, brightness: u32) -> Reaction {
    let step = match button {
        Button::Play => return Reaction::Play,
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
            Reaction::Brightness(brightness.saturating_add_signed(step * BRIGHTNESS_STEP))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use device_api::other_scanner::NoScanners;
    use engine::{ScanCommand, Session};
    use turntable::TurntableError;

    use super::*;

    #[test]
    fn m_chooses_what_plus_and_minus_change() {
        let mut session = Session::new(Arc::new(|| {}), Arc::new(NoScanners), |_| {
            Err(TurntableError::NotFound)
        });
        let mut dial = Dial::Zoom;
        let mut press = |button| {
            let reaction = react(button, &mut dial, session.scan().brightness());
            if let Reaction::Brightness(level) = reaction {
                let command = ScanCommand::SetBrightness(level);
                session.execute(command.into()).unwrap();
            }
            (reaction, session.scan().brightness())
        };
        assert_eq!(press(Button::Plus), (Reaction::Zoom(1), 40));
        assert_eq!(press(Button::Minus), (Reaction::Zoom(-1), 40));
        press(Button::Mode);
        assert_eq!(press(Button::Plus).1, 40 + 15);
        (0..20).for_each(|_| _ = press(Button::Minus));
        assert_eq!(press(Button::Minus).1, 1);
        (0..20).for_each(|_| _ = press(Button::Plus));
        assert_eq!(press(Button::Plus).1, 200);
        press(Button::Mode);
        assert_eq!(press(Button::Plus).0, Reaction::Zoom(1));
        assert_eq!(press(Button::Play).0, Reaction::Play);
    }
}
