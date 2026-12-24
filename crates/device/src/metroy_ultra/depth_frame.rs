//! Layout of a Full-field HD frame (stories H-01 and H-02).
//!
//! The scanner calculates the depth itself. The layout comes from reading the
//! SDK's code (its format `0x109`). Real frames confirmed it on 2026-12-23.
//! Windows calls the format Y16 1600x3600 (or 800x1800 for the small size), but
//! the bytes are five images:
//!
//! 1. depth, 16 bits per pixel, little-endian
//! 2. left and right infrared image, 8 bits per pixel
//! 3. left and right infrared image again, with other light, which the SDK
//!    calls "original"
//!
//! Unlike in a stereo frame, all infrared images are already rectified.
//!
//! The first 100 bytes are data, as in a stereo frame, and hide 50 depth pixels.

use device_api::{DepthFrame, DepthSize, FrameSizeError, RawFrame, VideoFormat};

use super::stereo_frame::{HEADER_BYTES, HEIGHT, WIDTH};

const HEADER_PIXELS: usize = HEADER_BYTES / 2;

/// Millimetres per depth step. From Revo Scan's log, and checked against
/// marker distances (story H-02).
const STEP_MM: f64 = 0.01;

/// The infrared images after the depth, in this order. The names are those of
/// the SDK.
const INFRARED: [&str; 4] = ["left", "right", "original-left", "original-right"];

/// Width and height.
fn dimensions(size: DepthSize) -> [usize; 2] {
    match size {
        DepthSize::Full => [WIDTH, HEIGHT],
        // Revo Scan uses this one for continuous video.
        DepthSize::Small => [WIDTH / 2, HEIGHT / 2],
    }
}

/// Whether this video format carries depth frames of this size.
pub(super) fn is_format(size: DepthSize, format: &VideoFormat) -> bool {
    let [width, height] = dimensions(size);
    format.encoding == "Y16"
        && format.width as usize == width
        && format.height as usize == 3 * height
}

pub(super) fn decode(size: DepthSize, raw: &RawFrame) -> Result<DepthFrame<'_>, FrameSizeError> {
    let [width, height] = dimensions(size);
    let pixels = width * height;
    let data = FrameSizeError::check(&raw.data, 6 * pixels)?;
    let (depth, infrared) = data.split_at(2 * pixels);
    let steps = depth.as_chunks().0.iter().map(|p| u16::from_le_bytes(*p));
    let mut depth: Vec<_> = steps.collect();
    depth[..HEADER_PIXELS].fill(0);
    let image = |place: usize| &infrared[place * pixels..][..pixels];
    Ok(DepthFrame {
        width,
        depth,
        step_mm: STEP_MM,
        // Brighter than the first two while the light is on.
        marker_images: [image(2), image(3)],
        infrared: INFRARED.into_iter().zip((0..).map(image)).collect(),
        header: &data[..HEADER_BYTES],
    })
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
            let frame = decode(size, &raw).unwrap();
            assert_eq!([frame.width, frame.height()], dimensions(size));
            assert_eq!(frame.depth.len(), count);
            assert!(
                frame.depth[..50].iter().all(|&d| d == 0),
                "header is not depth"
            );
            assert!(frame.depth[50..].iter().all(|&d| d == 30_123));
            assert_eq!(frame.header, [9; HEADER_BYTES]);
            assert_eq!(frame.infrared.len(), 4);
            for ((name, pixels), value) in frame.infrared.into_iter().zip(1..) {
                assert_eq!(pixels.len(), count);
                assert!(pixels.iter().all(|&p| p == value), "{name}");
            }
            assert_eq!(frame.marker_images.map(|image| image[0]), [3, 4]);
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
                assert_eq!(decode(size, &raw).unwrap_err(), error);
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
        assert!(is_format(DepthSize::Full, &full) && !is_format(DepthSize::Full, &small));
        assert!(is_format(DepthSize::Small, &small) && !is_format(DepthSize::Small, &full));
        // Depth alone, depth with two images, and stereo.
        for other in [
            format("Y16", 1600, 1200),
            format("Y16", 1600, 2400),
            format("Y16", 800, 600),
            format("Y16", 800, 1200),
            format("YUY2", 1600, 1200),
        ] {
            for size in [DepthSize::Full, DepthSize::Small] {
                assert!(!is_format(size, &other), "{other:?}");
            }
        }
    }
}
