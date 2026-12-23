//! Layout of a Full-field HD frame (stories H-01 and H-02).
//!
//! The scanner calculates the depth itself. The layout comes from reading the
//! SDK's code (its format `0x109`). Real frames confirmed it on 2026-12-23.
//! Windows calls the format Y16 1600x3600 (or 800x1800 for the small size), but the bytes are five images:
//!
//! 1. depth, 16 bits per pixel, little-endian
//! 2. left and right infrared image, 8 bits per pixel
//! 3. left and right infrared image again, with other light, which the SDK
//!    calls "original"
//!
//! Unlike in a stereo frame, all infrared images are already rectified.
//!
//! The first 100 bytes are data, as in a stereo frame, and hide 50 depth pixels.

use crate::stereo_frame::HEADER_BYTES;
use crate::{FrameSizeError, RawFrame, STEREO_HEIGHT, STEREO_WIDTH, VideoFormat};

const HEADER_PIXELS: usize = HEADER_BYTES / 2;

/// The sizes in which the scanner offers depth frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthSize {
    /// 1600x1200 pixels.
    Full,
    /// 800x600 pixels, which Revo Scan uses for continuous video.
    Small,
}

impl DepthSize {
    pub fn width(self) -> usize {
        match self {
            Self::Full => STEREO_WIDTH,
            Self::Small => STEREO_WIDTH / 2,
        }
    }

    pub fn height(self) -> usize {
        match self {
            Self::Full => STEREO_HEIGHT,
            Self::Small => STEREO_HEIGHT / 2,
        }
    }

    fn pixels(self) -> usize {
        self.width() * self.height()
    }

    /// Whether this video format carries depth frames of this size.
    pub fn is_format(self, format: &VideoFormat) -> bool {
        format.encoding == "Y16"
            && format.width as usize == self.width()
            && format.height as usize == 3 * self.height()
    }
}

/// One of the infrared images in a depth frame, named as in the SDK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfraredImage {
    Left,
    Right,
    OriginalLeft,
    OriginalRight,
}

impl InfraredImage {
    pub const ALL: [Self; 4] = [
        Self::Left,
        Self::Right,
        Self::OriginalLeft,
        Self::OriginalRight,
    ];

    /// Where the image starts, in images of 8 bits per pixel.
    fn place(self) -> usize {
        match self {
            Self::Left => 2,
            Self::Right => 3,
            Self::OriginalLeft => 4,
            Self::OriginalRight => 5,
        }
    }
}

/// Borrows the images and the header from a raw frame.
#[derive(Debug, Clone, Copy)]
pub struct DepthFrame<'a> {
    size: DepthSize,
    data: &'a [u8],
}

impl<'a> DepthFrame<'a> {
    /// Millimetres per depth step. From Revo Scan's log, and checked against
    /// marker distances (story H-02).
    pub const STEP_MM: f64 = 0.01;

    pub fn new(frame: &'a RawFrame, size: DepthSize) -> Result<Self, FrameSizeError> {
        FrameSizeError::check(&frame.data, 6 * size.pixels()).map(|data| Self { size, data })
    }

    /// Depth in steps of [`Self::STEP_MM`], row by row. 0 means unknown.
    pub fn depth(self) -> Vec<u16> {
        let (pixels, _) = self.data[..2 * self.size.pixels()].as_chunks();
        let mut depth: Vec<_> = pixels.iter().map(|p| u16::from_le_bytes(*p)).collect();
        depth[..HEADER_PIXELS].fill(0);
        depth
    }

    pub fn infrared(self, image: InfraredImage) -> &'a [u8] {
        let length = self.size.pixels();
        &self.data[image.place() * length..][..length]
    }

    pub fn header(self) -> &'a [u8] {
        &self.data[..HEADER_BYTES]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn raw(data: Vec<u8>) -> RawFrame {
        RawFrame {
            number: 0,
            time: Duration::ZERO,
            data,
        }
    }

    #[test]
    fn splits_depth_images_and_header() {
        for (size, count) in [(DepthSize::Full, 1_920_000), (DepthSize::Small, 480_000)] {
            let mut data = 30_123_u16.to_le_bytes().repeat(count);
            for value in 1..=4 {
                data.extend(vec![value; count]);
            }
            data[..HEADER_BYTES].fill(9);
            let raw = raw(data);
            let frame = DepthFrame::new(&raw, size).unwrap();
            let depth = frame.depth();
            assert_eq!(depth.len(), count);
            assert!(depth[..50].iter().all(|&d| d == 0), "header is not depth");
            assert!(depth[50..].iter().all(|&d| d == 30_123));
            assert_eq!(frame.header(), [9; HEADER_BYTES]);
            for (image, value) in InfraredImage::ALL.into_iter().zip(1..) {
                let pixels = frame.infrared(image);
                assert_eq!(pixels.len(), count);
                assert!(pixels.iter().all(|&p| p == value), "{image:?}");
            }
        }
    }

    #[test]
    fn rejects_other_sizes() {
        let (full, small) = (11_520_000, 2_880_000);
        for (size, expected) in [(DepthSize::Full, full), (DepthSize::Small, small)] {
            for actual in [
                0,
                expected / 3,
                expected - 1,
                expected + 1,
                full + small - expected,
            ] {
                let error = FrameSizeError { expected, actual };
                let raw = raw(vec![0; actual]);
                assert_eq!(DepthFrame::new(&raw, size).unwrap_err(), error);
            }
        }
    }

    #[test]
    fn recognises_only_their_own_format() {
        let format = |encoding: &str, width, height| VideoFormat {
            encoding: encoding.into(),
            width,
            height,
            frame_rate: 5.0,
        };
        let full = format("Y16", 1600, 3600);
        let small = format("Y16", 800, 1800);
        assert!(DepthSize::Full.is_format(&full) && !DepthSize::Full.is_format(&small));
        assert!(DepthSize::Small.is_format(&small) && !DepthSize::Small.is_format(&full));
        // Depth alone, depth with two images, and stereo.
        for other in [
            format("Y16", 1600, 1200),
            format("Y16", 1600, 2400),
            format("Y16", 800, 600),
            format("Y16", 800, 1200),
            format("YUY2", 1600, 1200),
        ] {
            for size in [DepthSize::Full, DepthSize::Small] {
                assert!(!size.is_format(&other), "{other:?}");
            }
        }
    }
}
