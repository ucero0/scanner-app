//! Finds round dots: printed dark ones and bright reflective markers
//! (story T-01).

use nalgebra::Point2;

use crate::GrayImage;

/// A pixel is dark below this share of the local average brightness.
const DARK_SHARE: f64 = 0.6;
/// A pixel is bright above this multiple of the local average brightness.
const BRIGHT_SHARE: f64 = 1.5;
/// Darker pixels never count as bright, whatever surrounds them.
const MIN_BRIGHT: f64 = 50.0;
/// Half the size of the area used for the local average, in pixels.
const AVERAGE_REACH: usize = 40;
/// Accepted dot size in pixels.
const AREA: std::ops::RangeInclusive<usize> = 30..=3000;
/// Longest accepted shape: a round dot seen at an angle looks like an ellipse.
const MAX_STRETCH: f64 = 2.5;
/// How completely a shape must fill its ellipse. Ring pieces fail this.
const FILL: std::ops::RangeInclusive<f64> = 0.9..=1.1;
/// Soft pixels around a dot that still belong to it.
const MARGIN: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotKind {
    /// Printed dots on a bright surface, such as the calibration board.
    Dark,
    /// Reflective markers inside a dark ring.
    Bright,
}

/// Returns dot centres in pixels, from top to bottom.
pub fn find_dots(image: GrayImage<'_>, kind: DotKind) -> Vec<Point2<f64>> {
    let marked = marked_pixels(image, kind);
    shapes(&marked, image.width())
        .iter()
        .filter(|shape| is_dot(shape))
        // A laser line across a marker saturates it and shifts its centre.
        .filter(|shape| kind == DotKind::Dark || !is_saturated(image, shape))
        .filter_map(|shape| centre(image, shape))
        .collect()
}

type Pixel = (usize, usize);

fn is_saturated(image: GrayImage<'_>, shape: &[Pixel]) -> bool {
    shape.iter().any(|&(x, y)| image.at(x, y) == u8::MAX)
}

fn marked_pixels(image: GrayImage<'_>, kind: DotKind) -> Vec<bool> {
    let (width, height) = (image.width(), image.height());
    // Running totals give the average of any rectangle in constant time.
    let mut totals = vec![0u64; (width + 1) * (height + 1)];
    for y in 0..height {
        let mut row = 0;
        for x in 0..width {
            row += u64::from(image.at(x, y));
            totals[(y + 1) * (width + 1) + x + 1] = totals[y * (width + 1) + x + 1] + row;
        }
    }
    let total = |x: usize, y: usize| totals[y * (width + 1) + x];
    let mut marked = Vec::with_capacity(width * height);
    for y in 0..height {
        let (top, bottom) = around(y, height);
        for x in 0..width {
            let (left, right) = around(x, width);
            let sum =
                total(right, bottom) + total(left, top) - total(left, bottom) - total(right, top);
            let average = sum as f64 / ((right - left) * (bottom - top)) as f64;
            let value = f64::from(image.at(x, y));
            marked.push(match kind {
                DotKind::Dark => value < DARK_SHARE * average,
                DotKind::Bright => value > (BRIGHT_SHARE * average).max(MIN_BRIGHT),
            });
        }
    }
    marked
}

fn around(position: usize, size: usize) -> (usize, usize) {
    let start = position.saturating_sub(AVERAGE_REACH);
    (start, (position + AVERAGE_REACH + 1).min(size))
}

/// Groups touching marked pixels.
fn shapes(marked: &[bool], width: usize) -> Vec<Vec<Pixel>> {
    let height = marked.len() / width;
    let mut open = marked.to_vec();
    let mut shapes = Vec::new();
    for start in 0..marked.len() {
        if !open[start] {
            continue;
        }
        open[start] = false;
        let mut shape = vec![(start % width, start / width)];
        let mut next = 0;
        while let Some(&(x, y)) = shape.get(next) {
            next += 1;
            let neighbours = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            for (x, y) in neighbours {
                if x < width && y < height && open[y * width + x] {
                    open[y * width + x] = false;
                    shape.push((x, y));
                }
            }
        }
        shapes.push(shape);
    }
    shapes
}

fn is_dot(shape: &[Pixel]) -> bool {
    if !AREA.contains(&shape.len()) {
        return false;
    }
    let count = shape.len() as f64;
    let mean = |f: &dyn Fn(f64, f64) -> f64| {
        shape
            .iter()
            .map(|&(x, y)| f(x as f64, y as f64))
            .sum::<f64>()
            / count
    };
    let (cx, cy) = (mean(&|x, _| x), mean(&|_, y| y));
    // One twelfth is the spread of a single square pixel.
    let xx = mean(&|x, _| (x - cx).powi(2)) + 1.0 / 12.0;
    let yy = mean(&|_, y| (y - cy).powi(2)) + 1.0 / 12.0;
    let xy = mean(&|x, y| (x - cx) * (y - cy));
    let middle = f64::midpoint(xx, yy);
    let offset = ((xx - yy) / 2.0).hypot(xy);
    let (long, short) = (middle + offset, middle - offset);
    if short <= 0.0 || (long / short).sqrt() > MAX_STRETCH {
        return false;
    }
    let ellipse = 4.0 * std::f64::consts::PI * (long * short).sqrt();
    FILL.contains(&(count / ellipse))
}

