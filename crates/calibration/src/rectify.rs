//! Rectification and triangulation of single points (stories C-02 and C-03).
//!
//! Only the points we need are rectified, not whole images. That avoids
//! resampling, which would blur the laser line.

use nalgebra::{Isometry3, Matrix3, Point2, Point3, Rotation3, Vector2, Vector3};

use crate::{CalibrationError, Camera, StereoCalibration};

const UNDISTORT_STEPS: usize = 50;
const UNDISTORT_PRECISION: f64 = 1e-12;

/// Moves pixels of both cameras to a common image plane, where matching
/// points have the same y, and turns matches into 3D points.
#[derive(Debug, Clone)]
pub struct Rectifier {
    left: View,
    right: View,
    focal: f64,
    baseline: f64,
}

#[derive(Debug, Clone)]
struct View {
    camera: Camera,
    rotation: Matrix3<f64>,
    /// Focal length and centre shared by every rectified image row.
    focal: f64,
    center: Vector2<f64>,
}

impl Rectifier {
    pub fn new(calibration: &StereoCalibration) -> Result<Self, CalibrationError> {
        let (left_rotation, right_rotation) =
            rectifying_rotations(&calibration.rotation, &calibration.translation);
        // Our matching assumes cameras side by side, the right one at +x.
        let shift = right_rotation * calibration.translation;
        if shift.x >= 0.0 || shift.yz().norm() > 1e-6 * shift.norm() {
            return Err(CalibrationError::Invalid("steroTranslation"));
        }
        let view = |camera: &Camera, rotation, p: &nalgebra::Matrix3x4<f64>| View {
            camera: camera.clone(),
            rotation,
            focal: p[(0, 0)],
            center: Vector2::new(p[(0, 2)], p[(1, 2)]),
        };
        let left = view(
            &calibration.left,
            left_rotation,
            &calibration.rectified_left,
        );
        let right = view(
            &calibration.right,
            right_rotation,
            &calibration.rectified_right,
        );
        if left.focal != right.focal || left.center.y != right.center.y {
            return Err(CalibrationError::Invalid("pR"));
        }
        Ok(Self {
            focal: left.focal,
            baseline: calibration.baseline(),
            left,
            right,
        })
    }

    /// For images that the scanner has already rectified, as in Full-field HD.
    /// Points are then seen from the rectified left camera, like its depth.
    pub fn for_rectified_images(calibration: &StereoCalibration) -> Result<Self, CalibrationError> {
        let mut rectifier = Self::new(calibration)?;
        for view in [&mut rectifier.left, &mut rectifier.right] {
            let (f, c) = (view.focal, view.center);
            view.camera = Camera {
                matrix: Matrix3::new(f, 0.0, c.x, 0.0, f, c.y, 0.0, 0.0, 1.0),
                distortion: [0.0; 5],
            };
            view.rotation = Matrix3::identity();
        }
        Ok(rectifier)
    }

    pub fn left(&self, pixel: Point2<f64>) -> Point2<f64> {
        self.left.rectify(pixel)
    }

    pub fn right(&self, pixel: Point2<f64>) -> Point2<f64> {
        self.right.rectify(pixel)
    }

    /// Direction of a pixel, seen from the left camera. Its length is 1.
    pub fn left_direction(&self, pixel: Point2<f64>) -> Vector3<f64> {
        undistort(&self.left.camera, pixel).push(1.0).normalize()
    }

    /// Depth in millimetres of two rectified x values on the same row.
    /// `None` when the rays do not meet in front of the scanner.
    pub fn depth(&self, left_x: f64, right_x: f64) -> Option<f64> {
        let disparity = (left_x - self.left.center.x) - (right_x - self.right.center.x);
        (disparity > 0.0).then(|| self.focal * self.baseline / disparity)
    }

    /// The depth of a point that `triangulate` found.
    pub fn distance(&self, point: &Point3<f64>) -> f64 {
        (self.left.rotation * point.coords).z
    }

    /// 3D point in millimetres, seen from the left camera: x right, y down,
    /// z away from the scanner.
    pub fn triangulate(&self, left: Point2<f64>, right_x: f64) -> Option<Point3<f64>> {
        let depth = self.depth(left.x, right_x)?;
        let ray = self.left.ray(left);
        Some(Point3::from(self.left.rotation.transpose() * ray * depth))
    }
}

impl Rectifier {
    /// Where the scanner is among the points that `triangulate` finds: halfway
    /// between its cameras, looking straight ahead along z, with y down.
    pub fn scanner(&self) -> Isometry3<f64> {
        let turn = Rotation3::from_matrix_unchecked(self.left.rotation.transpose());
        let place = turn * Vector3::x() * (self.baseline / 2.0);
        Isometry3::from_parts(place.into(), turn.into())
    }
}

impl View {
    fn rectify(&self, pixel: Point2<f64>) -> Point2<f64> {
        let ray = self.rotation * undistort(&self.camera, pixel).push(1.0);
        Point2::from(ray.xy() / ray.z * self.focal + self.center)
    }

    fn ray(&self, rectified: Point2<f64>) -> Vector3<f64> {
        ((rectified.coords - self.center) / self.focal).push(1.0)
    }
}

