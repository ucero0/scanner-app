//! Colours a laser scan with the photos of turns in HD, and joins it with their
//! points (stories H-03 and T-09).

use calibration::ColorCalibration;
use fusion::{Cloud, CloudPoint, ColoredPoint, NO_COLOR};
use nalgebra::{Isometry3, Point3, Unit, Vector3};
use rayon::prelude::*;
use recon::local_planes;
use recording::Stop;
use tracking::{MarkerSettings, Pose, find_pose};

use crate::ScanError;
use crate::coloring::{Seen, look_up, nearest};
use crate::depth_scan::{DepthCalibration, JoinedShots, place_shots};
use crate::thinning::Thinner;

/// Points this far behind another one at the same place in a photo are hidden,
/// in millimetres. Stricter than for a single shot, because other photos show
/// the point too.
const HIDDEN_BEHIND: f64 = 1.5;
/// Photos that see the surface flatter than this are not used: the cosine of
/// the angle between the view and the surface normal.
const FLATTEST: f64 = 0.2;
/// How many photos give a point its colour. The average has less noise.
const PHOTOS: usize = 3;

pub struct PhotoColored {
    pub points: Vec<ColoredPoint>,
    /// Points without others around them, which are left out.
    pub strays: usize,
    /// Points that no photo shows, which are left out.
    pub unseen: usize,
    /// How many markers both turns show.
    pub shared_markers: usize,
    /// Typical distance between the markers of both turns, in millimetres.
    pub marker_error: f64,
}

/// `points` and `markers` come from the laser scan. The object must stand on
/// the plate in the same place in both turns. Points that are very close
/// together are joined to one.
pub fn color_with_photos(
    points: &[CloudPoint],
    markers: &[Point3<f64>],
    stops: &[Stop],
    calibration: &DepthCalibration,
    settings: &MarkerSettings,
) -> Result<PhotoColored, ScanError> {
    let shots = place_shots(stops, calibration, settings)?;
    let placement = shots.placement()?;
    let on_plate = shots.markers().iter();
    let on_plate: Vec<_> = on_plate.map(|m| placement.plate.from_map * m).collect();
    let to_scan =
        find_pose(&on_plate, markers, &Isometry3::identity()).ok_or(ScanError::DifferentMarkers)?;
    let looked = look_at_photos(points, stops, &placement.to_plate, &to_scan, calibration)?;
    let colored: Vec<_> = looked
        .points
        .iter()
        .filter_map(|&(point, color)| {
            let color = color?;
            Some(ColoredPoint { color, ..point })
        })
        .collect();
    Ok(PhotoColored {
        strays: looked.strays,
        unseen: looked.points.len() - colored.len(),
        points: colored,
        shared_markers: to_scan.pairs.len(),
        marker_error: to_scan.error,
    })
}

/// One cloud of a laser scan and the turns in HD of the same object, which was
/// not moved on the plate. The laser points get their colours from the photos;
/// those that no photo shows are kept without one.
pub fn join_with_laser(
    laser: &Cloud,
    turns: &JoinedShots,
    stops: &[Stop],
    calibration: &DepthCalibration,
) -> Result<Cloud, ScanError> {
    let known: Vec<_> = laser.markers.iter().map(|m| m.cast()).collect();
    let to_scan = find_pose(&turns.markers, &known, &Isometry3::identity())
        .ok_or(ScanError::DifferentMarkers)?;
    let to_plate = &turns.placement.to_plate;
    let looked = look_at_photos(&laser.points, stops, to_plate, &to_scan, calibration)?;
    let mut points: Vec<_> = looked
        .points
        .into_iter()
        .map(|(point, color)| ColoredPoint {
            color: color.unwrap_or(NO_COLOR),
            ..point
        })
        .collect();
    let motion = &to_scan.motion;
    let turn = motion.rotation.cast::<f32>();
    points.extend(turns.points.iter().map(|p| ColoredPoint {
        position: (motion * p.position.cast::<f64>()).cast(),
        to_scanner: turn * p.to_scanner,
        color: p.color,
    }));
    let is_shared = |marker: usize| to_scan.pairs.iter().any(|&(seen, _)| seen == marker);
    let others = turns.markers.iter().enumerate();
    let others = others.filter(|(marker, _)| !is_shared(*marker));
    let mut markers = laser.markers.clone();
    markers.extend(others.map(|(_, place)| (motion * place).cast::<f32>()));
    Ok(Cloud::colored(&points, markers))
}

struct Looked {
    /// With the colour from the photos, if one shows the point.
    points: Vec<(ColoredPoint, Option<[u8; 3]>)>,
    /// Points without others around them, which are left out.
    strays: usize,
}

/// `to_plate` has the place of every stop, and `to_scan` moves their plate to that
/// of the points.
fn look_at_photos(
    points: &[CloudPoint],
    stops: &[Stop],
    to_plate: &[Option<Isometry3<f64>>],
    to_scan: &Pose,
    calibration: &DepthCalibration,
) -> Result<Looked, ScanError> {
    let from_plate = to_scan.motion;
    let photos = stops
        .iter()
        .zip(to_plate)
        .filter_map(|(stop, to_plate)| Some((stop, (from_plate * to_plate.as_ref()?).inverse())))
        .map(|(stop, from_scan)| {
            Ok(Photo {
                pixels: calibration.photo(&stop.photo)?.pixels,
                from_scan,
            })
        })
        .collect::<Result<Vec<_>, ScanError>>()?;

    let mut thinner = Thinner::default();
    let points = points.iter().filter(|p| thinner.is_new(&p.position.cast()));
    let points: Vec<_> = points.collect();
    let positions: Vec<_> = points.iter().map(|p| p.position.cast()).collect();
    let (surface, directions): (Vec<SurfacePoint>, Vec<_>) = points
        .iter()
        .zip(&positions)
        .zip(local_planes(&positions))
        .filter_map(|((point, position), plane)| {
            Some(((*position, plane?.normal), point.to_scanner))
        })
        .unzip();
    let colors = colors(&surface, &photos, calibration.color());
    let point = |(((place, _), to_scanner), color): ((&SurfacePoint, _), _)| {
        let position = place.cast();
        let point = ColoredPoint {
            position,
            color: NO_COLOR,
            to_scanner,
        };
        (point, color)
    };
    Ok(Looked {
        strays: points.len() - surface.len(),
        points: surface
            .iter()
            .zip(directions)
            .zip(colors)
            .map(point)
            .collect(),
    })
}

