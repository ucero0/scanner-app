//! From camera images to dots and laser points.

use std::fs;
use std::path::Path;

use calibration::{LaserLine, Rectifier};
use device_api::{CalibrationFiles, CalibrationPart, Model, StereoFrame};
use recon::{
    Dot, DotKind, GrayImage, LineSettings, PlaneFit, Profile, ProfileSettings, Stroke,
    build_many_lines, build_profile, find_dots, find_strokes,
};
use recording::SessionReader;

use crate::ScanError;
use crate::lines::line_settings;

/// `files` must have [`CalibrationPart::Stereo`].
pub fn load_rectifier(model: Model, files: &CalibrationFiles) -> Result<Rectifier, ScanError> {
    Ok(Rectifier::new(&model.stereo_calibration(files)?)?)
}

/// For the frames of a recording.
pub fn recorded_rectifier(reader: &SessionReader) -> Result<Rectifier, ScanError> {
    let files = reader.calibration(&[CalibrationPart::Stereo])?;
    load_rectifier(reader.model(), &files)
}

pub fn dots(pixels: &[u8], width: usize, kind: DotKind) -> Result<Vec<Dot>, ScanError> {
    Ok(find_dots(image(pixels, width)?, kind))
}

pub fn laser_profile(
    frame: &StereoFrame,
    rectifier: &Rectifier,
    lines: Option<&[LaserLine]>,
    settings: &ProfileSettings,
) -> Result<Profile, ScanError> {
    let strokes = laser_strokes(frame, &line_settings(lines.is_some()))?;
    Ok(match_strokes(&strokes, rectifier, lines, settings))
}

/// `lines` are the lines of a pattern with many, or `None` for a single one.
pub(crate) fn match_strokes(
    [left, right]: &[Vec<Stroke>; 2],
    rectifier: &Rectifier,
    lines: Option<&[LaserLine]>,
    settings: &ProfileSettings,
) -> Profile {
    match lines {
        Some(lines) => build_many_lines(left, right, rectifier, lines, settings),
        None => build_profile(left, right, rectifier, settings),
    }
}

/// Pieces of laser line in the left and the right image.
pub(crate) fn laser_strokes(
    frame: &StereoFrame,
    settings: &LineSettings,
) -> Result<[Vec<Stroke>; 2], ScanError> {
    let mut left = frame.left.to_vec();
    left[..frame.header.len()].fill(0);
    Ok([
        find_strokes(image(&left, frame.width)?, settings),
        find_strokes(image(frame.right, frame.width)?, settings),
    ])
}

/// Where the laser shines, measured on the board images.
pub fn laser_sheet(
    folder: &Path,
    model: Model,
    rectifier: &Rectifier,
) -> Result<PlaneFit, ScanError> {
    let profiles = board_profiles(folder, model, rectifier)?;
    let points: Vec<_> = profiles.into_iter().flat_map(|p| p.points).collect();
    PlaneFit::new(&points).ok_or(ScanError::NoLaserSheet)
}

/// One profile per board position: LaserDataL0.bin with LaserDataR0.bin, etc.
pub fn board_profiles(
    folder: &Path,
    model: Model,
    rectifier: &Rectifier,
) -> Result<Vec<Profile>, ScanError> {
    let path = |side, index| folder.join(format!("LaserData{side}{index}.bin"));
    let read = |side, index| {
        let path = path(side, index);
        fs::read(&path).map_err(|source| ScanError::File { path, source })
    };
    (0..)
        .take_while(|&i| path('L', i).exists())
        .map(|i| {
            let (left, right) = (read('L', i)?, read('R', i)?);
            let frame = model.stereo_images(&left, &right)?;
            laser_profile(&frame, rectifier, None, &ProfileSettings::default())
        })
        .collect()
}

fn image(pixels: &[u8], width: usize) -> Result<GrayImage<'_>, ScanError> {
    GrayImage::new(pixels, width).ok_or(ScanError::ImageSize)
}
