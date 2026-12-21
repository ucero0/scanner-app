use nalgebra::{Matrix3, Matrix3x4, Matrix4, Vector3};

use crate::CalibrationError;
use crate::opencv_yaml::{Document, parse};

/// Largest accepted mismatch between values that should agree.
const TOLERANCE: f64 = 1e-3;

#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub matrix: Matrix3<f64>,
    /// OpenCV order: k1, k2, p1, p2, k3.
    pub distortion: [f64; 5],
}

/// Geometry of the two infrared cameras. Lengths are in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct StereoCalibration {
    pub serial: String,
    /// When the calibration was made, as YYYYMMDDhhmmss.
    pub calibrated_at: String,
    pub width: u32,
    pub height: u32,
    pub left: Camera,
    pub right: Camera,
    /// Rotation from the left camera to the right camera.
    pub rotation: Matrix3<f64>,
    /// Translation from the left camera to the right camera.
    pub translation: Vector3<f64>,
    pub rectified_left: Matrix3x4<f64>,
    pub rectified_right: Matrix3x4<f64>,
    /// Converts a rectified pixel and its disparity to a 3D point.
    pub disparity_to_depth: Matrix4<f64>,
}

impl StereoCalibration {
    /// Parses `camparam.yaml` and checks that its values agree with each other.
    pub fn from_yaml(text: &str) -> Result<Self, CalibrationError> {
        let doc = parse(text)?;
        let calibration = Self {
            serial: string(&doc, "deviceID")?,
            calibrated_at: string(&doc, "lastTime")?,
            width: size(&doc, "width")?,
            height: size(&doc, "height")?,
            left: camera(&doc, "cameraMatrixL", "distCoeffL")?,
            right: camera(&doc, "cameraMatrixR", "distCoeffR")?,
            // "stero" is how the scanner's file spells it.
            rotation: Matrix3::from_row_slice(matrix(&doc, "steroRotation", 3, 3)?),
            translation: Vector3::from_row_slice(matrix(&doc, "steroTranslation", 3, 1)?),
            rectified_left: Matrix3x4::from_row_slice(matrix(&doc, "pL", 3, 4)?),
            rectified_right: Matrix3x4::from_row_slice(matrix(&doc, "pR", 3, 4)?),
            disparity_to_depth: Matrix4::from_row_slice(matrix(&doc, "Q", 4, 4)?),
        };
        calibration.validate()?;
        Ok(calibration)
    }

    /// Distance between the two cameras in millimetres.
    pub fn baseline(&self) -> f64 {
        self.translation.norm()
    }

    /// Fails unless this calibration was made for the given scanner.
    pub fn check_serial(&self, serial: &str) -> Result<(), CalibrationError> {
        if !serial.is_empty() && self.serial == serial {
            Ok(())
        } else {
            Err(CalibrationError::WrongScanner)
        }
    }

    fn validate(&self) -> Result<(), CalibrationError> {
        let r = &self.rotation;
        if (r * r.transpose() - Matrix3::identity()).amax() > TOLERANCE
            || (r.determinant() - 1.0).abs() > TOLERANCE
        {
            return Err(CalibrationError::Invalid("steroRotation"));
        }
        let focal = self.rectified_left[(0, 0)];
        if focal <= 0.0 {
            return Err(CalibrationError::Invalid("pL"));
        }
        // The same baseline is stored three ways; they must agree.
        let baseline = self.baseline();
        if baseline <= 0.0 {
            return Err(CalibrationError::Invalid("steroTranslation"));
        }
        let differs = |other: f64| (other.abs() / baseline - 1.0).abs() > TOLERANCE;
        if differs(self.rectified_right[(0, 3)] / focal) {
            return Err(CalibrationError::Invalid("pR"));
        }
        if differs(1.0 / self.disparity_to_depth[(3, 2)]) {
            return Err(CalibrationError::Invalid("Q"));
        }
        Ok(())
    }
}

fn string(doc: &Document, key: &'static str) -> Result<String, CalibrationError> {
    let value = doc.texts.get(key).cloned();
    value.ok_or(CalibrationError::Missing(key))
}

fn size(doc: &Document, key: &'static str) -> Result<u32, CalibrationError> {
    let value = string(doc, key)?.parse().ok().filter(|&v| v > 0);
    value.ok_or(CalibrationError::Invalid(key))
}

fn matrix<'a>(
    doc: &'a Document,
    key: &'static str,
    rows: usize,
    cols: usize,
) -> Result<&'a [f64], CalibrationError> {
    let m = doc
        .matrices
        .get(key)
        .ok_or(CalibrationError::Missing(key))?;
    if (m.rows, m.cols) != (rows, cols) {
        return Err(CalibrationError::Invalid(key));
    }
    Ok(&m.data)
}

fn camera(
    doc: &Document,
    matrix_key: &'static str,
    distortion_key: &'static str,
) -> Result<Camera, CalibrationError> {
    let m = Matrix3::from_row_slice(matrix(doc, matrix_key, 3, 3)?);
    if m[(0, 0)] <= 0.0 || m[(1, 1)] <= 0.0 {
        return Err(CalibrationError::Invalid(matrix_key));
    }
    let distortion = matrix(doc, distortion_key, 5, 1)?
        .try_into()
        .map_err(|_| CalibrationError::Invalid(distortion_key))?;
    Ok(Camera {
        matrix: m,
        distortion,
    })
}

#[cfg(test)]
mod tests {
    use approx::assert_relative_eq;

    use super::*;

    /// Invented numbers for an invented scanner, in the real file's format.
    const EXAMPLE: &str = include_str!("../testdata/example-camparam.yaml");

    #[test]
    fn loads_every_value() {
        let c = StereoCalibration::from_yaml(EXAMPLE).unwrap();
        assert_eq!((c.width, c.height), (1600, 1200));
        assert_eq!(c.left.matrix[(0, 2)], 790.0);
        assert_eq!(c.right.distortion, [-0.06, 0.09, 0.0002, -0.0003, 0.00001]);
        assert_eq!(c.rotation[(0, 2)], 0.28);
        assert_relative_eq!(c.baseline(), 125.0, epsilon = 1e-9);
    }

    #[test]
    fn rejects_another_scanners_calibration() {
        let c = StereoCalibration::from_yaml(EXAMPLE).unwrap();
        assert_eq!(c.check_serial("TEST0000000000L88"), Ok(()));
        for other in ["TEST0000000001L88", ""] {
            assert_eq!(c.check_serial(other), Err(CalibrationError::WrongScanner));
        }
    }

    #[test]
    fn rejects_missing_or_inconsistent_values() {
        let changed = |from: &str, to: &str| {
            assert!(EXAMPLE.contains(from), "{from}");
            StereoCalibration::from_yaml(&EXAMPLE.replace(from, to)).unwrap_err()
        };
        let invalid = CalibrationError::Invalid;
        assert_eq!(changed("pL:", "other:"), CalibrationError::Missing("pL"));
        assert_eq!(changed("[ 9.6e-01", "[ 8.6e-01"), invalid("steroRotation"));
        assert_eq!(changed("-2.25e+05", "-2.35e+05"), invalid("pR"));
        assert_eq!(changed("8.0e-03", "7.0e-03"), invalid("Q"));
    }
}
