//! Finds the place of a 3D point in a photo of the colour camera (story H-03).

use nalgebra::{Matrix3, Point2, Point3, Vector3};

use crate::rectify::distort;
use crate::{CalibrationError, Camera};

const TOLERANCE: f64 = 1e-3;
const CAMERA_FILE: &str = "Prgb.bin";
const DISTORTION_FILE: &str = "Distort.bin";
const POSITION_FILE: &str = "LC_RT.bin";

/// The colour camera and its position, seen from the rectified left infrared
/// camera, which is where Full-field HD depth is measured from.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorCalibration {
    pub width: usize,
    pub height: usize,
    camera: Camera,
    rotation: Matrix3<f64>,
    translation: Vector3<f64>,
}

impl ColorCalibration {
    /// Reads the scanner's three files. The layout is in the SDK reference,
    /// section 18; markers in a photo confirmed it on 2026-12-23.
    pub fn from_files(
        camera: &[u8],
        distortion: &[u8],
        position: &[u8],
    ) -> Result<Self, CalibrationError> {
        let invalid = CalibrationError::Invalid;
        let ([size, matrix @ ..], []) = camera.as_chunks::<4>() else {
            return Err(invalid(CAMERA_FILE));
        };
        let [w0, w1, h0, h1] = *size;
        let matrix = Matrix3::from_row_slice(&floats::<9>(matrix).ok_or(invalid(CAMERA_FILE))?);
        let distortion = floats(chunks(distortion)).ok_or(invalid(DISTORTION_FILE))?;
        let position = floats::<12>(chunks(position)).ok_or(invalid(POSITION_FILE))?;
        let calibration = Self {
            width: u16::from_le_bytes([w0, w1]).into(),
            height: u16::from_le_bytes([h0, h1]).into(),
            camera: Camera { matrix, distortion },
            rotation: Matrix3::from_row_slice(&position[..9]),
            translation: Vector3::from_column_slice(&position[9..]),
        };
        calibration.validate()?;
        Ok(calibration)
    }

    fn validate(&self) -> Result<(), CalibrationError> {
        let m = &self.camera.matrix;
        let has_size = self.width > 0 && self.height > 0;
        if !has_size || m[(0, 0)] <= 0.0 || m[(1, 1)] <= 0.0 {
            return Err(CalibrationError::Invalid(CAMERA_FILE));
        }
        let r = &self.rotation;
        // The SDK replaces a missing file by a position of zero.
        if (r * r.transpose() - Matrix3::identity()).amax() > TOLERANCE
            || (r.determinant() - 1.0).abs() > TOLERANCE
            || self.translation.norm() == 0.0
        {
            return Err(CalibrationError::Invalid(POSITION_FILE));
        }
        Ok(())
    }

    /// The pixel that shows this point, and the point's distance from the
    /// colour camera along its axis. `None` when it is outside the photo.
    pub fn project(&self, point: &Point3<f64>) -> Option<(Point2<f64>, f64)> {
        let p = self.rotation * point.coords + self.translation;
        if p.z <= 0.0 {
            return None;
        }
        let image = self.camera.matrix * distort(&self.camera, p.xy() / p.z).push(1.0);
        let is_inside = |value: f64, size: usize| value >= -0.5 && value < size as f64 - 0.5;
        (is_inside(image.x, self.width) && is_inside(image.y, self.height))
            .then(|| (Point2::new(image.x, image.y), p.z))
    }
}

/// Empty when the file does not hold whole numbers, so that [`floats`] fails.
fn chunks(file: &[u8]) -> &[[u8; 4]] {
    match file.as_chunks() {
        (chunks, []) => chunks,
        _ => &[],
    }
}

/// `None` unless there are exactly `N` finite numbers.
fn floats<const N: usize>(chunks: &[[u8; 4]]) -> Option<[f64; N]> {
    let values: Vec<_> = chunks
        .iter()
        .map(|&c| f64::from(f32::from_le_bytes(c)))
        .collect();
    let values: [f64; N] = values.try_into().ok()?;
    values.iter().all(|v| v.is_finite()).then_some(values)
}

#[cfg(test)]
mod tests {
    use approx::assert_relative_eq;

    use super::*;

    fn bytes(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// An invented camera, 30 mm beside the left one and turned by 90 degrees
    /// around the viewing direction.
    fn files() -> [Vec<u8>; 3] {
        let mut camera = [1600_u16, 1200].map(u16::to_le_bytes).concat();
        camera.extend(bytes(&[
            1500.0, 0.0, 800.0, 0.0, 1500.0, 600.0, 0.0, 0.0, 1.0,
        ]));
        let position = [
            0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, -30.0, 0.0, 0.0,
        ];
        [camera, bytes(&[0.0; 5]), bytes(&position)]
    }

    fn load(
        [camera, distortion, position]: &[Vec<u8>; 3],
    ) -> Result<ColorCalibration, CalibrationError> {
        ColorCalibration::from_files(camera, distortion, position)
    }

    #[test]
    fn projects_points_with_position_and_distortion() {
        let calibration = load(&files()).unwrap();
        let (pixel, depth) = calibration
            .project(&Point3::new(10.0, -30.0, 300.0))
            .unwrap();
        assert!((pixel - Point2::new(800.0, 650.0)).norm() < 1e-9, "{pixel}");
        assert_relative_eq!(depth, 300.0);

        let mut distorted = files();
        distorted[1] = bytes(&[0.5, 0.0, 0.0, 0.0, 0.0]);
        let calibration = load(&distorted).unwrap();
        // 60 mm to the right at 300 mm is 0.2, stretched by 1 + 0.5 * 0.04.
        let (pixel, _) = calibration
            .project(&Point3::new(0.0, -90.0, 300.0))
            .unwrap();
        assert!(
            (pixel - Point2::new(1106.0, 600.0)).norm() < 1e-4,
            "{pixel}"
        );
    }

    #[test]
    fn points_outside_the_photo_have_no_pixel() {
        let calibration = load(&files()).unwrap();
        for point in [[0.0, 0.0, -300.0], [0.0, 0.0, 0.0], [500.0, 0.0, 300.0]] {
            assert_eq!(calibration.project(&Point3::from(point)), None);
        }
    }

    #[test]
    fn rejects_damaged_files() {
        let names = [CAMERA_FILE, DISTORTION_FILE, POSITION_FILE];
        for (i, name) in names.into_iter().enumerate() {
            for change in [
                |file: &mut Vec<u8>| file.clear(),
                |file: &mut Vec<u8>| file.truncate(file.len() - 1),
                |file: &mut Vec<u8>| file.extend([0; 4]),
                |file: &mut Vec<u8>| {
                    let at = file.len() - 4;
                    file[at..].copy_from_slice(&f32::NAN.to_le_bytes());
                },
            ] {
                let mut files = files();
                change(&mut files[i]);
                assert_eq!(load(&files), Err(CalibrationError::Invalid(name)));
            }
        }
        let mut no_position = files();
        no_position[2] = bytes(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
        assert!(load(&no_position).is_err());
    }
}
