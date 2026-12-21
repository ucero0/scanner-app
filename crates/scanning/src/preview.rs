//! The cloud shown while a scan is running.

use fusion::CloudPoint;
use nalgebra::{Isometry3, Point3};
use tracking::Plate;

use crate::ScanSettings;

/// The plate becomes better known as more markers appear. Points are chosen
/// again only when it changed by more than this, in millimetres.
const PLATE_CHANGE: f64 = 0.1;
/// Below this, in radians, the picture stays as it is instead of jumping.
const TILT_CHANGE: f64 = 0.01;

/// The part of the cloud that has to be drawn again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Points were added at the end, starting here.
    From(usize),
    Everything,
}

#[derive(Default)]
pub struct Preview {
    /// All points in the marker map, with the number of their frame.
    placed: Vec<(Point3<f64>, u32)>,
    plate: Option<Plate>,
    /// Moves the map to the picture. It rarely changes, so that the picture is
    /// steady while the plate is still being discovered.
    to_picture: Isometry3<f64>,
    shown: Vec<CloudPoint>,
}

impl Preview {
    pub fn shown(&self) -> &[CloudPoint] {
        &self.shown
    }

    pub fn add(
        &mut self,
        laser: &[Point3<f64>],
        frame: u32,
        motion: &Isometry3<f64>,
        markers: &[Point3<f64>],
        settings: &ScanSettings,
    ) -> Change {
        let first = self.placed.len();
        self.placed
            .extend(laser.iter().map(|p| (motion * p, frame)));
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
            let tilt = new.from_map.rotation.angle_to(&self.to_picture.rotation);
            if self.plate.is_none() || tilt > TILT_CHANGE {
                self.to_picture = new.from_map;
            }
        }
        self.plate = plate;
        self.shown.clear();
        self.show_from(0, settings);
        Change::Everything
    }

    fn show_from(&mut self, first: usize, settings: &ScanSettings) {
        let Some(plate) = &self.plate else {
            return;
        };
        let new = self.placed[first..].iter();
        let kept = new.filter(|(p, _)| settings.keeps(plate, &(plate.from_map * p)));
        self.shown.extend(kept.map(|&(p, frame)| CloudPoint {
            position: (self.to_picture * p).cast(),
            frame,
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
    use nalgebra::{Translation3, UnitQuaternion, Vector3};

    use super::*;
    use crate::{Scan, View};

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
            }
        };
        (0..140).map(view).collect()
    }

    #[test]
    fn the_preview_ends_like_the_finished_scan() {
        let settings = ScanSettings::default();
        let (mut scan, mut preview) = (Scan::default(), Preview::default());
        let (mut drawn, mut redraws) = (Vec::new(), 0);
        for (frame, view) in (0..).zip(views()) {
            let laser = view.laser.clone();
            let motion = scan.add(view).expect("every frame shows enough markers");
            let change = preview.add(&laser, frame, &motion, scan.markers(), &settings);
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
        let finished = scan.finish().unwrap().object(&settings);
        assert_eq!(finished.len(), 140 * 20, "without points under the plate");
        assert_eq!(drawn.len(), finished.len());
        // The pictures may be placed differently, but have the same shape.
        for (a, b) in [(0, 1000), (7, 2500), (300, 2799)] {
            let length = |c: &[CloudPoint]| (c[a].position - c[b].position).norm();
            assert!((length(&drawn) - length(&finished)).abs() < 0.01);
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
            preview.add(&[far], 0, &motion, &square(size), &settings);
            preview.shown().len()
        };
        assert_eq!(add(20.0), 0, "outside the plate known so far");
        assert_eq!(add(60.0), 2, "both sightings are on the wider plate");
    }
}
