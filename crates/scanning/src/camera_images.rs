//! What the two cameras see, with the lines and markers found in each image
//! (story U-02).

use device::{RawFrame, STEREO_HEIGHT, STEREO_WIDTH, StereoFrame};
use recon::{Dot, DotKind, LineSettings, Stroke, erase_dots};
use tracking::locate_markers;

use crate::cloud::{ScanSettings, View};
use crate::images::{dots, laser_strokes, match_strokes};
use crate::{Rectifier, ScanError};

/// Shown images have half the width and height, which is enough for a window.
const SHRINK: usize = 2;
/// Many lines on a large surface give four times as many. All frames stay in
/// memory, and the next ones show the same places again.
const MOST_POINTS: usize = 4_000;

/// Lines and markers in the left and the right image, before matching.
pub(crate) struct Detections {
    dots: [Vec<Dot>; 2],
    strokes: [Vec<Stroke>; 2],
    /// Tells which lines of the pattern the frame shows.
    direction: u8,
}

impl Detections {
    pub fn new(raw: &RawFrame, settings: &LineSettings) -> Result<Self, ScanError> {
        let frame = StereoFrame::new(raw)?;
        let (mut left, mut right) = (frame.left().to_vec(), frame.right().to_vec());
        let dots = [
            dots(&left, DotKind::Bright)?,
            dots(&right, DotKind::Bright)?,
        ];
        erase_dots(&mut left, STEREO_WIDTH, &dots[0]);
        erase_dots(&mut right, STEREO_WIDTH, &dots[1]);
        let strokes = laser_strokes(&left, &right, settings)?;
        Ok(Self {
            dots,
            strokes,
            direction: frame.direction(),
        })
    }

    /// Whether an image shows an unbroken line of at least this many rows.
    pub fn has_line(&self, rows: usize) -> bool {
        self.strokes.iter().flatten().any(|line| line.len() >= rows)
    }

    /// Matches both images to get places in 3D.
    pub fn view(&self, rectifier: &Rectifier, settings: &ScanSettings) -> View {
        let [left, right] = &self.dots;
        let markers = locate_markers(left, right, rectifier, &settings.markers);
        let lines = settings.lines.in_frame(self.direction);
        let mut laser = match_strokes(&self.strokes, rectifier, lines, &settings.laser).points;
        if lines.is_some() {
            let step = laser.len().div_ceil(MOST_POINTS).max(1);
            laser = laser.into_iter().step_by(step).collect();
        }
        View {
            markers: markers.iter().map(|m| m.position).collect(),
            laser,
        }
    }
}

/// One camera's picture. Lines and markers are in pixels of the full image,
/// which has `STEREO_WIDTH` x `STEREO_HEIGHT` pixels.
#[derive(Debug, Clone)]
pub struct CameraImage {
    /// Grey levels of the smaller picture, row by row.
    pub pixels: Vec<u8>,
    pub lines: Vec<Stroke>,
    pub markers: Vec<Dot>,
}

impl CameraImage {
    /// Width and height of the smaller picture.
    pub const SIZE: [usize; 2] = [STEREO_WIDTH / SHRINK, STEREO_HEIGHT / SHRINK];
}

#[derive(Debug, Clone)]
pub struct CameraImages {
    pub left: CameraImage,
    pub right: CameraImage,
}

impl CameraImages {
    pub(crate) fn new(raw: &RawFrame, found: Detections) -> Result<Self, ScanError> {
        let frame = StereoFrame::new(raw)?;
        let [left_dots, right_dots] = found.dots;
        let [left_lines, right_lines] = found.strokes;
        let image = |pixels, lines, markers| CameraImage {
            pixels: shrink(pixels),
            lines,
            markers,
        };
        Ok(Self {
            left: image(frame.left(), left_lines, left_dots),
            right: image(frame.right(), right_lines, right_dots),
        })
    }
}

/// Averages blocks of pixels, so that thin lines don't disappear.
fn shrink(pixels: &[u8]) -> Vec<u8> {
    let mut small = Vec::with_capacity(pixels.len() / (SHRINK * SHRINK));
    for rows in pixels.as_chunks::<{ STEREO_WIDTH * SHRINK }>().0 {
        let (upper, lower) = rows.split_at(STEREO_WIDTH);
        let blocks = upper
            .as_chunks::<SHRINK>()
            .0
            .iter()
            .zip(lower.as_chunks::<SHRINK>().0);
        small.extend(blocks.map(|(a, b)| {
            let sum: u32 = a.iter().chain(b).map(|&p| u32::from(p)).sum();
            (sum / (SHRINK * SHRINK) as u32) as u8
        }));
    }
    small
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A marker and an upright laser line, at different places in each image.
    fn frame(marker: [(usize, usize); 2], line: [usize; 2]) -> RawFrame {
        let mut data = Vec::new();
        for ((marker_x, marker_y), line) in marker.into_iter().zip(line) {
            data.extend((0..STEREO_WIDTH * STEREO_HEIGHT).map(|i| {
                let (x, y) = (i % STEREO_WIDTH, i / STEREO_WIDTH);
                let is_marker = x.abs_diff(marker_x).pow(2) + y.abs_diff(marker_y).pow(2) <= 81;
                if is_marker || x.abs_diff(line) <= 2 {
                    200
                } else {
                    20
                }
            }));
        }
        RawFrame {
            number: 0,
            time: Duration::ZERO,
            data,
        }
    }

    #[test]
    fn each_image_shows_its_own_line_and_marker() {
        let (markers, lines) = ([(400, 300), (240, 310)], [1000, 840]);
        let raw = frame(markers, lines);
        let images = CameraImages::new(
            &raw,
            Detections::new(&raw, &LineSettings::default()).unwrap(),
        )
        .unwrap();
        for (image, (marker, line)) in [images.left, images.right]
            .iter()
            .zip(markers.into_iter().zip(lines))
        {
            assert_eq!(image.markers.len(), 1);
            let center = image.markers[0].center;
            assert!((center.x - marker.0 as f64).abs() < 0.1, "{center}");
            assert!((center.y - marker.1 as f64).abs() < 0.1, "{center}");
            assert_eq!(image.lines.len(), 1, "the marker is not a line");
            assert!(image.lines[0].len() > STEREO_HEIGHT - 5);
            assert!(
                image.lines[0]
                    .iter()
                    .all(|p| (p.x - line as f64).abs() < 0.1)
            );

            // The smaller picture shows them at the same places.
            let [width, height] = CameraImage::SIZE;
            assert_eq!(image.pixels.len(), width * height);
            let at = |x: usize, y: usize| image.pixels[y / SHRINK * width + x / SHRINK];
            assert_eq!(at(marker.0, marker.1), 200);
            assert_eq!(at(line, 900), 200);
            assert_eq!(at(line + 40, 900), 20);
        }
    }
}
