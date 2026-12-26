//! The cloud shown while a turn in HD is taken. Every stop adds its shot at once,
//! placed by its markers. The finished cloud is joined from all shots again.

use std::ops::RangeInclusive;

use device_api::{DepthFrame, Photo, RawFrame};
use fusion::{ColoredPoint, Extent};
use nalgebra::{Isometry3, Point3};
use recording::Stop;

use crate::ScanError;
use crate::ScanSettings;
use crate::camera_images::CameraImages;
use crate::cloud::{Scan, View};
use crate::depth_scan::{DepthCalibration, blend, place_on_plate};
use crate::preview::{MapMarker, TILT_CHANGE};

/// Only every fourth point is shown, which saves time and memory. Neighbouring
/// stops see the same places, so the gaps fill up.
const STEP: usize = 4;
/// A marker of the map this near to one in the newest shot is the same, in
/// millimetres. As in the map itself.
const SAME_MARKER: f64 = 2.0;

/// All stops so far, with the newest one.
#[derive(Debug, Clone)]
pub struct ShotUpdate {
    /// The whole cloud, which replaces the one before.
    pub points: Vec<ColoredPoint>,
    pub extent: Extent,
    pub markers: Vec<MapMarker>,
    /// Where the scanner was at the newest stop, see
    /// [`calibration::Rectifier::scanner`]. `None` if that is unknown.
    pub scanner: Option<Isometry3<f32>>,
    /// What the cameras saw at the newest stop.
    pub images: CameraImages,
    pub photo: Picture,
    pub depth: Picture,
    /// Markers that both cameras saw there.
    pub markers_in_view: usize,
    pub stops: usize,
    /// Stops with a known place.
    pub placed: usize,
    /// Whether the newest one has.
    pub is_newest_placed: bool,
}

pub struct ShotPreview<'a> {
    calibration: &'a DepthCalibration,
    settings: ScanSettings,
    joiner: Joiner,
}

impl<'a> ShotPreview<'a> {
    /// `known` are markers that an earlier part of the same scan found, as it
    /// showed them, or nothing. This turn then appears in the same place.
    pub fn new(calibration: &'a DepthCalibration, above: f64, known: Vec<Point3<f64>>) -> Self {
        Self {
            calibration,
            settings: ScanSettings {
                above,
                ..ScanSettings::default()
            },
            joiner: Joiner::among(known),
        }
    }

    pub fn add(&mut self, stop: &Stop) -> Result<ShotUpdate, ScanError> {
        let (markers, images, depth) = self.look(&stop.shot)?;
        let photo = photo_picture(&self.calibration.photo(&stop.photo)?);
        let colored = self.calibration.color_shot(&stop.shot, &stop.photo)?;
        let points = colored.points.into_iter().step_by(STEP).collect();
        let markers_in_view = markers.len();
        self.joiner.add(markers, points);
        let joined = self.joiner.join(self.settings.above);
        Ok(ShotUpdate {
            extent: Extent::new(joined.points.iter().map(|p| &p.position)),
            points: joined.points,
            markers: joined.markers,
            images,
            photo,
            depth,
            markers_in_view,
            stops: self.joiner.points.len(),
            placed: joined.placed,
            is_newest_placed: joined.newest.is_some(),
            scanner: joined
                .newest
                .map(|newest| (newest * self.calibration.scanner()).cast()),
        })
    }

    fn look(
        &self,
        shot: &RawFrame,
    ) -> Result<(Vec<Point3<f64>>, CameraImages, Picture), ScanError> {
        let frame = self.calibration.depth_frame(shot)?;
        let dots = DepthCalibration::dots(&frame)?;
        let markers = self.calibration.locate(&dots, &self.settings.markers);
        let images = CameraImages::of_shot(&frame, dots);
        let depth = depth_picture(&frame, &self.calibration.working_distance().range);
        Ok((markers, images, depth))
    }
}

/// A small coloured picture for the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Red, green and blue, row by row.
    pub pixels: Vec<[u8; 3]>,
    /// Width and height.
    pub size: [usize; 2],
}

impl Picture {
    /// Leaves out every second row and column, which is enough for a window.
    fn half<T: Copy>(pixels: &[T], width: usize, color: impl Fn(T) -> [u8; 3]) -> Self {
        let rows = pixels.chunks_exact(width).step_by(2);
        let size = [width.div_ceil(2), rows.len()];
        let pixels = rows.flat_map(|row| row.iter().step_by(2));
        Self {
            pixels: pixels.map(|&pixel| color(pixel)).collect(),
            size,
        }
    }
}

