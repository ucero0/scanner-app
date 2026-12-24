//! Pictures of the colour camera (story H-03).
//!
//! The scanner offers NV12: a full-size brightness image, followed by the
//! colour of each 2x2 block as a blue and a red value.

use device_api::{FrameSizeError, Photo, RawFrame, VideoFormat};

const WIDTH: usize = 1600;
const HEIGHT: usize = 1200;

pub(super) fn is_format(format: &VideoFormat) -> bool {
    format.encoding == "NV12" && format.width as usize == WIDTH && format.height as usize == HEIGHT
}

pub(super) fn decode(raw: &RawFrame) -> Result<Photo, FrameSizeError> {
    let data = FrameSizeError::check(&raw.data, WIDTH * HEIGHT * 3 / 2)?;
    let (brightness, colors) = data.split_at(WIDTH * HEIGHT);
    let pixel = |(i, &y): (usize, &u8)| {
        let (row, column) = (i / WIDTH, i % WIDTH);
        let at = row / 2 * WIDTH + column / 2 * 2;
        rgb(y, colors[at], colors[at + 1])
    };
    Ok(Photo {
        width: WIDTH,
        pixels: brightness.iter().enumerate().map(pixel).collect(),
    })
}

/// The usual conversion for camera video (BT.601, brightness 16 to 235).
fn rgb(y: u8, blue: u8, red: u8) -> [u8; 3] {
    let y = 1.164_38 * (f32::from(y) - 16.0);
    let (blue, red) = (f32::from(blue) - 128.0, f32::from(red) - 128.0);
    // `as` keeps the result within 0 to 255.
    [
        y + 1.596_03 * red,
        y - 0.391_76 * blue - 0.812_97 * red,
        y + 2.017_23 * blue,
    ]
    .map(|value| value.round() as u8)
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
    fn known_colors_come_out_right() {
        assert_eq!(rgb(16, 128, 128), [0, 0, 0]);
        assert_eq!(rgb(235, 128, 128), [255, 255, 255]);
        assert_eq!(rgb(0, 128, 128), [0, 0, 0]);
        for (yuv, expected) in [
            ((81, 90, 240), [255, 0, 0]),
            ((145, 54, 34), [0, 255, 0]),
            ((41, 240, 110), [0, 0, 255]),
        ] {
            let found = rgb(yuv.0, yuv.1, yuv.2);
            let close = |(a, b): (u8, u8)| a.abs_diff(b) <= 2;
            assert!(found.into_iter().zip(expected).all(close), "{found:?}");
        }
    }

    #[test]
    fn each_block_of_four_pixels_shares_its_color() {
        let mut data = vec![128; WIDTH * HEIGHT * 3 / 2];
        // The red value of the second block in the second row of blocks.
        data[WIDTH * HEIGHT + WIDTH + 3] = 240;
        let raw = raw(data);
        let photo = decode(&raw).unwrap();
        assert_eq!((photo.width, photo.height()), (WIDTH, HEIGHT));
        let image = photo.pixels;
        let gray = rgb(128, 128, 128);
        let is_red = |i: &usize| image[*i] != gray;
        let red: Vec<_> = (0..image.len()).filter(is_red).collect();
        let row = 2 * WIDTH;
        assert_eq!(red, [row + 2, row + 3, row + WIDTH + 2, row + WIDTH + 3]);
    }

    #[test]
    fn rejects_other_sizes_and_formats() {
        for size in [0, 2_879_999, 2_880_001] {
            assert!(decode(&raw(vec![0; size])).is_err());
        }
        let format = |encoding: &str, width| VideoFormat {
            encoding: encoding.into(),
            width,
            height: 1200,
            frame_rate: 10.0,
        };
        assert!(is_format(&format("NV12", 1600)));
        assert!(!is_format(&format("MJPG", 1600)));
        assert!(!is_format(&format("NV12", 800)));
    }
}
