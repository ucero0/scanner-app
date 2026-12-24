//! Matches laser lines between the two images (stories L-03 and L-04).

use calibration::Rectifier;
use nalgebra::{Point2, Point3};

use crate::{PlaneFit, Stroke};

/// A real point may be this far from the laser sheet, in millimetres.
const SHEET_TOLERANCE: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileSettings {
    /// Accepted distance from the scanner, in millimetres.
    pub near: f64,
    pub far: f64,
    /// Where a single laser line shines, measured on a calibration board.
    /// Points away from it are reflections or wrong matches.
    pub sheet: Option<PlaneFit>,
}

impl Default for ProfileSettings {
    fn default() -> Self {
        // Wider than the working distance of any supported scanner.
        Self {
            near: 200.0,
            far: 600.0,
            sheet: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    /// In millimetres, seen from the left camera.
    pub points: Vec<Point3<f64>>,
    /// Left points dropped because they or their partner fitted several lines.
    pub ambiguous: usize,
    /// Left points without a partner in range.
    pub unmatched: usize,
}

/// Matches points on the same row. A match counts only when neither point has
/// another possible partner, because a reflection may show in just one image.
pub fn build_profile(
    left: &[Stroke],
    right: &[Stroke],
    rectifier: &Rectifier,
    settings: &ProfileSettings,
) -> Profile {
    let rectify_all = |strokes: &[Stroke], map: &dyn Fn(Point2<f64>) -> Point2<f64>| {
        strokes.iter().map(|s| rectify(s, map)).collect::<Vec<_>>()
    };
    let left = rectify_all(left, &|p| rectifier.left(p));
    let right = rectify_all(right, &|p| rectifier.right(p));

    let mut profile = Profile::default();
    for (index, stroke) in left.iter().enumerate() {
        for &point in stroke {
            let mut matches = right.iter().filter_map(|other| {
                let right_x = x_at_row(other, point.y)?;
                let found = locate(point, right_x, rectifier, settings)?;
                Some((right_x, found))
            });
            let (right_x, found) = match (matches.next(), matches.next()) {
                (Some(only), None) => only,
                (Some(_), Some(_)) => {
                    profile.ambiguous += 1;
                    continue;
                }
                (None, _) => {
                    profile.unmatched += 1;
                    continue;
                }
            };
            let has_rival = left.iter().enumerate().any(|(other, stroke)| {
                other != index
                    && x_at_row(stroke, point.y).is_some_and(|x| {
                        locate(Point2::new(x, point.y), right_x, rectifier, settings).is_some()
                    })
            });
            if has_rival {
                profile.ambiguous += 1;
            } else {
                profile.points.push(found);
            }
        }
    }
    profile
}

/// The 3D point of a possible match. `None` when it is out of range or away
/// from the laser sheet.
fn locate(
    left: Point2<f64>,
    right_x: f64,
    rectifier: &Rectifier,
    settings: &ProfileSettings,
) -> Option<Point3<f64>> {
    let depth = rectifier.depth(left.x, right_x)?;
    if !(settings.near..=settings.far).contains(&depth) {
        return None;
    }
    let found = rectifier.triangulate(left, right_x)?;
    let on_sheet = |s: &PlaneFit| s.distance(&found) <= SHEET_TOLERANCE;
    settings
        .sheet
        .as_ref()
        .is_none_or(on_sheet)
        .then_some(found)
}

pub(crate) fn rectify(
    stroke: &Stroke,
    map: impl Fn(Point2<f64>) -> Point2<f64>,
) -> Vec<Point2<f64>> {
    let pixel = |p: &crate::StrokePoint| Point2::new(p.x, p.row as f64);
    stroke.iter().map(|p| map(pixel(p))).collect()
}

/// Where a line crosses a rectified row, between its two nearest points.
fn x_at_row(stroke: &[Point2<f64>], y: f64) -> Option<f64> {
    let after = stroke.partition_point(|p| p.y < y);
    let next = stroke.get(after)?;
    if next.y == y {
        return Some(next.x);
    }
    let previous = stroke.get(after.checked_sub(1)?)?;
    let share = (y - previous.y) / (next.y - previous.y);
    Some(previous.x + share * (next.x - previous.x))
}

#[cfg(test)]
mod tests {
    use calibration::StereoCalibration;

    use super::*;
    use crate::StrokePoint;

    fn vertical(x: f64) -> Stroke {
        let point = |row| StrokePoint {
            x,
            row,
            saturated: false,
        };
        (500..600).map(point).collect()
    }

    #[test]
    fn drops_ambiguous_points_unless_the_laser_sheet_decides() {
        let text = include_str!("../../calibration/testdata/example-camparam.yaml");
        let calibration = StereoCalibration::from_yaml(text).unwrap();
        let rectifier = Rectifier::new(&calibration).unwrap();
        let mut settings = ProfileSettings {
            near: 1.0,
            far: 1e6,
            sheet: None,
        };
        let left = [vertical(800.0)];
        let (real, reflection) = (vertical(700.0), vertical(730.0));

        let clear = build_profile(&left, std::slice::from_ref(&real), &rectifier, &settings);
        assert!(clear.points.len() > 80, "{clear:?}");
        assert_eq!(clear.ambiguous, 0);

        let right = [real, reflection.clone()];
        let unclear = build_profile(&left, &right, &rectifier, &settings);
        assert!(unclear.ambiguous > 80);
        assert!(unclear.points.len() < 20);

        // A sheet through the real points, standing upright and facing sideways.
        settings.sheet = PlaneFit::new(&clear.points);
        let decided = build_profile(&left, &right, &rectifier, &settings);
        assert_eq!(decided.points, clear.points);
        let wrong = build_profile(&left, &[reflection], &rectifier, &settings);
        assert!(wrong.points.is_empty());
    }

    #[test]
    fn drops_left_lines_that_share_a_right_line() {
        let text = include_str!("../../calibration/testdata/example-camparam.yaml");
        let calibration = StereoCalibration::from_yaml(text).unwrap();
        let rectifier = Rectifier::new(&calibration).unwrap();
        let mut settings = ProfileSettings {
            near: 1.0,
            far: 1e6,
            sheet: None,
        };
        let (real, reflection) = (vertical(800.0), vertical(830.0));
        let right = [vertical(700.0)];
        let clear = build_profile(std::slice::from_ref(&real), &right, &rectifier, &settings);

        let left = [real, reflection];
        let unclear = build_profile(&left, &right, &rectifier, &settings);
        assert!(unclear.ambiguous > 160, "{}", unclear.ambiguous);
        assert!(unclear.points.len() < 20, "{}", unclear.points.len());

        settings.sheet = PlaneFit::new(&clear.points);
        let decided = build_profile(&left, &right, &rectifier, &settings);
        assert_eq!(decided.points, clear.points);
    }

    #[test]
    fn interpolates_between_rows_but_never_beyond_the_ends() {
        let stroke = [
            Point2::new(10.0, 1.0),
            Point2::new(12.0, 2.0),
            Point2::new(11.0, 3.0),
        ];
        assert_eq!(x_at_row(&stroke, 1.0), Some(10.0));
        assert_eq!(x_at_row(&stroke, 1.5), Some(11.0));
        assert_eq!(x_at_row(&stroke, 3.0), Some(11.0));
        assert_eq!(x_at_row(&stroke, 0.9), None);
        assert_eq!(x_at_row(&stroke, 3.1), None);
        assert_eq!(x_at_row(&[], 1.0), None);
    }
}