fn photo_picture(photo: &Photo) -> Picture {
    Picture::half(&photo.pixels, photo.width, |pixel| pixel)
}

/// Red is near and blue is far, over the working distance. Black is unknown.
fn depth_picture(frame: &DepthFrame, range: &RangeInclusive<f64>) -> Picture {
    let length = range.end() - range.start();
    Picture::half(&frame.depth, frame.width, |steps| {
        if steps == 0 {
            return [0; 3];
        }
        let distance = f64::from(steps) * frame.step_mm;
        let share = ((distance - range.start()) / length).clamp(0.0, 1.0);
        // From red over yellow, green and cyan to blue.
        let band = |middle: f64| {
            let away = (share * 4.0 - middle).abs();
            ((2.0 - away).clamp(0.0, 1.0) * 255.0) as u8
        };
        [band(0.0), band(2.0), band(4.0)]
    })
}

/// Joins what the stops show, without knowing the scanner.
#[derive(Default)]
struct Joiner {
    /// From an earlier part of the scan.
    known: Vec<Point3<f64>>,
    markers: Vec<Vec<Point3<f64>>>,
    /// Seen from the scanner.
    points: Vec<Vec<ColoredPoint>>,
    /// Moves the marker map to the picture. It rarely changes, so that the
    /// picture is steady while the plate is still being discovered.
    to_picture: Option<Isometry3<f64>>,
}

#[derive(Default)]
struct Joined {
    points: Vec<ColoredPoint>,
    markers: Vec<MapMarker>,
    placed: usize,
    /// Moves what the newest stop saw to the picture.
    newest: Option<Isometry3<f64>>,
}

impl Joiner {
    fn among(known: Vec<Point3<f64>>) -> Self {
        Self {
            to_picture: (!known.is_empty()).then(Isometry3::identity),
            known,
            ..Self::default()
        }
    }

    fn add(&mut self, markers: Vec<Point3<f64>>, points: Vec<ColoredPoint>) {
        self.markers.push(markers);
        self.points.push(points);
    }

