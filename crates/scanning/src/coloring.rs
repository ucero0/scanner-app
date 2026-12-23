//! Gives every point of a Full-field HD shot its colour from a photo (story
//! H-03).

use calibration::ColorCalibration;
use fusion::ColoredPoint;
use nalgebra::{Matrix3x4, Point2, Point3};

/// Points this far behind another one at the same place in the photo are
/// hidden from the colour camera, in millimetres. Smaller steps are normal
/// slopes and noise.
const HIDDEN_BEHIND: f64 = 3.0;
/// The nearest point is searched up to this many pixels away, because the depth
/// points are not as dense in the photo everywhere.
const REACH: usize = 2;

/// The coloured points of one shot.
pub struct Colored {
    pub points: Vec<ColoredPoint>,
    /// Points left out because the photo does not show them: the colour camera
    /// looks from a slightly different place.
    pub hidden: usize,
}

/// `depth` is in millimetres, row by row, and `None` where it is unknown.
/// `projection` is the rectified left camera, and `photo` has the size given in
/// the colour calibration.
pub(crate) fn color_points(
    depth: impl IntoIterator<Item = Option<f64>>,
    width: usize,
    projection: &Matrix3x4<f64>,
    calibration: &ColorCalibration,
    photo: &[[u8; 3]],
) -> Colored {
    let (focal_x, focal_y) = (projection[(0, 0)], projection[(1, 1)]);
    let center = Point2::new(projection[(0, 2)], projection[(1, 2)]);
    let known = depth.into_iter().enumerate();
    let points: Vec<_> = known
        .filter_map(|(i, depth)| {
            let depth = depth?;
            let x = ((i % width) as f64 - center.x) / focal_x;
            let y = ((i / width) as f64 - center.y) / focal_y;
            Some(Point3::new(x * depth, y * depth, depth))
        })
        .collect();
    let seen: Vec<_> = points
        .iter()
        .map(|point| look_up(point, calibration))
        .collect();
    let nearest = nearest(&seen, calibration.width, calibration.height);

    let colored: Vec<_> = points
        .iter()
        .zip(&seen)
        .filter_map(|(point, seen)| {
            let (x, y, distance) = (*seen)?;
            let at = y * calibration.width + x;
            (distance <= nearest[at] + HIDDEN_BEHIND).then(|| ColoredPoint {
                position: point.cast(),
                color: photo[at],
                to_scanner: -point.coords.normalize().cast::<f32>(),
            })
        })
        .collect();
    Colored {
        hidden: points.len() - colored.len(),
        points: colored,
    }
}

/// Column and row in the photo, and the distance from the colour camera.
pub(crate) type Seen = (usize, usize, f64);

/// Where the photo shows a point, seen from the rectified left camera. `None`
/// when it is outside the photo.
pub(crate) fn look_up(point: &Point3<f64>, calibration: &ColorCalibration) -> Option<Seen> {
    let (pixel, distance) = calibration.project(point)?;
    let (x, y) = (pixel.x.round() as usize, pixel.y.round() as usize);
    Some((x, y, distance))
}

/// The distance of the nearest point around every pixel of the photo.
pub(crate) fn nearest(seen: &[Option<Seen>], width: usize, height: usize) -> Vec<f64> {
    let mut nearest = vec![f64::INFINITY; width * height];
    for &(x, y, distance) in seen.iter().flatten() {
        for row in y.saturating_sub(REACH)..=(y + REACH).min(height - 1) {
            for column in x.saturating_sub(REACH)..=(x + REACH).min(width - 1) {
                let value = &mut nearest[row * width + column];
                *value = value.min(distance);
            }
        }
    }
    nearest
}

#[cfg(test)]
pub(crate) mod tests {
    use nalgebra::Vector3;

    use super::*;

    pub(crate) const SIZE: usize = 100;
    /// Focal length of both invented cameras, in pixels.
    const FOCAL: f32 = 100.0;

    /// A colour camera 20 mm to the right of the left one.
    pub(crate) fn calibration() -> ColorCalibration {
        let bytes =
            |values: &[f32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
        let mut camera = [SIZE as u16; 2].map(u16::to_le_bytes).concat();
        camera.extend(bytes(&[FOCAL, 0.0, 50.0, 0.0, FOCAL, 50.0, 0.0, 0.0, 1.0]));
        let position = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, -20.0, 0.0, 0.0];
        ColorCalibration::from_files(&camera, &bytes(&[0.0; 5]), &bytes(&position)).unwrap()
    }

    fn color(depth: impl Fn(usize, usize) -> Option<f64>) -> Colored {
        let f = f64::from(FOCAL);
        let projection = Matrix3x4::new(
            f, 0.0, 50.0, 0.0, //
            0.0, f, 50.0, 0.0, //
            0.0, 0.0, 1.0, 0.0,
        );
        let photo: Vec<_> = (0..SIZE * SIZE)
            .map(|i| [(i % SIZE) as u8, (i / SIZE) as u8, 7])
            .collect();
        let depth = (0..SIZE * SIZE).map(|i| depth(i % SIZE, i / SIZE));
        color_points(depth, SIZE, &projection, &calibration(), &photo)
    }

    #[test]
    fn a_point_gets_the_color_at_its_place_in_the_photo() {
        let colored = color(|x, y| ((x, y) == (60, 30)).then_some(200.0));
        assert_eq!(colored.hidden, 0);
        // 20 mm to the side at 200 mm is 10 pixels.
        let expected = ColoredPoint {
            position: Point3::new(20.0, -40.0, 200.0),
            color: [50, 30, 7],
            to_scanner: Vector3::new(-20.0_f64, 40.0, -200.0).normalize().cast(),
        };
        assert_eq!(colored.points, [expected]);
    }

    #[test]
    fn points_behind_an_edge_get_no_color() {
        // A near object up to column 40 in front of a wall. It hides more of the
        // wall from one camera than from the other.
        let colored = color(|x, y| (y == 50).then_some(if x < 40 { 100.0 } else { 400.0 }));
        let wall = |p: &&ColoredPoint| p.position.z > 200.0;
        assert!(colored.points.iter().filter(wall).count() > 50);
        for point in colored.points.iter().filter(wall) {
            // The near object ends at column 19 of the photo, plus the reach.
            assert!(usize::from(point.color[0]) > 19 + REACH, "{point:?}");
        }
        assert!(colored.hidden > 0);
    }

    #[test]
    fn unknown_depth_gives_no_point() {
        let colored = color(|_, _| None);
        assert!(colored.points.is_empty());
        assert_eq!(colored.hidden, 0);
    }
}