/// Average position weighted by contrast, which uses the soft edge pixels.
fn centre(image: GrayImage<'_>, shape: &[Pixel]) -> Option<Point2<f64>> {
    let left = shape.iter().map(|p| p.0).min()?.checked_sub(MARGIN)?;
    let top = shape.iter().map(|p| p.1).min()?.checked_sub(MARGIN)?;
    let right = shape.iter().map(|p| p.0).max()? + MARGIN;
    let bottom = shape.iter().map(|p| p.1).max()? + MARGIN;
    // A dot cut by the image edge would have a wrong centre.
    if right >= image.width() || bottom >= image.height() {
        return None;
    }
    let mut border: Vec<u8> = (left..=right)
        .flat_map(|x| [image.at(x, top), image.at(x, bottom)])
        .chain((top..=bottom).flat_map(|y| [image.at(left, y), image.at(right, y)]))
        .collect();
    border.sort_unstable();
    let background = f64::from(border[border.len() / 2]);

    let (mut sum, mut sum_x, mut sum_y) = (0.0, 0.0, 0.0);
    for y in top..=bottom {
        for x in left..=right {
            // Negative for bright dots, which cancels out in the division.
            let contrast = background - f64::from(image.at(x, y));
            sum += contrast;
            sum_x += contrast * (x - left) as f64;
            sum_y += contrast * (y - top) as f64;
        }
    }
    (sum != 0.0).then(|| Point2::new(left as f64 + sum_x / sum, top as f64 + sum_y / sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 200;

    /// Draws a scene with soft edges. `dark` says whether a position is black.
    fn draw(dark: impl Fn(f64, f64) -> bool) -> Vec<u8> {
        const PARTS: usize = 8;
        let part = |i: usize| (i as f64 + 0.5) / PARTS as f64 - 0.5;
        let mut pixels = Vec::new();
        for y in 0..SIZE {
            for x in 0..SIZE {
                let hits = (0..PARTS * PARTS)
                    .filter(|i| dark(x as f64 + part(i % PARTS), y as f64 + part(i / PARTS)))
                    .count();
                let share = hits as f64 / (PARTS * PARTS) as f64;
                pixels.push((140.0 - 115.0 * share).round() as u8);
            }
        }
        pixels
    }

    fn dots(pixels: &[u8]) -> Vec<Point2<f64>> {
        find_dots(GrayImage::new(pixels, SIZE).unwrap(), DotKind::Dark)
    }

    #[test]
    fn centre_is_within_a_twentieth_of_a_pixel() {
        for (cx, cy) in [(100.0, 90.0), (99.5, 90.3), (100.27, 90.81)] {
            for (a, b) in [(5.0, 5.0), (10.0, 8.0), (12.0, 6.0)] {
                let found = dots(&draw(|x, y| {
                    // An ellipse turned by 30 degrees.
                    let (dx, dy) = (x - cx, y - cy);
                    let (u, v) = (0.866 * dx + 0.5 * dy, 0.866 * dy - 0.5 * dx);
                    (u / a).powi(2) + (v / b).powi(2) < 1.0
                }));
                assert_eq!(found.len(), 1);
                let error = (found[0] - Point2::new(cx, cy)).norm();
                assert!(error < 0.05, "{error}");
            }
        }
    }

    #[test]
    fn finds_bright_markers_but_not_those_under_the_laser() {
        // Turning the picture's tones around makes the dot bright: 115 on 0.
        let bright = |saturate: bool| {
            let dark = draw(|x, y| (x - 100.3).hypot(y - 90.6) < 9.0);
            let mut pixels: Vec<u8> = dark.iter().map(|p| 140 - p).collect();
            if saturate {
                pixels[90 * SIZE + 98] = 255;
            }
            find_dots(GrayImage::new(&pixels, SIZE).unwrap(), DotKind::Bright)
        };
        let found = bright(false);
        assert_eq!(found.len(), 1);
        assert!((found[0] - Point2::new(100.3, 90.6)).norm() < 0.05);
        assert!(bright(true).is_empty());
    }

    #[test]
    fn finds_the_dot_inside_a_coded_ring_but_not_the_ring() {
        let found = dots(&draw(|x, y| {
            let distance = (x - 100.0).hypot(y - 100.0);
            distance < 8.0 || ((18.0..26.0).contains(&distance) && x > 90.0 && y > 85.0)
        }));
        assert_eq!(found.len(), 1);
        assert!((found[0] - Point2::new(100.0, 100.0)).norm() < 0.05);
    }

    #[test]
    fn ignores_bars_specks_and_cut_dots() {
        let half = |x: f64, y: f64, w: f64, h: f64| {
            draw(move |px, py| (px - x).abs() < w && (py - y).abs() < h)
        };
        assert!(dots(&half(100.0, 100.0, 3.0, 25.0)).is_empty(), "bar");
        assert!(dots(&half(100.0, 100.0, 2.0, 2.0)).is_empty(), "speck");
        assert!(
            dots(&draw(|x, y| (x - 2.0).hypot(y - 100.0) < 8.0)).is_empty(),
            "cut"
        );
        assert!(dots(&draw(|_, _| false)).is_empty(), "empty");
    }
}