/// Turns each camera by half of the angle between them, then both together so
/// that rows run along the baseline. This is OpenCV's `stereoRectify` method.
fn rectifying_rotations(
    rotation: &Matrix3<f64>,
    translation: &Vector3<f64>,
) -> (Matrix3<f64>, Matrix3<f64>) {
    let between = Rotation3::from_matrix(rotation).scaled_axis();
    let half = Rotation3::new(between * -0.5);
    let baseline = half * translation;
    let row = Vector3::x() * baseline.x.signum();
    let align = Rotation3::rotation_between(&baseline, &row).unwrap_or_else(Rotation3::identity);
    (
        (align * half.inverse()).into_inner(),
        (align * half).into_inner(),
    )
}

/// Applies lens distortion to a point on the plane one unit from the camera.
pub(crate) fn distort(camera: &Camera, p: Vector2<f64>) -> Vector2<f64> {
    let [k1, k2, p1, p2, k3] = camera.distortion;
    let r2 = p.norm_squared();
    let radial = 1.0 + r2 * (k1 + r2 * (k2 + r2 * k3));
    let xy = p.x * p.y;
    let tangential = Vector2::new(
        2.0 * p1 * xy + p2 * (r2 + 2.0 * p.x * p.x),
        p1 * (r2 + 2.0 * p.y * p.y) + 2.0 * p2 * xy,
    );
    p * radial + tangential
}

/// Undoes lens distortion by repeated correction.
fn undistort(camera: &Camera, pixel: Point2<f64>) -> Vector2<f64> {
    let m = &camera.matrix;
    let y = (pixel.y - m[(1, 2)]) / m[(1, 1)];
    let x = (pixel.x - m[(0, 2)] - m[(0, 1)] * y) / m[(0, 0)];
    let target = Vector2::new(x, y);
    let mut guess = target;
    for _ in 0..UNDISTORT_STEPS {
        let correction = target - distort(camera, guess);
        guess += correction;
        if correction.amax() < UNDISTORT_PRECISION {
            break;
        }
    }
    guess
}

#[cfg(test)]
mod tests {
    use approx::assert_relative_eq;

    use super::*;

    fn example() -> (StereoCalibration, Rectifier) {
        let text = include_str!("../testdata/example-camparam.yaml");
        let calibration = StereoCalibration::from_yaml(text).unwrap();
        let rectifier = Rectifier::new(&calibration).unwrap();
        (calibration, rectifier)
    }

    fn project(camera: &Camera, p: Vector3<f64>) -> Point2<f64> {
        let image = camera.matrix * distort(camera, p.xy() / p.z).push(1.0);
        Point2::from(image.xy())
    }

    fn points() -> impl Iterator<Item = Vector3<f64>> {
        let grid = |low: i32, high: i32, step: usize| (low..=high).step_by(step).map(f64::from);
        grid(200, 600, 50).flat_map(move |z| {
            grid(-60, 60, 20)
                .flat_map(move |x| grid(-60, 60, 20).map(move |y| Vector3::new(x, y, z)))
        })
    }

    #[test]
    fn matching_points_share_a_row_and_give_the_original_position() {
        let (c, rectifier) = example();
        for point in points() {
            let left = rectifier.left(project(&c.left, point));
            let in_right = c.rotation * point + c.translation;
            let right = rectifier.right(project(&c.right, in_right));
            assert_relative_eq!(left.y, right.y, epsilon = 1e-6);
            let found = rectifier.triangulate(left, right.x).unwrap();
            assert!((found.coords - point).norm() < 1e-6, "{found} {point}");
            let depth = rectifier.depth(left.x, right.x).unwrap();
            assert_relative_eq!(rectifier.distance(&found), depth, epsilon = 1e-6);
        }
    }

    #[test]
    fn rectified_images_give_the_same_points_from_the_rectified_camera() {
        let (c, original) = example();
        let rectified = Rectifier::for_rectified_images(&c).unwrap();
        for point in points() {
            let left = original.left(project(&c.left, point));
            let in_right = c.rotation * point + c.translation;
            let right = original.right(project(&c.right, in_right));
            assert!((rectified.left(left) - left).norm() < 1e-9);
            assert!((rectified.right(right) - right).norm() < 1e-9);
            let found = rectified.triangulate(left, right.x).unwrap();
            let expected = original.left.rotation * point;
            assert!((found.coords - expected).norm() < 1e-6, "{found}");
        }
    }

    #[test]
    fn the_scanner_looks_ahead_from_between_its_cameras() {
        let (c, original) = example();
        let rectified = Rectifier::for_rectified_images(&c).unwrap();
        // What is straight ahead is as far left in one camera as right in the other.
        let ahead = original.scanner() * Point3::new(0.0, 0.0, 300.0);
        let left = original.left(project(&c.left, ahead.coords));
        let in_right = c.rotation * ahead.coords + c.translation;
        let right = original.right(project(&c.right, in_right));
        let from_left = left - original.left.center;
        let from_right = right - original.right.center;
        assert_relative_eq!(from_left.x, -from_right.x, epsilon = 1e-6);
        assert_relative_eq!(from_left.y, 0.0, epsilon = 1e-6);
        // Both kinds of images agree on it.
        let turn = original.left.rotation;
        let place = rectified.scanner() * Point3::new(0.0, 0.0, 300.0);
        assert!((turn * ahead.coords - place.coords).norm() < 1e-6);
        let up = original.scanner() * -Vector3::y();
        assert!(up.y < -0.9, "y stays down: {up}");
    }

    #[test]
    fn rays_that_do_not_meet_have_no_depth() {
        let (_, rectifier) = example();
        let center = rectifier.left.center.x;
        let right_center = rectifier.right.center.x;
        assert_eq!(rectifier.depth(center, right_center), None);
        assert_eq!(rectifier.depth(center, right_center + 1.0), None);
    }
}
