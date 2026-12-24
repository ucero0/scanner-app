//! Turns the laser off while the camera stays open, and checks in the pictures
//! that it really is off (story D-05).
//!
//! The scanner never confirms a command, so only the pictures can tell.

use std::time::Duration;

use device_api::{Model, RawFrame, VideoError};
use recon::LineSettings;

use crate::ScanError;
use crate::camera_images::Detections;
use crate::control::Light;

/// Only the laser makes unbroken lines this long. The calibration images
/// without laser have shorter pieces only, from the edges of the bright dots.
const LINE_ROWS: usize = 40;
/// Cross lines change direction from frame to frame, so one is not enough.
const FRAMES: usize = 4;
/// Frames taken before the command can still arrive after it. About half a
/// second; counted in frames, so that a slow computer gets the same chance.
const PATIENCE: usize = 44;
/// A frame is due every 11 ms; this long without one means it stopped.
const FRAME_TIMEOUT: Duration = Duration::from_secs(2);

/// A running camera with a laser.
pub(crate) trait Laser {
    fn model(&self) -> Model;
    fn switch(&mut self, is_on: bool) -> Result<(), ScanError>;
    fn next_frame(&mut self, timeout: Duration) -> Result<RawFrame, VideoError>;
}

/// Switches the laser off and tells what the pictures show after that.
pub(crate) fn switch_off(camera: &mut impl Laser) -> Result<Light, ScanError> {
    skip_waiting(camera);
    let mut was_seen = false;
    for _ in 0..FRAMES {
        was_seen |= shows_laser(camera)?;
    }
    camera.switch(false)?;
    skip_waiting(camera);
    let mut dark = 0;
    for _ in 0..PATIENCE {
        let is_lit = shows_laser(camera)?;
        was_seen |= is_lit;
        dark = if is_lit { 0 } else { dark + 1 };
        if dark == FRAMES {
            tracing::info!(was_seen, "no laser line in view, the camera stays open");
            // Without a line before, its absence now proves nothing.
            return Ok(if was_seen {
                Light::Off
            } else {
                Light::Unconfirmed
            });
        }
    }
    tracing::warn!("the pictures still show laser lines");
    Ok(Light::On)
}

/// Looks at the newest frame. The others must be taken too, or they would fill
/// the memory.
pub(crate) fn is_still_off(camera: &mut impl Laser) -> Result<bool, ScanError> {
    let mut newest = camera.next_frame(FRAME_TIMEOUT)?;
    while let Ok(frame) = camera.next_frame(Duration::ZERO) {
        newest = frame;
    }
    let is_lit = has_laser(camera.model(), &newest)?;
    if is_lit {
        tracing::warn!("a laser line appeared during the pause");
    }
    Ok(!is_lit)
}

pub(crate) fn skip_waiting(camera: &mut impl Laser) {
    while camera.next_frame(Duration::ZERO).is_ok() {}
}

fn shows_laser(camera: &mut impl Laser) -> Result<bool, ScanError> {
    let raw = camera.next_frame(FRAME_TIMEOUT)?;
    has_laser(camera.model(), &raw)
}

fn has_laser(model: Model, raw: &RawFrame) -> Result<bool, ScanError> {
    let found = Detections::new(&model.stereo_frame(raw)?, &LineSettings::default())?;
    Ok(found.has_line(LINE_ROWS))
}

#[cfg(test)]
mod tests {
    use device_api::other_scanner::{OtherScanner, SIZE};

    use super::*;

    /// A camera that sees upright laser lines while its laser is on.
    struct Fake {
        lines: usize,
        obeys: bool,
        is_on: bool,
        /// Frames taken earlier that have not been read yet.
        waiting: usize,
        /// Frames that still show the laser after it went off.
        late: usize,
        commands: Vec<bool>,
    }

    fn fake(lines: usize) -> Fake {
        Fake {
            lines,
            obeys: true,
            is_on: true,
            waiting: 3,
            late: 2,
            commands: Vec::new(),
        }
    }

    impl Laser for Fake {
        fn model(&self) -> Model {
            &OtherScanner
        }

        fn switch(&mut self, is_on: bool) -> Result<(), ScanError> {
            self.commands.push(is_on);
            self.is_on = is_on || !self.obeys;
            self.waiting = 3;
            Ok(())
        }

        fn next_frame(&mut self, timeout: Duration) -> Result<RawFrame, VideoError> {
            if timeout.is_zero() {
                self.waiting = self.waiting.checked_sub(1).ok_or(VideoError::Ended)?;
            } else if !self.is_on {
                self.late = self.late.saturating_sub(1);
            }
            let is_seen = self.is_on || self.late > 0;
            let mut data = vec![10; 2 * SIZE[0] * SIZE[1]];
            for line in (0..self.lines).filter(|_| is_seen) {
                for row in 100..300 {
                    let start = row * SIZE[0] + 300 + 60 * line;
                    data[start..start + 5].fill(200);
                }
            }
            Ok(RawFrame {
                number: 0,
                time: Duration::ZERO,
                data,
            })
        }
    }

    #[test]
    fn the_camera_may_stay_open_once_the_lines_are_gone() {
        let mut camera = fake(4);
        assert_eq!(switch_off(&mut camera).unwrap(), Light::Off);
        assert_eq!(camera.commands, [false]);
        assert!(is_still_off(&mut camera).unwrap());
        camera.is_on = true;
        assert!(!is_still_off(&mut camera).unwrap());
    }

    #[test]
    fn a_laser_that_stays_on_is_noticed() {
        let mut camera = Fake {
            obeys: false,
            ..fake(4)
        };
        assert_eq!(switch_off(&mut camera).unwrap(), Light::On);
    }

    #[test]
    fn without_lines_before_nothing_is_proven() {
        let mut camera = fake(0);
        assert_eq!(switch_off(&mut camera).unwrap(), Light::Unconfirmed);
        assert_eq!(camera.commands, [false], "it is switched off anyway");
        // It is on after all, and a line comes into view.
        camera.is_on = true;
        camera.lines = 1;
        assert!(!is_still_off(&mut camera).unwrap());
    }
}
