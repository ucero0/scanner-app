//! From camera images to dots and laser points.

use std::fs;
use std::path::Path;

use calibration::{LaserLine, Rectifier, StereoCalibration};
use device::STEREO_WIDTH;
use recon::{
    Dot, DotKind, GrayImage, LineSettings, PlaneFit, Profile, ProfileSettings, Stroke,
    build_many_lines, build_profile, find_dots, find_strokes,
};

use crate::ScanError;
use crate::lines::line_settings;

/// The scanner writes data over the first pixels of the left image.
const HEADER_PIXELS: usize = 100;

pub fn load_rectifier(file: &[u8]) -> Result<Rectifier, ScanError> {
    let text = str::from_utf8(file).map_err(|_| ScanError::CalibrationNotText)?;
    Ok(Rectifier::new(&StereoCalibration::from_yaml(text)?)?)
}

pub fn dots(pixels: &[u8], kind: DotKind) -> Result<Vec<Dot>, ScanError> {
    Ok(find_dots(image(pixels)?, kind))
}

pub fn laser_profile(
    left: &[u8],
    right: &[u8],
    rectifier: &Rectifier,
    lines: Option<&[LaserLine]>,
    settings: &ProfileSettings,
) -> Result<Profile, ScanError> {
    let strokes = laser_strokes(left, right, &line_settings(lines.is_some()))?;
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
    left: &[u8],
    right: &[u8],
    settings: &LineSettings,
) -> Result<[Vec<Stroke>; 2], ScanError> {
    let mut left = left.to_vec();
    left.iter_mut().take(HEADER_PIXELS).for_each(|p| *p = 0);
    Ok([
        find_strokes(image(&left)?, settings),
        find_strokes(image(right)?, settings),
    ])
}

/// Where the laser shines, measured on the board images.
pub fn laser_sheet(folder: &Path, rectifier: &Rectifier) -> Result<PlaneFit, ScanError> {
    let profiles = board_profiles(folder, rectifier)?;
    let points: Vec<_> = profiles.into_iter().flat_map(|p| p.points).collect();
    PlaneFit::new(&points).ok_or(ScanError::NoLaserSheet)
}

/// One profile per board position: LaserDataL0.bin with LaserDataR0.bin, etc.
pub fn board_profiles(folder: &Path, rectifier: &Rectifier) -> Result<Vec<Profile>, ScanError> {
    let path = |side, index| folder.join(format!("LaserData{side}{index}.bin"));
    let read = |side, index| {
        let path = path(side, index);
        fs::read(&path).map_err(|source| ScanError::File { path, source })
    };
    (0..)
        .take_while(|&i| path('L', i).exists())
        .map(|i| {
            let (left, right) = (read('L', i)?, read('R', i)?);
            laser_profile(&left, &right, rectifier, None, &ProfileSettings::default())
        })
        .collect()
}

fn image(pixels: &[u8]) -> Result<GrayImage<'_>, ScanError> {
    GrayImage::new(pixels, STEREO_WIDTH).ok_or(ScanError::ImageSize)
}
