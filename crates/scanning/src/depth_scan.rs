//! Full-field HD shots with a photo each, one by one or joined to one coloured
//! cloud (stories H-02 and H-03).

use calibration::{ColorCalibration, Rectifier, StereoCalibration};
use device_api::{
    CalibrationFiles, CalibrationPart, DepthFrame, DepthSize, FullField, Model, Photo, RawFrame,
    Scanners, WorkingDistance,
};
use fusion::ColoredPoint;
use nalgebra::{Isometry3, Point3, Vector3};
use rayon::prelude::*;
use recon::{Dot, DotKind};
use recording::Stop;
use tracking::{MarkerSettings, Plate, locate_markers};

use crate::blending::Blender;
use crate::cloud::{Placement, Scan, View};
use crate::coloring::{Colored, color_points};
use crate::depth_edges::remove_steep_parts;
use crate::source::let_scanner_rest;
use crate::{ScanError, dots};

/// The infrared cameras and the colour camera.
pub struct DepthCalibration {
    full_field: &'static dyn FullField,
    working_distance: WorkingDistance,
    stereo: StereoCalibration,
    color: ColorCalibration,
    /// For the infrared images in a depth frame.
    rectifier: Rectifier,
}

impl DepthCalibration {
    /// The parts that `new` needs.
    pub const PARTS: [CalibrationPart; 2] = [CalibrationPart::Stereo, CalibrationPart::Color];

    pub fn new(model: Model, files: &CalibrationFiles) -> Result<Self, ScanError> {
        let full_field = full_field(model)?;
        let stereo = model.stereo_calibration(files)?;
        Ok(Self {
            full_field,
            working_distance: model.working_distance(),
            color: full_field.color_calibration(files)?,
            rectifier: Rectifier::for_rectified_images(&stereo)?,
            stereo,
        })
    }

    /// From the connected scanner, checked to belong to it. Changes nothing on
    /// the scanner.
    pub fn read(
        scanners: &dyn Scanners,
        model: Model,
    ) -> Result<(Self, CalibrationFiles), ScanError> {
        full_field(model)?;
        let_scanner_rest();
        let scanner = scanners.connect_to(model)?;
        let files = scanner.read_calibration(&Self::PARTS)?;
        let calibration = Self::new(model, &files)?;
        calibration.stereo.check_serial(scanner.serial())?;
        Ok((calibration, files))
    }

    pub(crate) fn working_distance(&self) -> &WorkingDistance {
        &self.working_distance
    }

    pub(crate) fn color(&self) -> &ColorCalibration {
        &self.color
    }

    pub(crate) fn photo(&self, raw: &RawFrame) -> Result<Photo, ScanError> {
        Ok(self.full_field.photo(raw)?)
    }

    /// The points of a [`DepthSize::Full`] shot, seen from the rectified left
    /// camera, with the colours of a photo taken from the same place.
    pub fn color_shot(&self, shot: &RawFrame, photo: &RawFrame) -> Result<Colored, ScanError> {
        let frame = self.depth_frame(shot)?;
        let depth: Vec<_> = frame
            .depth
            .iter()
            .map(|&steps| f64::from(steps) * frame.step_mm)
            .collect();
        let projection = &self.stereo.rectified_left;
        Ok(color_points(
            remove_steep_parts(&depth, frame.width, projection[(0, 0)]),
            frame.width,
            projection,
            &self.color,
            &self.photo(photo)?.pixels,
        ))
    }

    fn markers(
        &self,
        shot: &RawFrame,
        settings: &MarkerSettings,
    ) -> Result<Vec<Point3<f64>>, ScanError> {
        let dots = Self::dots(&self.depth_frame(shot)?)?;
        Ok(self.locate(&dots, settings))
    }

