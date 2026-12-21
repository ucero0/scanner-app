//! Joins what single frames show into one cloud.

use calibration::Rectifier;
use device::{RawFrame, STEREO_WIDTH, StereoFrame};
use fusion::CloudPoint;
use nalgebra::{Isometry3, Point3};
use recon::{DotKind, ProfileSettings, erase_dots};
use tracking::{MarkerMap, MarkerSettings, Plate, Pose, find_pose, locate_markers};

use crate::ScanError;
use crate::images::{dots, laser_profile};

#[derive(Debug, Clone, PartialEq)]
pub struct ScanSettings {
    pub markers: MarkerSettings,
    pub laser: ProfileSettings,
    /// Points lower than this over the plate are removed, in millimetres.
    pub above: f64,
    pub keep_all: bool,
}

impl Default for ScanSettings {
    fn default() -> Self {
        let markers = MarkerSettings::default();
        Self {
            markers,
            laser: ProfileSettings {
                near: markers.near,
                far: markers.far,
                sheet: None,
            },
            above: 1.0,
            keep_all: false,
        }
    }
}

impl ScanSettings {
    /// Whether to keep a point that was already moved to the plate.
    pub(crate) fn keeps(&self, plate: &Plate, point: &Point3<f64>) -> bool {
        self.keep_all || (plate.covers(point) && point.z >= self.above)
    }
}

/// What one frame shows, as seen from the scanner.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub markers: Vec<Point3<f64>>,
    pub laser: Vec<Point3<f64>>,
}

impl View {
    pub fn new(
        raw: &RawFrame,
        rectifier: &Rectifier,
        settings: &ScanSettings,
    ) -> Result<Self, ScanError> {
        let frame = StereoFrame::new(raw)?;
        let (mut left, mut right) = (frame.left().to_vec(), frame.right().to_vec());
        let left_dots = dots(&left, DotKind::Bright)?;
        let right_dots = dots(&right, DotKind::Bright)?;
        let markers = locate_markers(&left_dots, &right_dots, rectifier, &settings.markers);
        erase_dots(&mut left, STEREO_WIDTH, &left_dots);
        erase_dots(&mut right, STEREO_WIDTH, &right_dots);
        Ok(Self {
            markers: markers.iter().map(|m| m.position).collect(),
            laser: laser_profile(&left, &right, rectifier, &settings.laser)?.points,
        })
    }
}

/// All frames so far, and the markers they show together.
#[derive(Default)]
pub struct Scan {
    views: Vec<View>,
    map: Option<MarkerMap>,
}

impl Scan {
    /// Adds the next frame. Returns its place in the marker map, or `None` when
    /// tracking is lost.
    pub fn add(&mut self, view: View) -> Option<Pose> {
        if self.map.is_none() {
            self.map = MarkerMap::start(&view.markers);
        }
        let pose = self.map.as_mut().and_then(|m| m.track(&view.markers));
        self.views.push(view);
        pose
    }

    pub fn views(&self) -> &[View] {
        &self.views
    }

    pub fn markers(&self) -> &[Point3<f64>] {
        self.map.as_ref().map_or(&[], MarkerMap::markers)
    }

    /// Joins everything. The map is best at the end, so every frame is placed
    /// again.
    pub fn finish(&self) -> Result<Finished, ScanError> {
        let map = self.map.as_ref().ok_or(ScanError::NoMarkers)?;
        let motions: Vec<_> = self
            .views
            .iter()
            .map(|v| find_pose(&v.markers, map.markers()).map(|p| p.motion))
            .collect();
        let first = motions
            .iter()
            .flatten()
            .next()
            .ok_or(ScanError::NeverTracked)?;
        let scanner = Point3::from(first.translation.vector);
        let plate = Plate::new(map.markers(), &scanner).ok_or(ScanError::NoPlate)?;
        Ok(Finished {
            points: join(&self.views, &motions, &plate),
            markers: map.markers().iter().map(|m| plate.from_map * m).collect(),
            tracked: motions.iter().flatten().count(),
            plate,
        })
    }
}

pub struct Finished {
    /// Every laser point, moved to the plate, with the number of its frame.
    pub points: Vec<(Point3<f64>, u32)>,
    /// Every marker found, moved to the plate.
    pub markers: Vec<Point3<f64>>,
    pub plate: Plate,
    /// How many frames have a known position.
    pub tracked: usize,
}

impl Finished {
    /// The points that belong to the object.
    pub fn object(&self, settings: &ScanSettings) -> Vec<CloudPoint> {
        let kept = self.points.iter();
        kept.filter(|(p, _)| settings.keeps(&self.plate, p))
            .map(|&(p, frame)| CloudPoint {
                position: p.cast(),
                frame,
            })
            .collect()
    }
}

/// Moves every laser point to its place on the plate. Frames without a known
/// position are left out.
fn join(
    views: &[View],
    motions: &[Option<Isometry3<f64>>],
    plate: &Plate,
) -> Vec<(Point3<f64>, u32)> {
    let placed = (0..).zip(views.iter().zip(motions));
    placed
        .filter_map(|(frame, (view, motion))| {
            Some((frame, view, plate.from_map * motion.as_ref()?))
        })
        .flat_map(|(frame, view, motion)| view.laser.iter().map(move |p| (motion * p, frame)))
        .collect()
}
