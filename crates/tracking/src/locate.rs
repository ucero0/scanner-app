//! Turns markers seen by both cameras into 3D points (story T-02).

use calibration::Rectifier;
use nalgebra::{Matrix3x2, Point3};
use recon::Dot;

/// Matching markers may be this many rows apart after rectification.
const ROW_TOLERANCE: f64 = 1.0;
/// Accepted difference from the expected size. Matching a marker with its
/// neighbour changes the size by their spacing divided by the distance between
/// the cameras, whatever the depth. This is half of that for 10 mm spacing.
const SIZE_TOLERANCE: f64 = 0.04;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkerSettings {
    /// Real diameter of the bright part in millimetres.
    pub diameter: f64,
    /// Accepted distance in millimetres.
    pub near: f64,
    pub far: f64,
}

impl Default for MarkerSettings {
    fn default() -> Self {
        Self {
            diameter: 6.0,
            near: 150.0,
            far: 600.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    /// Millimetres, seen from the left camera.
    pub position: Point3<f64>,
    /// Measured diameter in millimetres.
    pub diameter: f64,
    /// Rows between the two images after rectification; ideally zero.
    pub row_error: f64,
}

/// Matches markers between the two images. Markers with more than one possible
/// partner are left out rather than guessed.
pub fn locate_markers(
    left: &[Dot],
    right: &[Dot],
    rectifier: &Rectifier,
    settings: &MarkerSettings,
) -> Vec<Marker> {
    let mut matches = Vec::new();
    for (l, left) in left.iter().enumerate() {
        for (r, right) in right.iter().enumerate() {
            if let Some(marker) = match_pair(left, right, rectifier, settings) {
                matches.push((l, r, marker));
            }
        }
    }
    let is_unique = |&&(l, r, _): &&(usize, usize, Marker)| {
        matches.iter().filter(|m| m.0 == l || m.1 == r).count() == 1
    };
    matches.iter().filter(is_unique).map(|m| m.2).collect()
}

fn match_pair(
    left: &Dot,
    right: &Dot,
    rectifier: &Rectifier,
    settings: &MarkerSettings,
) -> Option<Marker> {
    let on_left = rectifier.left(left.center);
    let on_right = rectifier.right(right.center);
    let row_error = on_right.y - on_left.y;
    if row_error.abs() > ROW_TOLERANCE {
        return None;
    }
    let position = rectifier.triangulate(on_left, on_right.x)?;
    if !(settings.near..=settings.far).contains(&position.z) {
        return None;
    }
    let diameter = widest_angle(left, rectifier) * position.coords.norm();
    let is_right_size = (diameter / settings.diameter - 1.0).abs() <= SIZE_TOLERANCE;
    is_right_size.then_some(Marker {
        position,
        diameter,
        row_error,
    })
}

/// Largest width of a dot in radians. However a round marker is tilted, one
/// direction across it always keeps its full width. In pixels that direction
/// can't be told near the image edges, where flat images stretch things.
fn widest_angle(dot: &Dot, rectifier: &Rectifier) -> f64 {
    let across = dot.radii.map(|radius| {
        rectifier.left_direction(dot.center + radius)
            - rectifier.left_direction(dot.center - radius)
    });
    Matrix3x2::from_columns(&across).singular_values().max()
}

#[cfg(test)]
mod tests {
    use calibration::{Camera, StereoCalibration};
    use nalgebra::{Matrix3, Matrix3x4, Matrix4, Point2, Vector2, Vector3};

    use super::*;

    const FOCAL: f64 = 1800.0;
    const BASELINE: f64 = 128.0;
    const CENTER: Point2<f64> = Point2::new(800.0, 600.0);
    const SETTINGS: MarkerSettings = MarkerSettings {
        diameter: 6.0,
        near: 150.0,
        far: 600.0,
    };

    /// Two perfect cameras side by side.
    fn rectifier() -> Rectifier {
        let matrix = Matrix3::new(FOCAL, 0.0, CENTER.x, 0.0, FOCAL, CENTER.y, 0.0, 0.0, 1.0);
        let camera = Camera {
            matrix,
            distortion: [0.0; 5],
        };
        let rectified = Matrix3x4::from_fn(|r, c| if c < 3 { matrix[(r, c)] } else { 0.0 });
        Rectifier::new(&StereoCalibration {
            serial: String::new(),
            calibrated_at: String::new(),
            width: 1600,
            height: 1200,
            left: camera.clone(),
            right: camera,
            rotation: Matrix3::identity(),
            translation: Vector3::new(-BASELINE, 0.0, 0.0),
            rectified_left: rectified,
            rectified_right: rectified,
            disparity_to_depth: Matrix4::identity(),
        })
        .unwrap()
    }

    /// The markers as both cameras see them.
    fn photograph(markers: &[Point3<f64>]) -> [Vec<Dot>; 2] {
        [0.0, BASELINE].map(|camera_x| {
            let dot = |p: &Point3<f64>| Dot {
                center: CENTER + Vector2::new(p.x - camera_x, p.y) * (FOCAL / p.z),
                radii: [Vector2::x(), Vector2::y()].map(|axis| axis * (3.0 * FOCAL / p.z)),
            };
            markers.iter().map(dot).collect()
        })
    }

    /// Even rows, 11 mm apart, at any distance.
    fn rows(distance: f64) -> Vec<Point3<f64>> {
        (0..50)
            .map(|i| {
                let (column, row) = (f64::from(i % 10), f64::from(i / 10));
                Point3::new(11.0 * column + 10.0, 11.0 * row - 20.0, distance)
            })
            .collect()
    }

    #[test]
    fn matches_even_rows_correctly_at_any_distance() {
        for distance in [200.0, 330.0, 450.0, 580.0] {
            let truth = rows(distance);
            let [left, right] = photograph(&truth);
            let found = locate_markers(&left, &right, &rectifier(), &SETTINGS);
            assert_eq!(found.len(), truth.len(), "at {distance} mm");
            for (marker, truth) in found.iter().zip(&truth) {
                assert!((marker.position - truth).norm() < 1e-6);
                assert!((marker.diameter - 6.0).abs() < 0.01, "{marker:?}");
            }
        }
    }

    #[test]
    fn drops_hidden_and_doubtful_markers() {
        let [left, mut right] = photograph(&rows(330.0));
        right.remove(4);
        // Two candidates 2 pixels apart: neither can be trusted.
        let mut copy = right[20];
        copy.center.x += 2.0;
        right.push(copy);
        let found = locate_markers(&left, &right, &rectifier(), &SETTINGS);
        assert_eq!(found.len(), 48);
    }

    #[test]
    fn ignores_dots_of_another_size() {
        let [left, right] = photograph(&rows(330.0));
        let settings = MarkerSettings {
            diameter: 3.0,
            ..SETTINGS
        };
        assert!(locate_markers(&left, &right, &rectifier(), &settings).is_empty());
    }
}
