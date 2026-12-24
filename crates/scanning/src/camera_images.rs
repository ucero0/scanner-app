//! What the two cameras see, with the lines and markers found in each image
//! (story U-02).

use device_api::StereoFrame;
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
    pub fn new(frame: &StereoFrame, settings: &LineSettings) -> Result<Self, ScanError> {
        let (mut left, mut right) = (frame.left.to_vec(), frame.right.to_vec());
        let width = frame.width;
        let dots = [
            dots(&left, width, DotKind::Bright)?,
            dots(&right, width, DotKind::Bright)?,
        ];
        erase_dots(&mut left, width, &dots[0]);
        erase_dots(&mut right, width, &dots[1]);
        let without_dots = StereoFrame {
            left: &left,
            right: &right,
            ..*frame
        };
        let strokes = laser_strokes(&without_dots, settings)?;
        Ok(Self {
            dots,
            strokes,
            direction: frame.direction,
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

/// One camera's picture.
#[derive(Debug, Clone)]
pub struct CameraImage {
    /// Grey levels of a smaller picture, row by row.
    pub pixels: Vec<u8>,
    /// Width and height of the smaller picture.
    pub size: [usize; 2],
    /// Width and height of the full image, to which the lines and markers
    /// belong.
    pub full_size: [usize; 2],
    pub lines: Vec<Stroke>,
    pub markers: Vec<Dot>,
}

#[derive(Debug, Clone)]
pub struct CameraImages {
    pub left: CameraImage,
    pub right: CameraImage,
}

impl CameraImages {
    pub(crate) fn new(frame: &StereoFrame, found: Detections) -> Self {
        let full_size = [frame.width, frame.height()];
        let [left_dots, right_dots] = found.dots;
        let [left_lines, right_lines] = found.strokes;
        let image = |pixels, lines, markers| CameraImage {
            pixels: shrink(pixels, frame.width),
            size: full_size.map(|length| length / SHRINK),
            full_size,
            lines,
            markers,
        };
        Self {
            left: image(frame.left, left_lines, left_dots),
            right: image(frame.right, right_lines, right_dots),
        }
    }
}

/// Averages blocks of pixels, so that thin lines don't disappear.
fn shrink(pixels: &[u8], width: usize) -> Vec<u8> {
    let mut small = Vec::with_capacity(pixels.len() / (SHRINK * SHRINK));
    for rows in pixels.chunks_exact(width * SHRINK) {
        let (upper, lower) = rows.split_at(width);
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

    use device::default_model;
    use device_api::other_scanner::{self, OtherScanner};
    use device_api::{Model, RawFrame};

    use super::*;

    type Place = (usize, usize);

    /// A marker and an upright laser line, at a different place in each image.
    fn picture([width, height]: [usize; 2], marker: Place, line: usize) -> Vec<u8> {
        let pixel = |i: usize| {
            let (x, y) = (i % width, i / width);
            let is_marker = x.abs_diff(marker.0).pow(2) + y.abs_diff(marker.1).pow(2) <= 81;
            if is_marker || x.abs_diff(line) <= 2 {
                200
            } else {
                20
            }
        };
        (0..width * height).map(pixel).collect()
    }

    /// `join` puts the left and the right image together as the scanner does.
    fn check(
        model: Model,
        size: [usize; 2],
        join: fn(Vec<u8>, Vec<u8>) -> Vec<u8>,
        markers: [Place; 2],
        lines: [usize; 2],
    ) {
        let raw = RawFrame {
            number: 0,
            time: Duration::ZERO,
            data: join(
                picture(size, markers[0], lines[0]),
                picture(size, markers[1], lines[1]),
            ),
        };
        let frame = model.stereo_frame(&raw).unwrap();
        let found = Detections::new(&frame, &LineSettings::default()).unwrap();
        let images = CameraImages::new(&frame, found);
        for (image, (marker, line)) in [images.left, images.right]
            .iter()
            .zip(markers.into_iter().zip(lines))
        {
            assert_eq!(image.markers.len(), 1);
            let center = image.markers[0].center;
            assert!((center.x - marker.0 as f64).abs() < 0.1, "{center}");
            assert!((center.y - marker.1 as f64).abs() < 0.1, "{center}");
            assert_eq!(image.lines.len(), 1, "the marker is not a line");
            assert!(image.lines[0].len() > size[1] - 5);
            assert!(
                image.lines[0]
                    .iter()
                    .all(|p| (p.x - line as f64).abs() < 0.1)
            );

            // The smaller picture shows them at the same places.
            assert_eq!(image.full_size, size);
            let [width, height] = image.size;
            assert_eq!(image.pixels.len(), width * height);
            let at = |x: usize, y: usize| image.pixels[y / SHRINK * width + x / SHRINK];
            assert_eq!(at(marker.0, marker.1), 200);
            assert_eq!(at(line, size[1] - 100), 200);
            assert_eq!(at(line + 40, size[1] - 100), 20);
        }
    }

    #[test]
    fn each_image_shows_its_own_line_and_marker() {
        let left_first = |left, right| [left, right].concat();
        let markers = [(400, 300), (240, 310)];
        check(
            default_model(),
            [1600, 1200],
            left_first,
            markers,
            [1000, 840],
        );
    }

    #[test]
    fn a_scanner_with_other_images_works_too() {
        let markers = [(200, 100), (140, 110)];
        let size = other_scanner::SIZE;
        check(
            &OtherScanner,
            size,
            other_scanner::join,
            markers,
            [400, 300],
        );
    }
}
