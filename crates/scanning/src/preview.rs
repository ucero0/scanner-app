//! The cloud shown while a scan is running.

use fusion::CloudPoint;
use nalgebra::{Isometry3, Point3, Vector3};
use tracking::{Plate, Pose};

use crate::ScanSettings;
use crate::cloud::View;
use crate::thinning::Thinner;

/// The plate becomes better known as more markers appear. Points are chosen
/// again only when it changed by more than this, in millimetres.
const PLATE_CHANGE: f64 = 0.1;
/// Below this, in radians, the picture stays as it is instead of jumping.
pub(crate) const TILT_CHANGE: f64 = 0.01;
/// Fewer points can be stray ones instead of the object.
const KNOWN_OBJECT: usize = 300;

/// The part of the cloud that has to be drawn again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Points were added at the end, starting here.
    From(usize),
    Everything,
}

/// A marker found so far, placed like the cloud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapMarker {
    pub position: Point3<f32>,
    /// Whether the newest frame shows it.
    pub is_in_view: bool,
}

/// A point in the marker map.
struct Placed {
    position: Point3<f64>,
    /// Of length one.
    to_scanner: Vector3<f32>,
    frame: u32,
}

#[derive(Default)]
pub struct Preview {
    placed: Vec<Placed>,
    thinner: Thinner,
    plate: Option<Plate>,
    /// Moves the map to the picture. It rarely changes, so that the picture is
    /// steady while the plate is still being discovered.
    to_picture: Option<Isometry3<f64>>,
    shown: Vec<CloudPoint>,
}

impl Preview {
    /// For a map that already lies like a picture on screen.
    pub fn in_place() -> Self {
        Self {
            to_picture: Some(Isometry3::identity()),
            ..Self::default()
        }
    }

    fn to_picture(&self) -> Isometry3<f64> {
        self.to_picture.unwrap_or_default()
    }

    pub fn shown(&self) -> &[CloudPoint] {
        &self.shown
    }

    pub fn add(
        &mut self,
        view: &View,
        frame: u32,
        motion: &Isometry3<f64>,
        markers: &[Point3<f64>],
        settings: &ScanSettings,
    ) -> Change {
        let first = self.placed.len();
        let new = view.laser.iter().map(|p| Placed {
            position: motion * p,
            to_scanner: (motion * -p.coords.normalize()).cast(),
            frame,
        });
        let new = new.filter(|p| !view.has_many_lines || self.thinner.is_new(&p.position));
        self.placed.extend(new);
        let plate = Plate::new(markers, &Point3::from(motion.translation.vector));
        let is_changed = match (&self.plate, &plate) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some(old), Some(new)) => is_different(old, new),
        };
        if !is_changed {
            let start = self.shown.len();
            self.show_from(first, settings);
            return Change::From(start);
        }
        if let Some(new) = &plate {
            let to_picture = self.to_picture.get_or_insert(new.from_map);
            if new.from_map.rotation.angle_to(&to_picture.rotation) > TILT_CHANGE {
                *to_picture = new.from_map;
            }
        }
        self.plate = plate;
        self.shown.clear();
        self.show_from(0, settings);
        Change::Everything
    }

    /// Tells whether a point seen by a scanner in this place is on the object.
    /// `None` as long as the plate is unknown.
    pub fn object_check(
        &self,
        motion: Isometry3<f64>,
        settings: &ScanSettings,
    ) -> Option<impl Fn(&Point3<f64>) -> bool> {
        let plate = self.plate.as_ref()?;
        let to_plate = plate.from_map * motion;
        Some(move |point: &Point3<f64>| settings.keeps(plate, &(to_plate * point)))
    }

    /// Some places of the object as scanned so far, spread evenly and as seen
    /// by a scanner in this place. Empty while there are only a few.
    pub fn object_seen_from(&self, motion: &Isometry3<f64>) -> Vec<Point3<f64>> {
        if self.shown.len() < KNOWN_OBJECT {
            return Vec::new();
        }
        let to_scanner = motion.inverse() * self.to_picture().inverse();
        let step = self.shown.len() / KNOWN_OBJECT;
        let points = self.shown.iter().step_by(step);
        points.map(|p| to_scanner * p.position.cast()).collect()
    }

    /// `newest` is the place of the newest frame, if it is known.
    pub fn place_markers(&self, map: &[Point3<f64>], newest: Option<&Pose>) -> Vec<MapMarker> {
        let to_picture = self.to_picture();
        let mut markers: Vec<_> = map
            .iter()
            .map(|marker| MapMarker {
                position: (to_picture * marker).cast(),
                is_in_view: false,
            })
            .collect();
        for &(_, index) in newest.iter().flat_map(|pose| &pose.pairs) {
            markers[index].is_in_view = true;
        }
        markers
    }

    /// Moves a place in the map to the picture.
    pub fn place_scanner(&self, in_map: &Isometry3<f64>) -> Isometry3<f32> {
        (self.to_picture() * in_map).cast()
    }

    fn show_from(&mut self, first: usize, settings: &ScanSettings) {
        let Some(plate) = &self.plate else {
            return;
        };
        let to_picture = self.to_picture();
        let new = self.placed[first..].iter();
        let kept = new.filter(|p| settings.keeps(plate, &(plate.from_map * p.position)));
        let turn = to_picture.rotation.cast::<f32>();
        self.shown.extend(kept.map(|p| CloudPoint {
            position: (to_picture * p.position).cast(),
            frame: p.frame,
            // Only the finished scan needs it.
            distance: 0.0,
            to_scanner: turn * p.to_scanner,
        }));
    }
}

