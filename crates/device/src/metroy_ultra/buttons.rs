//! The buttons on the scanner (story U-09). The scanner has no message for
//! them: every stereo frame carries the last change of a button in its header.
//! The layout and the numbers come from reading Revo Scan's code (reference
//! section 21.3). Real presses of all four confirmed them on 2026-12-24.

use device_api::{Button, ButtonWatcher, RawFrame};

use super::stereo_frame::{decode, header_u32};

const NUMBER: usize = 0x08;
const LEVEL: usize = 0x09;
const TIME: usize = 0x0C;
/// The level while a button is held down. The SDK's log text says the opposite,
/// but the real scanner does it this way.
const DOWN: u8 = 1;

/// The numbers are key codes of Linux. Revo Scan swaps 0x72 and 0x9E for
/// scanners with certain serial numbers, which ours is not one of.
fn button(number: u8) -> Option<Button> {
    match number {
        0x48 | 0x72 => Some(Button::Play),
        // The button M.
        0x9E => Some(Button::Mode),
        0x60 | 0x73 => Some(Button::Plus),
        0x55 | 0x8B => Some(Button::Minus),
        _ => None,
    }
}

#[derive(Debug, Default)]
pub(super) struct Watcher {
    /// The scanner's time of the last press, in milliseconds. All frames repeat
    /// it while the button is down. `None` before the first frame.
    last: Option<u32>,
}

impl ButtonWatcher for Watcher {
    fn new_press(&mut self, raw: &RawFrame) -> Option<Button> {
        // The header of an incomplete image can't be trusted.
        let header = decode(raw).ok()?.header;
        let time = header_u32(header, TIME);
        let Some(last) = self.last else {
            self.last = Some(time);
            return None;
        };
        if header[LEVEL] != DOWN || time == last {
            return None;
        }
        self.last = Some(time);
        let number = header[NUMBER];
        let button = button(number);
        tracing::info!(number, time, ?button, "a button of the scanner was pressed");
        button
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::metroy_ultra::stereo_frame::{HEIGHT, WIDTH};

    /// Shows a watcher one frame after the other.
    struct Session {
        watcher: Watcher,
        frame: RawFrame,
    }

    impl Session {
        fn new() -> Self {
            Self {
                watcher: Watcher::default(),
                frame: RawFrame {
                    number: 0,
                    time: Duration::ZERO,
                    data: vec![0; 2 * WIDTH * HEIGHT],
                },
            }
        }

        /// `bytes` start at 0x08 in the header.
        fn see(&mut self, bytes: [u8; 8]) -> Option<Button> {
            self.frame.data[0x08..0x10].copy_from_slice(&bytes);
            self.watcher.new_press(&self.frame)
        }
    }

    const NOTHING_YET: [u8; 8] = [0; 8];

    #[test]
    fn real_presses_count_once_each() {
        // Every change in a recording of the real scanner (2026-12-24): the
        // button going down, then up.
        let recorded = [
            ([0x72, 1, 0, 0, 0x43, 0x0C, 0x7D, 0xAC], Some(Button::Play)),
            ([0x72, 0, 0, 0, 0x79, 0x0D, 0x7D, 0xAC], None),
            ([0x72, 1, 0, 0, 0x8A, 0x13, 0x7D, 0xAC], Some(Button::Play)),
            ([0x72, 0, 0, 0, 0xC0, 0x14, 0x7D, 0xAC], None),
            ([0x9E, 1, 0, 0, 0xB3, 0x23, 0x7D, 0xAC], Some(Button::Mode)),
            ([0x9E, 0, 0, 0, 0xEF, 0x24, 0x7D, 0xAC], None),
            ([0x9E, 1, 0, 0, 0x9B, 0x2C, 0x7D, 0xAC], Some(Button::Mode)),
            ([0x9E, 0, 0, 0, 0xD1, 0x2D, 0x7D, 0xAC], None),
            ([0x73, 1, 0, 0, 0x8E, 0x3B, 0x7D, 0xAC], Some(Button::Plus)),
            ([0x73, 0, 0, 0, 0x5C, 0x3C, 0x7D, 0xAC], None),
            ([0x73, 1, 0, 0, 0xAE, 0x49, 0x7D, 0xAC], Some(Button::Plus)),
            ([0x73, 0, 0, 0, 0x7D, 0x4A, 0x7D, 0xAC], None),
            ([0x8B, 1, 0, 0, 0x08, 0x59, 0x7D, 0xAC], Some(Button::Minus)),
            ([0x8B, 0, 0, 0, 0xD7, 0x59, 0x7D, 0xAC], None),
            ([0x8B, 1, 0, 0, 0xC5, 0x66, 0x7D, 0xAC], Some(Button::Minus)),
            ([0x8B, 0, 0, 0, 0x94, 0x67, 0x7D, 0xAC], None),
            ([0x72, 1, 0, 0, 0xF2, 0x78, 0x7D, 0xAC], Some(Button::Play)),
            ([0x72, 0, 0, 0, 0x36, 0x80, 0x7D, 0xAC], None),
        ];
        let mut session = Session::new();
        assert_eq!(session.see(NOTHING_YET), None);
        for (bytes, expected) in recorded {
            assert_eq!(session.see(bytes), expected, "{bytes:x?}");
            assert_eq!(session.see(bytes), None, "later frames repeat it");
        }
    }

    #[test]
    fn a_press_before_the_first_frame_does_not_count() {
        let next = [0x73, 1, 0, 0, 9, 0, 0, 0];
        for level in [0, 1] {
            let mut session = Session::new();
            assert_eq!(session.see([0x72, level, 0, 0, 5, 0, 0, 0]), None);
            assert_eq!(session.see([0x72, level, 0, 0, 5, 0, 0, 0]), None);
            assert_eq!(session.see([0x72, 0, 0, 0, 7, 0, 0, 0]), None);
            assert_eq!(session.see(next), Some(Button::Plus));
        }
    }

    #[test]
    fn only_known_numbers_are_buttons() {
        let known: Vec<_> = (0..=u8::MAX)
            .filter_map(|n| Some((n, button(n)?)))
            .collect();
        let expected = [
            (0x48, Button::Play),
            (0x55, Button::Minus),
            (0x60, Button::Plus),
            (0x72, Button::Play),
            (0x73, Button::Plus),
            (0x8B, Button::Minus),
            (0x9E, Button::Mode),
        ];
        assert_eq!(known, expected);
        let mut session = Session::new();
        session.see(NOTHING_YET);
        assert_eq!(session.see([0x10, 1, 0, 0, 5, 0, 0, 0]), None);
        let next = session.see([0x73, 1, 0, 0, 6, 0, 0, 0]);
        assert_eq!(next, Some(Button::Plus), "it goes on");
    }
}
