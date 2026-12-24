//! Joins what single frames show into one cloud.

use calibration::Rectifier;
use device_api::StereoFrame;
use fusion::CloudPoint;
use nalgebra::{Isometry3, Point3, Vector3};
use recon::ProfileSettings;
use tracking::{MarkerMap, MarkerSettings, Plate, Pose, find_pose};

use crate::DistanceRange;
use crate::Lines;
use crate::ScanError;
use crate::camera_images::Detections;
use crate::thinning::Thinner;

#[derive(Debug, Clone, PartialEq)]
pub struct ScanSettings {
    pub markers: MarkerSettings,
    pub laser: ProfileSettings,
    pub lines: Lines,
    /// Points lower than this over the plate are removed, in millimetres.
    pub above: f64,
    pub keep_all: bool,
    /// Markers that an earlier part of the same scan found, as it showed them, or
    /// nothing. A live scan then appears in the same place.
    pub known: Vec<Point3<f64>>,
}

impl Default for ScanSettings {
    fn default() -> Self {
        let markers = MarkerSettings::default();
        Self {
            markers,
            laser: ProfileSettings {
                near: *DistanceRange::LIMITS.start(),
                far: *DistanceRange::LIMITS.end(),
                sheet: None,
            },
            lines: Lines::Single,
            above: 1.0,
            keep_all: false,
            known: Vec::new(),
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
    /// Then the next frames show the same places again, so points that are very
    /// close together are removed.
    pub has_many_lines: bool,
}

impl View {
    pub fn new(
        frame: &StereoFrame,
        rectifier: &Rectifier,
        settings: &ScanSettings,
    ) -> Result<Self, ScanError> {
        let found = Detections::new(frame, &settings.lines.line_settings())?;
        Ok(found.view(rectifier, settings, &settings.lines))
    }
}

/// All frames so far, and the markers they show together.
#[derive(Default)]
pub struct Scan {
    views: Vec<View>,
    map: Option<MarkerMap>,
}

impl Scan {
    /// For shots from clearly different places, such as the stops of a
    /// turntable.
    pub fn of_shots(views: Vec<View>) -> Self {
        Self::of_more_shots(&[], views)
    }

    /// As [`Self::of_shots`]. If markers are known already, everything is placed
    /// by them.
    pub(crate) fn of_more_shots(known: &[Point3<f64>], views: Vec<View>) -> Self {
        let shots: Vec<_> = views.iter().map(|v| v.markers.as_slice()).collect();
        let map = if known.is_empty() {
            MarkerMap::from_shots(&shots)
        } else {
            MarkerMap::from_known(known, &shots)
        };
        Self { map, views }
    }

    /// Goes on where another scan of the same plate found these markers.
    pub(crate) fn among(known: &[Point3<f64>]) -> Self {
        Self {
            map: MarkerMap::start(known),
            views: Vec::new(),
        }
    }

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
    pub fn finish(&self, rectifier: &Rectifier) -> Result<Finished, ScanError> {
        let placement = self.placement()?;
        let Placement {
            to_plate, plate, ..
        } = &placement;
        Ok(Finished {
            points: join(&self.views, to_plate, rectifier),
            markers: self.markers().iter().map(|m| plate.from_map * m).collect(),
            tracked: placement.tracked(),
            plate: placement.plate,
            has_many_lines: self.views.iter().any(|view| view.has_many_lines),
        })
    }

    /// Where every frame was, seen from the plate.
    pub fn placement(&self) -> Result<Placement, ScanError> {
        let map = self.map.as_ref().ok_or(ScanError::NoMarkers)?;
        // As in the map, which starts with the first view it knows.
        let mut last = Isometry3::identity();
        let place = |view: &View| {
            let pose = find_pose(&view.markers, map.markers(), &last)?;
            last = pose.motion;
            Some(pose)
        };
        let poses: Vec<_> = self.views.iter().map(place).collect();
        let first = poses
            .iter()
            .flatten()
            .next()
            .ok_or(ScanError::NeverTracked)?;
        let scanner = Point3::from(first.motion.translation.vector);
        let plate = Plate::new(map.markers(), &scanner).ok_or(ScanError::NoPlate)?;
        let to_plate = |pose: &Option<Pose>| Some(plate.from_map * pose.as_ref()?.motion);
        let error = |pose: &Option<Pose>| Some(pose.as_ref()?.error);
        Ok(Placement {
            to_plate: poses.iter().map(to_plate).collect(),
            marker_errors: poses.iter().map(error).collect(),
            plate,
        })
    }
}

pub struct Placement {
    /// Moves points of each frame to the plate. `None` where tracking was lost.
    pub to_plate: Vec<Option<Isometry3<f64>>>,
    /// Typical distance between the markers of a frame and all markers
    /// together, in millimetres.
    pub marker_errors: Vec<Option<f64>>,
    pub plate: Plate,
}

impl Placement {
    pub fn tracked(&self) -> usize {
        self.to_plate.iter().flatten().count()
    }
}

/// A laser point, moved to the plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedPoint {
    pub position: Point3<f64>,
    /// How far away the scanner was, in millimetres.
    pub distance: f32,
    /// Direction to the scanner, of length one.
    pub to_scanner: Vector3<f32>,
    pub frame: u32,
}

pub struct Finished {
    pub points: Vec<PlacedPoint>,
    /// Every marker found, moved to the plate.
    pub markers: Vec<Point3<f64>>,
    pub plate: Plate,
    /// How many frames have a known position.
    pub tracked: usize,
    /// Whether any frame has.
    has_many_lines: bool,
}

impl Finished {
    /// The points that belong to the object.
    pub fn object(&self, settings: &ScanSettings) -> Vec<CloudPoint> {
        let mut thinner = Thinner::default();
        let points = self.points.iter().map(|p| (p, &p.position));
        points
            .filter(|(_, p)| settings.keeps(&self.plate, p))
            .filter(|(_, p)| !self.has_many_lines || thinner.is_new(p))
            .map(|(p, position)| CloudPoint {
                position: position.cast(),
                frame: p.frame,
                distance: p.distance,
                to_scanner: p.to_scanner,
            })
            .collect()
    }
}

/// Moves every laser point to its place on the plate. Frames without a known
/// position are left out.
fn join(
    views: &[View],
    motions: &[Option<Isometry3<f64>>],
    rectifier: &Rectifier,
) -> Vec<PlacedPoint> {
    let mut points = Vec::new();
    for (frame, (view, motion)) in (0..).zip(views.iter().zip(motions)) {
        let Some(to_plate) = motion else {
            continue;
        };
        points.extend(view.laser.iter().map(|point| PlacedPoint {
            position: to_plate * point,
            distance: rectifier.distance(point) as f32,
            to_scanner: (to_plate * -point.coords.normalize()).cast(),
            frame,
        }));
    }
    points
}