    /// Empty as long as the markers don't show the plate.
    fn join(&mut self, above: f64) -> Joined {
        let views = self.markers.iter().map(|markers| View {
            markers: markers.clone(),
            ..View::default()
        });
        let scan = Scan::of_more_shots(&self.known, views.collect());
        let Ok(placement) = scan.placement() else {
            return Joined::default();
        };
        let plate = &placement.plate;
        let to_picture = self.to_picture.get_or_insert(plate.from_map);
        if plate.from_map.rotation.angle_to(&to_picture.rotation) > TILT_CHANGE {
            *to_picture = plate.from_map;
        }
        let shift = *to_picture * plate.from_map.inverse();
        let shots = self.points.iter().zip(&placement.to_plate);
        let placed: Vec<_> = shots
            .filter_map(|(points, to_plate)| Some((points, to_plate.as_ref()?)))
            .map(|(points, to_plate)| place_on_plate(points, to_plate, plate, above))
            .collect();
        let mut points = blend(&placed);
        let turn = shift.rotation.cast::<f32>();
        for point in &mut points {
            point.position = (shift * point.position.cast::<f64>()).cast();
            point.to_scanner = turn * point.to_scanner;
        }
        let newest = placement.to_plate.last().and_then(Option::as_ref);
        let in_view: Vec<_> = newest
            .zip(self.markers.last())
            .map(|(to_plate, seen)| seen.iter().map(|m| to_plate * m).collect())
            .unwrap_or_default();
        let marker = |place: &Point3<f64>| {
            let place = plate.from_map * place;
            let is_same = |seen: &Point3<f64>| (seen - place).norm() < SAME_MARKER;
            MapMarker {
                position: (shift * place).cast(),
                is_in_view: in_view.iter().any(is_same),
            }
        };
        Joined {
            points,
            markers: scan.markers().iter().map(marker).collect(),
            placed: placed.len(),
            newest: newest.map(|to_plate| shift * to_plate),
        }
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::{Translation3, UnitQuaternion, Vector3};

    use super::*;

    const STOPS: usize = 24;

    /// The plate turns under a tilted scanner that sees its nearer half.
    fn stop(number: usize) -> (Vec<Point3<f64>>, Vec<ColoredPoint>) {
        let scanner = Translation3::new(0.0, 0.0, 300.0)
            * UnitQuaternion::from_axis_angle(&Vector3::x_axis(), 2.6);
        let angle = number as f64 * std::f64::consts::TAU / STOPS as f64;
        let turn = UnitQuaternion::from_axis_angle(&Vector3::z_axis(), angle);
        let marker = |i: i32| {
            let (angle, reach) = (f64::from(i) * 2.4, 25.0 + f64::from(i * i % 47));
            turn * Point3::new(reach * angle.cos(), reach * angle.sin(), 0.0)
        };
        let markers = (0..30).map(marker).filter(|m| m.y > -5.0);
        // The top of an object, and a point on the plate itself.
        let object = (0..100).map(|i| Point3::new(f64::from(i % 10), f64::from(i / 10), 20.0));
        let object = object.chain([Point3::new(15.0, 0.0, 0.0)]);
        let point = |p: Point3<f64>| ColoredPoint {
            position: (scanner * (turn * p)).cast(),
            color: [10, 20, 30],
            to_scanner: -Vector3::z(),
        };
        (
            markers.map(|m| scanner * m).collect(),
            object.map(point).collect(),
        )
    }

    fn center(points: &[ColoredPoint]) -> Point3<f32> {
        let sum: Vector3<f32> = points.iter().map(|p| p.position.coords).sum();
        Point3::from(sum / points.len() as f32)
    }

    #[test]
    fn every_stop_adds_to_a_steady_picture() {
        let mut joiner = Joiner::default();
        let mut first = None;
        let mut found = 0;
        for number in 0..STOPS {
            let (markers, points) = stop(number);
            let seen = markers.len();
            joiner.add(markers, points);
            let picture = joiner.join(1.0);
            assert_eq!(picture.placed, number + 1);
            // The scanner stays where it is above the turning markers.
            let newest = picture.newest.unwrap();
            let object = stop(number).1[0].position.cast::<f64>();
            let shown = picture.points.iter();
            let away = shown.map(|p| (newest * object - p.position.cast()).norm());
            assert!(away.fold(f64::MAX, f64::min) < 0.3);
            assert!((newest.translation.vector.norm() - 300.0).abs() < 60.0);
            // Without the plate, and in the same place at every stop.
            let middle = center(&picture.points);
            assert!(
                (middle - *first.get_or_insert(middle)).norm() < 0.3,
                "{middle}"
            );
            assert!(picture.points.iter().all(|p| p.color == [10, 20, 30]));
            let in_view = picture.markers.iter().filter(|m| m.is_in_view).count();
            assert!(in_view > 0 && in_view <= seen);
            assert!(picture.markers.len() >= found);
            found = picture.markers.len();
        }
        assert_eq!(found, 30);
    }

    #[test]
    fn another_turn_appears_in_the_place_of_the_first() {
        let full_turn = |mut joiner: Joiner| {
            (0..STOPS).for_each(|number| {
                let (markers, points) = stop(number);
                joiner.add(markers, points);
            });
            joiner.join(1.0)
        };
        let first = full_turn(Joiner::default());
        // As shown on screen, turned and moved like nothing else.
        let place = Translation3::new(7.0, -4.0, 0.0)
            * UnitQuaternion::from_axis_angle(&Vector3::z_axis(), 1.0);
        let known = first.markers.iter().map(|m| place * m.position.cast());
        let second = full_turn(Joiner::among(known.collect()));
        assert_eq!(second.placed, STOPS);
        assert_eq!(second.markers.len(), first.markers.len());
        let expected = place * center(&first.points).cast::<f64>();
        let middle = center(&second.points).cast::<f64>();
        assert!((middle - expected).norm() < 0.05, "{middle} {expected}");
    }

    #[test]
    fn the_depth_picture_shows_near_far_and_unknown() {
        let mut depth = vec![9; 6 * 2];
        (depth[0], depth[2], depth[4]) = (200, 400, 0);
        let frame = DepthFrame {
            width: 6,
            depth,
            step_mm: 1.0,
            marker_images: [&[], &[]],
            infrared: Vec::new(),
            header: &[],
        };
        let picture = depth_picture(&frame, &(200.0..=400.0));
        assert_eq!(picture.size, [3, 1]);
        assert_eq!(picture.pixels, [[255, 0, 0], [0, 0, 255], [0, 0, 0]]);
    }

    #[test]
    fn a_stop_without_known_markers_adds_nothing() {
        let mut joiner = Joiner::default();
        joiner.add(Vec::new(), stop(0).1);
        assert!(joiner.join(1.0).points.is_empty());

        let (markers, points) = stop(0);
        joiner.add(markers, points);
        let before = joiner.join(1.0);
        assert_eq!(before.placed, 1);
        joiner.add(Vec::new(), stop(1).1);
        let after = joiner.join(1.0);
        assert!(after.newest.is_none());
        assert_eq!(after.points, before.points);
        assert!(after.markers.iter().all(|m| !m.is_in_view));
    }
}