struct Photo {
    pixels: Vec<[u8; 3]>,
    /// Moves points of the scan to the rectified left camera of this shot.
    from_scan: Isometry3<f64>,
}

/// What one photo shows of a point.
#[derive(Clone, Copy)]
struct Look {
    /// 1 when seen straight on, 0 when seen from the side.
    facing: f64,
    color: [u8; 3],
}

type SurfacePoint = (Point3<f64>, Unit<Vector3<f64>>);

/// The colour of every point, from the photos that see it most directly.
fn colors(
    surface: &[SurfacePoint],
    photos: &[Photo],
    calibration: &ColorCalibration,
) -> Vec<Option<[u8; 3]>> {
    let looks: Vec<_> = photos
        .par_iter()
        .map(|photo| looks(surface, photo, calibration))
        .collect();
    let color = |i| blend(looks.iter().filter_map(|photo| photo[i]).collect());
    (0..surface.len()).into_par_iter().map(color).collect()
}

fn looks(
    surface: &[SurfacePoint],
    photo: &Photo,
    calibration: &ColorCalibration,
) -> Vec<Option<Look>> {
    let moved = |(point, _): &SurfacePoint| photo.from_scan * point;
    let seen: Vec<_> = surface
        .iter()
        .map(|point| look_up(&moved(point), calibration))
        .collect();
    let nearest = nearest(&seen, calibration.width, calibration.height);
    let look = |(point, seen): (&SurfacePoint, &Option<Seen>)| {
        let (x, y, distance) = (*seen)?;
        let at = y * calibration.width + x;
        // The colour camera is so close to the left one that its angle to the
        // surface is nearly the same.
        let view = moved(point).coords.normalize();
        let facing = view.dot(&(photo.from_scan * point.1)).abs();
        let is_used = facing > FLATTEST && distance <= nearest[at] + HIDDEN_BEHIND;
        is_used.then(|| Look {
            facing,
            color: photo.pixels[at],
        })
    };
    surface.iter().zip(&seen).map(look).collect()
}

/// The average of the most direct looks, where more direct ones count more.
fn blend(mut looks: Vec<Look>) -> Option<[u8; 3]> {
    looks.sort_by(|a, b| b.facing.total_cmp(&a.facing));
    looks.truncate(PHOTOS);
    let weight = |look: &Look| look.facing.powi(2);
    let total: f64 = looks.iter().map(weight).sum();
    let channel = |c: usize| {
        let parts = looks
            .iter()
            .map(|look| weight(look) * f64::from(look.color[c]));
        (parts.sum::<f64>() / total).round() as u8
    };
    (!looks.is_empty()).then(|| [0, 1, 2].map(channel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coloring::tests::{SIZE, calibration};

    fn photo(color: [u8; 3], degrees: f64) -> Photo {
        // Turned around a point 200 mm in front of the camera.
        let center = Vector3::new(0.0, 0.0, 200.0);
        let turn = Isometry3::rotation(Vector3::y() * degrees.to_radians());
        Photo {
            pixels: vec![color; SIZE * SIZE],
            from_scan: Isometry3::translation(0.0, 0.0, 200.0) * turn * Isometry3::from(-center),
        }
    }

    fn facing_camera(z: f64) -> SurfacePoint {
        (Point3::new(0.0, 0.0, z), Vector3::z_axis())
    }

    #[test]
    fn the_most_direct_photos_give_the_color() {
        let photos = [
            photo([200, 0, 0], 60.0),
            photo([90, 30, 10], 0.0),
            photo([90, 30, 10], 10.0),
            photo([90, 30, 10], -10.0),
        ];
        let found = colors(&[facing_camera(200.0)], &photos, &calibration());
        assert_eq!(found, [Some([90, 30, 10])]);
    }

    #[test]
    fn photos_from_the_side_are_not_used() {
        let found = colors(
            &[facing_camera(200.0)],
            &[photo([9; 3], 85.0)],
            &calibration(),
        );
        assert_eq!(found, [None]);
    }

    #[test]
    fn a_hidden_point_takes_no_color_from_what_hides_it() {
        // The front point covers the back one for a camera 20 mm to the side.
        let back = (Point3::new(-20.0, 0.0, 400.0), Vector3::z_axis());
        let front = (Point3::new(0.0, 0.0, 200.0), Vector3::z_axis());
        let photos = [photo([9; 3], 0.0)];
        let found = colors(&[front, back], &photos, &calibration());
        assert_eq!(found, [Some([9; 3]), None]);
    }

    #[test]
    fn more_direct_looks_count_more() {
        let look = |facing, value| Look {
            facing,
            color: [value; 3],
        };
        assert_eq!(blend(vec![look(1.0, 100), look(0.5, 200)]), Some([120; 3]));
        assert_eq!(blend(Vec::new()), None);
    }
}
