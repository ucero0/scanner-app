//! Layout of a stereo frame (reference section 21.3).
//!
//! Windows calls the format YUY2 1600x1200, but the bytes are two 8-bit grey
//! images, left above right. The first 100 bytes are data, not pixels.

use device_api::{FrameSizeError, RawFrame, StereoFrame, VideoFormat};

pub(super) const WIDTH: usize = 1600;
pub(super) const HEIGHT: usize = 1200;
const IMAGE_BYTES: usize = WIDTH * HEIGHT;
pub(super) const HEADER_BYTES: usize = 100;
const DIRECTION: usize = 0x12;
const TIMESTAMP: usize = 0x14;
const COUNTER: usize = 0x50;

/// The full-size format that carries stereo frames.
pub(super) fn is_format(format: &VideoFormat) -> bool {
    format.encoding == "YUY2" && format.width as usize == WIDTH && format.height as usize == HEIGHT
}

pub(super) fn decode(raw: &RawFrame) -> Result<StereoFrame<'_>, FrameSizeError> {
    let data = FrameSizeError::check(&raw.data, 2 * IMAGE_BYTES)?;
    let (left, right) = data.split_at(IMAGE_BYTES);
    from_images(left, right)
}

pub(super) fn from_images<'a>(
    left: &'a [u8],
    right: &'a [u8],
) -> Result<StereoFrame<'a>, FrameSizeError> {
    let left = FrameSizeError::check(left, IMAGE_BYTES)?;
    let header = &left[..HEADER_BYTES];
    Ok(StereoFrame {
        left,
        right: FrameSizeError::check(right, IMAGE_BYTES)?,
        width: WIDTH,
        header,
        direction: header[DIRECTION],
        timestamp_ms: header_u32(header, TIMESTAMP),
        counter: header_u32(header, COUNTER),
    })
}

/// `header` must have [`HEADER_BYTES`].
pub(super) fn header_u32(header: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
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
        let frame = decode(&raw).unwrap();
        assert_eq!(frame.left.len(), IMAGE_BYTES);
        assert_eq!(frame.left[IMAGE_BYTES - 1], 1);
        assert!(frame.right.iter().all(|&p| p == 2));
        assert_eq!(frame.direction, 15);
        assert_eq!(frame.timestamp_ms, 0x0102_0304);
        assert_eq!(frame.counter, 850);
        assert_eq!((frame.width, frame.height()), (WIDTH, HEIGHT));
    }

    #[test]
    fn rejects_other_sizes() {
        for size in [0, 100, 2 * IMAGE_BYTES - 1, 2 * IMAGE_BYTES + 1] {
            let raw = raw(vec![0; size]);
            assert_eq!(
                decode(&raw).unwrap_err(),
                FrameSizeError {
                    expected: 2 * IMAGE_BYTES,
                    actual: size
                }
            );
        }
        let image = vec![0; IMAGE_BYTES];
        assert!(from_images(&image, &image).is_ok());
        assert!(from_images(&image, &image[1..]).is_err());
        assert!(from_images(&image[1..], &image).is_err());
    }
}
