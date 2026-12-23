//! Which laser lines a frame can show (stories X-02 to X-04).

use std::sync::Arc;

use calibration::{LaserLine, LaserLines};
use device::{LaserPattern, ReadableFile};
use recording::SessionReader;

use crate::ScanError;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Lines {
    #[default]
    Single,
    /// The scanner shows the two directions in turn.
    Cross(Arc<LaserLines>),
    Parallel(Arc<LaserLines>),
}

impl Lines {
    /// `file` is only needed for patterns with many lines.
    pub fn new(
        pattern: LaserPattern,
        file: impl FnOnce() -> Result<Vec<u8>, ScanError>,
    ) -> Result<Self, ScanError> {
        let many = match pattern {
            LaserPattern::Single => return Ok(Self::Single),
            LaserPattern::Cross => Self::Cross,
            LaserPattern::Parallel => Self::Parallel,
        };
        Ok(many(Arc::new(LaserLines::from_bytes(&file()?)?)))
    }

    /// The pattern that was on during a recording.
    pub fn of_recording(reader: &SessionReader) -> Result<Self, ScanError> {
        let pattern = LaserPattern::from_sent(&reader.info().settings);
        Self::new(pattern.unwrap_or(LaserPattern::Single), || {
            let name = ReadableFile::LaserCalibration.file_name();
            Ok(reader.calibration_file(name)?)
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
}

#[cfg(test)]
mod tests {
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
    fn a_single_line_needs_no_laser_calibration() {
        let missing = || Err(ScanError::NoLaserSheet);
        assert_eq!(
            Lines::new(LaserPattern::Single, missing).unwrap(),
            Lines::Single
        );
        assert!(Lines::new(LaserPattern::Cross, missing).is_err());
        let damaged = Lines::new(LaserPattern::Parallel, || Ok(vec![0; 100]));
        assert!(matches!(damaged, Err(ScanError::Calibration(_))));
    }
}