/// Whether the edge or the surface moved noticeably anywhere on the plate.
fn is_different(old: &Plate, new: &Plate) -> bool {
    let back = old.from_map.inverse();
    let places = [(1.0, 0.0), (-0.5, 0.87), (-0.5, -0.87)];
    (old.radius - new.radius).abs() > PLATE_CHANGE
        || places.iter().any(|(x, y)| {
            let edge = Point3::new(x * old.radius, y * old.radius, 0.0);
            (new.from_map * (back * edge)).z.abs() > PLATE_CHANGE
        })
}

#[cfg(test)]
mod tests {
    use nalgebra::{Translation3, UnitQuaternion};

    use super::*;
    use crate::{Scan, test_rectifier};

    /// Irregular places on a plate, and the top of an object 20 mm high.
    fn plate_and_object() -> (Vec<Point3<f64>>, Vec<Point3<f64>>) {
        let marker = |i: i32| {
            let (angle, reach) = (f64::from(i) * 2.4, 25.0 + f64::from(i * i % 47));
            Point3::new(reach * angle.cos(), reach * angle.sin(), 0.0)
        };
        let object = |i: i32| Point3::new(f64::from(i % 20) - 10.0, f64::from(i / 20), 20.0);
        (
            (0..30).map(marker).collect(),
            (0..200).map(object).collect(),
        )
    }

    /// Away from the plate, as the scanner sees it.
    fn tilted_up() -> Vector3<f64> {
        UnitQuaternion::from_axis_angle(&Vector3::x_axis(), 2.6) * Vector3::z()
    }

    /// The plate turns under a tilted scanner that sees the nearer half.
    fn views() -> Vec<View> {
        let (markers, object) = plate_and_object();
        let scanner = Translation3::new(0.0, 0.0, 300.0)
            * UnitQuaternion::from_axis_angle(&Vector3::x_axis(), 2.6);
        let view = |i: usize| {
            let turn = UnitQuaternion::from_axis_angle(&Vector3::z_axis(), i as f64 * 0.05);
            let markers = markers.iter().map(|m| turn * m).filter(|m| m.y > -5.0);
            // Every frame also shows a stray point under the plate.
            let laser = object.iter().skip(i % 10).step_by(10).copied();
            let laser = laser.chain([Point3::new(0.0, 5.0, -30.0)]);
            View {
                markers: markers.map(|m| scanner * m).collect(),
                laser: laser.map(|p| scanner * (turn * p)).collect(),
                has_many_lines: false,
            }
        };
        (0..140).map(view).collect()
    }

