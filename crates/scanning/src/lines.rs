//! Which laser lines a frame can show (stories X-02 to X-04).

use std::sync::Arc;

use calibration::{LaserLine, LaserLines};
use device_api::{CalibrationFiles, CalibrationPart, LaserPattern, Model};
use recon::LineSettings;
use recording::SessionReader;

use crate::ScanError;

/// Contrast that is enough when the calibration confirms every line. Image noise
/// is about 0.4 grey levels. On a black profile, 6 gave 1,500 times more points
/// on its sides than 40, and about 3 of a million were wrong on flat boards.
const FAINT: u8 = 6;

/// How to find lines in an image. A single line has nothing to confirm it, so
/// it must be brighter.
pub(crate) fn line_settings(is_confirmed: bool) -> LineSettings {
    let mut settings = LineSettings::default();
    if is_confirmed {
        settings.min_contrast = FAINT;
    }
    settings
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Lines {
    #[default]
    Single,
    /// The scanner shows the two directions in turn.
    Cross(Arc<LaserLines>),
    Parallel(Arc<LaserLines>),
}

impl Lines {
    /// `files` is only called for patterns with many lines. They must have
    /// [`CalibrationPart::LaserLines`].
    pub fn new(
        model: Model,
        pattern: LaserPattern,
        files: impl FnOnce() -> Result<CalibrationFiles, ScanError>,
    ) -> Result<Self, ScanError> {
        let many = match pattern {
            LaserPattern::Single => return Ok(Self::Single),
            LaserPattern::Cross => Self::Cross,
            LaserPattern::Parallel => Self::Parallel,
        };
        Ok(many(Arc::new(model.laser_lines(&files()?)?)))
    }

    /// The pattern that was on during a recording.
    pub fn of_recording(reader: &SessionReader) -> Result<Self, ScanError> {
        let model = reader.model();
        let pattern = model.sent_pattern(&reader.info().settings);
        Self::new(model, pattern.unwrap_or(LaserPattern::Single), || {
            Ok(reader.calibration(&[CalibrationPart::LaserLines])?)
        })
    }

    /// The lines in a frame with this direction value. `None` for a single line.
    pub fn in_frame(&self, direction: u8) -> Option<&[LaserLine]> {
        match self {
            Self::Single => None,
            // Confirmed with a recording: the other direction matches nothing.
            Self::Cross(lines) => {
                let lines = lines.cross.get(usize::from(direction));
                Some(lines.map_or(&[], Vec::as_slice))
            }
            Self::Parallel(lines) => Some(&lines.parallel),
        }
    }

    pub(crate) fn line_settings(&self) -> LineSettings {
        line_settings(!matches!(self, Self::Single))
    }
}

#[cfg(test)]
mod tests {
    use device_api::other_scanner::OtherScanner;

    use super::*;

    fn lines(count: usize) -> Vec<LaserLine> {
        vec![LaserLine::straight(-1.0, 0.0); count]
    }

    #[test]
    fn each_pattern_shows_its_own_lines() {
        let all = Arc::new(LaserLines {
            cross: [lines(3), lines(4)],
            parallel: lines(5),
        });
        let count = |pattern: &Lines, direction| pattern.in_frame(direction).map(<[_]>::len);
        assert_eq!(count(&Lines::Single, 2), None);
        let cross = Lines::Cross(all.clone());
        assert_eq!(
            [0, 1, 2, 15].map(|d| count(&cross, d)),
            [3, 4, 0, 0].map(Some)
        );
        assert_eq!(count(&Lines::Parallel(all), 2), Some(5));
    }

    #[test]
    fn faint_lines_are_found_only_when_the_calibration_confirms_them() {
        let width = 200;
        let mut pixels = vec![16; width * 50];
        for row in pixels.chunks_exact_mut(width) {
            row[99..102].copy_from_slice(&[22, 28, 22]);
        }
        let image = recon::GrayImage::new(&pixels, width).unwrap();
        let count = |pattern: Lines| recon::find_strokes(image, &pattern.line_settings()).len();
        let all = Arc::new(LaserLines {
            cross: [lines(1), lines(1)],
            parallel: lines(1),
        });
        assert_eq!(count(Lines::Single), 0);
        assert_eq!(count(Lines::Cross(all.clone())), 1);
        assert_eq!(count(Lines::Parallel(all)), 1);
    }

    #[test]
    fn a_single_line_needs_no_laser_calibration() {
        let missing = || Err(ScanError::NoLaserSheet);
        let model: Model = &OtherScanner;
        assert_eq!(
            Lines::new(model, LaserPattern::Single, missing).unwrap(),
            Lines::Single
        );
        assert!(Lines::new(model, LaserPattern::Cross, missing).is_err());
        let damaged = Lines::new(model, LaserPattern::Parallel, || {
            let names = model.file_names(CalibrationPart::LaserLines).into_iter();
            Ok(names.map(|name| (name, vec![0; 100])).collect())
        });
        assert!(matches!(damaged, Err(ScanError::Calibration(_))));
    }
}
