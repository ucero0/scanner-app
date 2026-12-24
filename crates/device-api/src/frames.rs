//! Frames in a form that no longer depends on the scanner model.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
#[error("a frame should have {expected} bytes, but this one has {actual}")]
pub struct FrameSizeError {
    pub expected: usize,
    pub actual: usize,
}

impl FrameSizeError {
    /// Returns the data if it has the expected length.
    pub fn check(data: &[u8], expected: usize) -> Result<&[u8], Self> {
        let actual = data.len();
        (actual == expected)
            .then_some(data)
            .ok_or(Self { expected, actual })
    }
}

/// The images of both infrared cameras at one moment.
#[derive(Debug, Clone, Copy)]
pub struct StereoFrame<'a> {
    /// Grey levels, row by row.
    pub left: &'a [u8],
    pub right: &'a [u8],
    pub width: usize,
    /// Data that the scanner writes over the first pixels of the left image.
    /// Empty if it doesn't.
    pub header: &'a [u8],
    /// With cross lines, 0 or 1 for the lines that this frame shows.
    pub direction: u8,
    /// The scanner's own clock.
    pub timestamp_ms: u32,
    /// Counts every frame the scanner takes, also ones it never delivers.
    pub counter: u32,
}

impl StereoFrame<'_> {
    pub fn height(&self) -> usize {
        self.left.len() / self.width
    }
}

/// A depth image that the scanner calculated, with the infrared images it
/// comes from.
#[derive(Debug, Clone)]
pub struct DepthFrame<'a> {
    pub width: usize,
    /// In steps of `step_mm`, row by row. 0 means unknown.
    pub depth: Vec<u16>,
    pub step_mm: f64,
    /// Left and right image to find markers in. Both are rectified.
    pub marker_images: [&'a [u8]; 2],
    /// Every infrared image with its name, for a closer look.
    pub infrared: Vec<(&'static str, &'a [u8])>,
    pub header: &'a [u8],
}

impl DepthFrame<'_> {
    pub fn height(&self) -> usize {
        self.depth.len() / self.width
    }
}

/// A picture of the colour camera.
#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    pub width: usize,
    /// Red, green and blue, row by row.
    pub pixels: Vec<[u8; 3]>,
}

impl Photo {
    pub fn height(&self) -> usize {
        self.pixels.len() / self.width
    }
}