    pub(crate) fn depth_frame<'a>(&self, shot: &'a RawFrame) -> Result<DepthFrame<'a>, ScanError> {
        Ok(self.full_field.depth_frame(DepthSize::Full, shot)?)
    }

    /// The markers in the left and the right image.
    pub(crate) fn dots(frame: &DepthFrame) -> Result<[Vec<Dot>; 2], ScanError> {
        let find = |image| dots(image, frame.width, DotKind::BrightWithoutLaser);
        let [left, right] = frame.marker_images;
        Ok([find(left)?, find(right)?])
    }

    /// The markers that both images show, seen from the scanner.
    /// See [`Rectifier::scanner`].
    pub(crate) fn scanner(&self) -> Isometry3<f64> {
        self.rectifier.scanner()
    }

    pub(crate) fn locate(
        &self,
        [left, right]: &[Vec<Dot>; 2],
        settings: &MarkerSettings,
    ) -> Vec<Point3<f64>> {
        let markers = locate_markers(left, right, &self.rectifier, settings);
        markers.iter().map(|m| m.position).collect()
    }
}

/// Fails if this scanner can't take depth images.
pub fn full_field(model: Model) -> Result<&'static dyn FullField, ScanError> {
    model
        .full_field()
        .ok_or(ScanError::NoFullField(model.name()))
}

pub struct JoinedShots {
    pub points: Vec<ColoredPoint>,
    pub placement: Placement,
    /// Every marker found, moved to the plate.
    pub markers: Vec<Point3<f64>>,
}

/// Finds the markers of every stop and their common map.
pub(crate) fn place_shots(
    stops: &[Stop],
    calibration: &DepthCalibration,
    markers: &MarkerSettings,
) -> Result<Scan, ScanError> {
    let look = |stop: &Stop| {
        Ok(View {
            markers: calibration.markers(&stop.shot, markers)?,
            ..View::default()
        })
    };
    let views = stops.par_iter().map(look);
    Ok(Scan::of_shots(views.collect::<Result<_, ScanError>>()?))
}

/// A point on the plate, its colour and its direction to the scanner.
pub(crate) type PlacedColor = (Point3<f64>, [u8; 3], Vector3<f32>);

/// Moves the points of one shot, and keeps those of the object.
pub(crate) fn place_on_plate(
    points: &[ColoredPoint],
    to_plate: &Isometry3<f64>,
    plate: &Plate,
    above: f64,
) -> Vec<PlacedColor> {
    let turn = to_plate.rotation.cast::<f32>();
    let points = points.iter().map(|p| {
        let position = to_plate * p.position.cast::<f64>();
        (position, p.color, turn * p.to_scanner)
    });
    points
        .filter(|(p, ..)| plate.covers(p) && p.z >= above)
        .collect()
}

pub(crate) fn blend(shots: &[Vec<PlacedColor>]) -> Vec<ColoredPoint> {
    let mut blender = Blender::default();
    for (position, color, to_scanner) in shots.iter().flatten() {
        blender.add(position, *color, to_scanner);
    }
    blender.finish()
}

/// Joins the stops by the markers on the plate. Points lower than `above`
/// millimetres over the plate are left out.
pub fn join_shots(
    stops: &[Stop],
    calibration: &DepthCalibration,
    markers: &MarkerSettings,
    above: f64,
) -> Result<JoinedShots, ScanError> {
    let scan = place_shots(stops, calibration, markers)?;
    let placement = scan.placement()?;

    let place = |(stop, to_plate): (&Stop, &Option<Isometry3<f64>>)| {
        let Some(to_plate) = to_plate else {
            return Ok(Vec::new());
        };
        let colored = calibration.color_shot(&stop.shot, &stop.photo)?;
        let points = &colored.points;
        Ok(place_on_plate(points, to_plate, &placement.plate, above))
    };
    let stops = stops.par_iter().zip(&placement.to_plate);
    let placed: Vec<Vec<_>> = stops.map(place).collect::<Result<_, ScanError>>()?;
    Ok(JoinedShots {
        points: blend(&placed),
        markers: scan
            .markers()
            .iter()
            .map(|m| placement.plate.from_map * m)
            .collect(),
        placement,
    })
}