    #[test]
    fn a_later_part_of_a_scan_appears_in_the_same_place() {
        let settings = ScanSettings::default();
        // Where an earlier part showed the markers.
        let place = Translation3::new(12.0, -7.0, 0.0)
            * UnitQuaternion::from_axis_angle(&Vector3::z_axis(), 0.8);
        let (markers, _) = plate_and_object();
        let known: Vec<_> = markers.iter().map(|m| place * m).collect();
        let (mut scan, mut preview) = (Scan::among(&known), Preview::in_place());
        for (frame, view) in (0..).zip(views()) {
            let pose = scan.add(view.clone()).expect("the markers are known");
            preview.add(&view, frame, &pose.motion, scan.markers(), &settings);
            // From where the scanner is shown, it sees its markers where they are.
            let scanner = preview.place_scanner(&pose.motion);
            for &(seen, marker) in &pose.pairs {
                let shown = preview.place_markers(scan.markers(), None)[marker].position;
                let error = (scanner * view.markers[seen].cast::<f32>() - shown).norm();
                assert!(error < 0.05, "{error}");
            }
        }
        assert_eq!(scan.markers().len(), known.len(), "none is there twice");
        let sum: Vector3<f32> = preview.shown().iter().map(|p| p.position.coords).sum();
        let middle = Point3::from(sum / preview.shown().len() as f32);
        let expected = place * Point3::new(-0.5, 4.5, 20.0);
        assert!((middle.cast() - expected).norm() < 0.05, "{middle}");
    }

    #[test]
    fn the_preview_ends_like_the_finished_scan() {
        let settings = ScanSettings::default();
        let (mut scan, mut preview) = (Scan::default(), Preview::default());
        let (mut drawn, mut redraws) = (Vec::new(), 0);
        for (frame, view) in (0..).zip(views()) {
            let shown = view.clone();
            let seen = view.markers.len();
            let pose = scan.add(view).expect("every frame shows enough markers");
            let change = preview.add(&shown, frame, &pose.motion, scan.markers(), &settings);
            let markers = preview.place_markers(scan.markers(), Some(&pose));
            assert_eq!(markers.len(), scan.markers().len());
            let in_view = markers.iter().filter(|m| m.is_in_view);
            assert_eq!(in_view.count(), pose.pairs.len());
            assert!(pose.pairs.len() <= seen);
            // Lying on the plate shows that they moved along with the cloud.
            assert!(markers.iter().all(|m| m.position.z.abs() < 0.01));
            let lost = preview.place_markers(scan.markers(), None);
            assert!(lost.iter().all(|m| !m.is_in_view));
            // The object turns under the scanner and stays in the middle.
            let object = preview.object_seen_from(&pose.motion);
            assert_eq!(object.is_empty(), preview.shown().len() < KNOWN_OBJECT);
            let top = Point3::new(0.0, 0.0, 300.0) + tilted_up() * 20.0;
            assert!(object.iter().all(|p| (p - top).norm() < 25.0));
            let start = match change {
                Change::From(start) => start,
                Change::Everything => {
                    redraws += 1;
                    drawn.clear();
                    0
                }
            };
            drawn.extend_from_slice(&preview.shown()[start..]);
            assert_eq!(drawn, preview.shown(), "the picture misses something");
        }
        assert!(redraws < 30, "{redraws} full redraws");
        let finished = scan.finish(&test_rectifier()).unwrap();
        assert_eq!(finished.markers.len(), 30);
        assert!(finished.markers.iter().all(|m| m.z.abs() < 0.01));
        let finished = finished.object(&settings);
        assert_eq!(finished.len(), 140 * 20, "without points under the plate");
        assert_eq!(drawn.len(), finished.len());
        // The pictures may be placed differently, but have the same shape.
        for (a, b) in [(0, 1000), (7, 2500), (300, 2799)] {
            let length = |c: &[CloudPoint]| (c[a].position - c[b].position).norm();
            assert!((length(&drawn) - length(&finished)).abs() < 0.01);
        }
        // Both stand upright, so only the angle to the plate can be compared.
        for (shown, finished) in drawn.iter().zip(&finished) {
            let (shown, finished) = (shown.to_scanner, finished.to_scanner);
            assert!((shown.norm() - 1.0).abs() < 1e-3);
            assert!(shown.z > 0.5 && (shown.z - finished.z).abs() < 0.01);
        }
    }

