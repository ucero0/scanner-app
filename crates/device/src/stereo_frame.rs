//! Layout of a stereo frame (reference section 21.3).
//!
//! Windows calls the format YUY2 1600x1200, but the bytes are two 8-bit grey
//! images, left above right. The first 100 bytes are data, not pixels.

use thiserror::Error;

use crate::{RawFrame, VideoFormat};

pub const STEREO_WIDTH: usize = 1600;
pub const STEREO_HEIGHT: usize = 1200;
pub(crate) const IMAGE_BYTES: usize = STEREO_WIDTH * STEREO_HEIGHT;
pub(crate) const HEADER_BYTES: usize = 100;

#[derive(Debug, Error, PartialEq, Eq)]
#[error("a frame should have {expected} bytes, but this one has {actual}")]
pub struct FrameSizeError {
    pub expected: usize,
    pub actual: usize,
}

impl FrameSizeError {
    pub(crate) fn check(data: &[u8], expected: usize) -> Result<&[u8], Self> {
        let actual = data.len();
        (actual == expected)
            .then_some(data)
            .ok_or(Self { expected, actual })
    }
}

/// Borrows the two images and the header from a raw frame.
#[derive(Debug, Clone, Copy)]
pub struct StereoFrame<'a> {
    data: &'a [u8],
}

impl<'a> StereoFrame<'a> {
    pub fn new(frame: &'a RawFrame) -> Result<Self, FrameSizeError> {
        FrameSizeError::check(&frame.data, 2 * IMAGE_BYTES).map(|data| Self { data })
    }

    /// The full-size format that carries stereo frames.
    pub fn is_format(format: &VideoFormat) -> bool {
        format.encoding == "YUY2"
            && format.width as usize == STEREO_WIDTH
            && format.height as usize == STEREO_HEIGHT
    }

    /// Left image, row by row. Its first 100 pixels are the header.
    pub fn left(self) -> &'a [u8] {
        &self.data[..IMAGE_BYTES]
    }

    pub fn right(self) -> &'a [u8] {
        &self.data[IMAGE_BYTES..]
    }

    pub fn header(self) -> &'a [u8] {
        &self.data[..HEADER_BYTES]
    }

    /// Tells which laser pattern the frame shows.
    pub fn direction(self) -> u8 {
        self.data[0x12]
    }

    /// The scanner's own clock, in milliseconds.
    pub fn timestamp_ms(self) -> u32 {
        self.header_u32(0x14)
    }

    /// Counts every frame the scanner takes. Gaps are frames it never
    /// delivered, which is normal at full speed.
    pub fn counter(self) -> u32 {
        self.header_u32(0x50)
    }

    fn header_u32(self, at: usize) -> u32 {
        let d = self.data;
        u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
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
    fn splits_images_and_reads_the_header() {
        let mut data = vec![1; IMAGE_BYTES];
        data.extend(vec![2; IMAGE_BYTES]);
        data[0x12] = 15;
        data[0x14..0x18].copy_from_slice(&0x0102_0304_u32.to_le_bytes());
        data[0x50..0x54].copy_from_slice(&850_u32.to_le_bytes());
        let raw = raw(data);
        let frame = StereoFrame::new(&raw).unwrap();
        assert_eq!(frame.left().len(), IMAGE_BYTES);
        assert_eq!(frame.left()[IMAGE_BYTES - 1], 1);
        assert!(frame.right().iter().all(|&p| p == 2));
        assert_eq!(frame.direction(), 15);
        assert_eq!(frame.timestamp_ms(), 0x0102_0304);
        assert_eq!(frame.counter(), 850);
    }

    #[test]
    fn rejects_other_sizes() {
        for size in [0, 100, 2 * IMAGE_BYTES - 1, 2 * IMAGE_BYTES + 1] {
            let raw = raw(vec![0; size]);
            assert_eq!(
                StereoFrame::new(&raw).unwrap_err(),
                FrameSizeError {
                    expected: 2 * IMAGE_BYTES,
                    actual: size
                }
            );
        }
    }
}
