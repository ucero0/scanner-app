//! Full-field HD shots with a photo each, one by one or joined to one coloured
//! cloud (stories H-02 and H-03).

use calibration::{ColorCalibration, Rectifier, StereoCalibration};
use device::{ColorFrame, DepthFrame, DepthSize, InfraredImage, RawFrame, ReadableFile};
use fusion::ColoredPoint;
use nalgebra::Point3;
use rayon::prelude::*;
use recon::DotKind;
use tracking::{MarkerSettings, Plate, locate_markers};

use crate::blending::Blender;
use crate::cloud::{Placement, Scan, View};
use crate::coloring::{Colored, color_points};
use crate::depth_edges::remove_steep_parts;
use crate::{ScanError, dots};

/// The infrared cameras and the colour camera.
pub struct DepthCalibration {
    stereo: StereoCalibration,
    color: ColorCalibration,
    /// For the infrared images in a depth frame.
    rectifier: Rectifier,
}

impl DepthCalibration {
    pub const FILES: [ReadableFile; 4] = [
        ReadableFile::StereoCalibration,
        ReadableFile::ColorCamera,
        ReadableFile::ColorDistortion,
        ReadableFile::ColorPosition,
    ];

    /// The contents of [`Self::FILES`], in that order.
    pub fn from_files(files: &[Vec<u8>; 4]) -> Result<Self, ScanError> {
        let [stereo, camera, distortion, position] = files;
        let text = str::from_utf8(stereo).map_err(|_| ScanError::CalibrationNotText)?;
        let stereo = StereoCalibration::from_yaml(text)?;
        Ok(Self {
            color: ColorCalibration::from_files(camera, distortion, position)?,
            rectifier: Rectifier::for_rectified_images(&stereo)?,
            stereo,
        })
    }

    pub fn check_serial(&self, serial: &str) -> Result<(), ScanError> {
        Ok(self.stereo.check_serial(serial)?)
    }

    /// The points of a 1600x1200 shot, seen from the rectified left camera, with
    /// the colours of a photo taken from the same place.
    pub fn color_shot(&self, shot: &RawFrame, photo: &RawFrame) -> Result<Colored, ScanError> {
        let depth = DepthFrame::new(shot, DepthSize::Full)?.depth();
        let depth: Vec<_> = depth
            .iter()
            .map(|&steps| f64::from(steps) * DepthFrame::STEP_MM)
            .collect();
        let width = DepthSize::Full.width();
        let projection = &self.stereo.rectified_left;
        Ok(color_points(
            remove_steep_parts(&depth, width, projection[(0, 0)]),
            width,
            projection,
            &self.color,
            &ColorFrame::new(photo)?.to_rgb(),
        ))
    }

    fn markers(
        &self,
        shot: &RawFrame,
        settings: &MarkerSettings,
    ) -> Result<Vec<Point3<f64>>, ScanError> {
        let frame = DepthFrame::new(shot, DepthSize::Full)?;
        let find = |image| dots(frame.infrared(image), DotKind::Bright);
        let left = find(InfraredImage::OriginalLeft)?;
        let right = find(InfraredImage::OriginalRight)?;
        let markers = locate_markers(&left, &right, &self.rectifier, settings);
        Ok(markers.iter().map(|m| m.position).collect())
    }
}

/// One stop of the turntable.
pub struct Stop {
    pub shot: RawFrame,
    pub photo: RawFrame,
}

pub struct JoinedShots {
    pub points: Vec<ColoredPoint>,
    pub placement: Placement,
    /// Typical distance between the markers of each stop and all markers
    /// together, in millimetres. `None` where the stop has no known position.
    pub marker_errors: Vec<Option<f64>>,
    pub markers: usize,
}

/// Joins the stops by the markers on the plate. Points lower than `above`
/// millimetres over the plate are left out.
pub fn join_shots(
    stops: &[Stop],
    calibration: &DepthCalibration,
    markers: &MarkerSettings,
    above: f64,
) -> Result<JoinedShots, ScanError> {
    let look = |stop: &Stop| calibration.markers(&stop.shot, markers);
    let seen: Vec<_> = stops.par_iter().map(look).collect::<Result<_, _>>()?;
    let mut scan = Scan::default();
    let mut marker_errors = Vec::new();
    for markers in seen {
        let laser = Vec::new();
        let pose = scan.add(View { markers, laser });
        marker_errors.push(pose.map(|pose| pose.error));
    }
    let placement = scan.placement()?;

    let is_object = |plate: &Plate, p: &Point3<f64>| plate.covers(p) && p.z >= above;
    let place = |(stop, to_plate): (&Stop, &Option<_>)| {
        let Some(to_plate) = to_plate else {
            return Ok(Vec::new());
        };
        let colored = calibration.color_shot(&stop.shot, &stop.photo)?;
        let points = colored.points.iter();
        let points = points.map(|p| (to_plate * p.position.cast::<f64>(), p.color));
        Ok(points
            .filter(|(p, _)| is_object(&placement.plate, p))
            .collect())
    };
    let stops = stops.par_iter().zip(&placement.to_plate);
    let placed: Vec<Vec<_>> = stops.map(place).collect::<Result<_, ScanError>>()?;
    let mut blender = Blender::default();
    for (position, color) in placed.iter().flatten() {
        blender.add(position, *color);
    }
    Ok(JoinedShots {
        points: blender.finish(),
        markers: scan.markers().len(),
        placement,
        marker_errors,
    })
}