    #[test]
    fn nothing_is_added_while_tracking_is_lost() {
        let settings = ScanSettings::default();
        let views = views();
        let too_few = |view: &View| View {
            markers: view.markers[..3].to_vec(),
            ..view.clone()
        };
        // Another plate, where the same markers lie in other places.
        let unknown = |view: &View| View {
            markers: (view.markers.iter().zip(1..))
                .map(|(m, i)| m + Vector3::x() * f64::from(i * i % 23) * 3.0)
                .collect(),
            ..view.clone()
        };
        let lost = views[60..80].iter().map(too_few);
        let lost = lost.chain(views[80..100].iter().map(unknown));
        // Then back to a known area, far from where it was lost.
        let all = views[..60].iter().cloned().chain(lost);
        let all = all.chain(views[10..30].iter().cloned());

        let (mut scan, mut preview) = (Scan::default(), Preview::default());
        for (frame, view) in (0..).zip(all) {
            let shown = view.clone();
            let pose = scan.add(view);
            assert_eq!(pose.is_none(), (60..100).contains(&frame), "frame {frame}");
            if let Some(pose) = pose {
                preview.add(&shown, frame, &pose.motion, scan.markers(), &settings);
            }
        }
        let finished = scan.finish(&test_rectifier()).unwrap();
        assert_eq!(finished.tracked, 80);
        let object = finished.object(&settings);
        assert_eq!((object.len(), preview.shown().len()), (80 * 20, 80 * 20));
        assert!(object.iter().all(|p| !(60..100).contains(&p.frame)));
        // What came after the loss lies where it belongs.
        assert!(object.iter().all(|p| (p.position.z - 20.0).abs() < 0.01));
    }

    #[test]
    fn with_many_lines_the_same_place_is_kept_once() {
        let settings = ScanSettings::default();
        // From the start, or after a while with a single line (story D-10).
        for first in [0, 70] {
            let (mut scan, mut preview) = (Scan::default(), Preview::default());
            for (frame, mut view) in (0..).zip(views()) {
                view.has_many_lines = frame >= first;
                let shown = view.clone();
                let pose = scan.add(view).expect("every frame shows enough markers");
                preview.add(&shown, frame, &pose.motion, scan.markers(), &settings);
            }
            let finished = scan.finish(&test_rectifier()).unwrap().object(&settings);
            // 200 places, seen 14 times each. A place on the edge of a small
            // cube can end up in several of them.
            assert!((200..=800).contains(&finished.len()), "{}", finished.len());
            let single = first as usize * 20;
            let shown = preview.shown().len() - single;
            assert!((200..=800).contains(&shown), "{shown}");
        }
    }

    #[test]
    fn a_wider_plate_brings_points_back() {
        let settings = ScanSettings::default();
        let mut preview = Preview::default();
        let square = |size: f64| {
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(x, y)| Point3::new(x * size, y * size, 0.0))
        };
        // The scanner looks down from above.
        let motion = Isometry3::translation(0.0, 0.0, 300.0);
        let far = Point3::new(60.0, 0.0, -290.0);
        let mut add = |size| {
            let view = View {
                laser: vec![far],
                ..View::default()
            };
            preview.add(&view, 0, &motion, &square(size), &settings);
            preview.shown().len()
        };
        assert_eq!(add(20.0), 0, "outside the plate known so far");
        assert_eq!(add(60.0), 2, "both sightings are on the wider plate");
    }
}
