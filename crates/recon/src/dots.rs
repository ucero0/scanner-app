//! Finds round dots: printed dark ones and bright reflective markers
//! (story T-01).

use nalgebra::{Point2, Vector2};

use crate::GrayImage;

/// A pixel is dark below this share of the local average brightness.
const DARK_SHARE: f64 = 0.6;
/// A pixel is bright above this multiple of the local average brightness.
const BRIGHT_SHARE: f64 = 1.5;
/// Darker pixels never count as bright, whatever surrounds them.
const MIN_BRIGHT: u8 = 50;
/// Half the size of the area used for the local average, in pixels.
const AVERAGE_REACH: usize = 40;
/// Accepted dot size in pixels.
const AREA: std::ops::RangeInclusive<usize> = 30..=3000;
/// Longest accepted shape: a round dot seen at an angle looks like an ellipse.
const MAX_STRETCH: f64 = 2.5;
/// How completely a shape must fill its ellipse. Ring pieces fail this.
const FILL: std::ops::RangeInclusive<f64> = 0.9..=1.1;
/// The spread of a single square pixel. Whole pixels hide it, so it must be
/// added; soft edges blur the shape by it, so it must be taken away.
const PIXEL_SPREAD: f64 = 1.0 / 12.0;
/// Erases a bit more than the dot, to include its soft edge.
const ERASE_SIZE: f64 = 1.3;
/// Soft pixels around a dot that still belong to it.
const MARGIN: usize = 3;

/// Blackens dots, so that they are not taken for pieces of a laser line.
pub fn erase_dots(pixels: &mut [u8], width: usize, dots: &[Dot]) {
    for dot in dots {
        let reach = dot.radii[0].norm() * ERASE_SIZE;
        // Pixel rows and columns that the dot can touch.
        let range = |center: f64| {
            let first = (center - reach).max(0.0) as usize;
            first..=(center + reach).max(0.0) as usize
        };
        for y in range(dot.center.y) {
            for x in range(dot.center.x).filter(|&x| x < width) {
                let offset = Point2::new(x as f64, y as f64) - dot.center;
                let share = |radius: Vector2<f64>| offset.dot(&radius) / radius.norm_squared();
                let is_inside = share(dot.radii[0]).hypot(share(dot.radii[1])) <= ERASE_SIZE;
                if is_inside && let Some(pixel) = pixels.get_mut(y * width + x) {
                    *pixel = 0;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotKind {
    /// Printed dots on a bright surface, such as the calibration board.
    Dark,
    /// Reflective markers inside a dark ring.
    Bright,
}

/// A round dot, which looks like an ellipse when seen at an angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    /// In pixels.
    pub center: Point2<f64>,
    /// From the centre to the edge along the longest and the shortest
    /// direction, in pixels.
    pub radii: [Vector2<f64>; 2],
}

/// Returns dots from top to bottom.
pub fn find_dots(image: GrayImage<'_>, kind: DotKind) -> Vec<Dot> {
    let marked = marked_pixels(image, kind);
    shapes(marked, image.width())
        .iter()
        .filter(|shape| is_dot(shape))
        // A laser line across a marker saturates it and shifts its centre.
        .filter(|shape| kind == DotKind::Dark || !is_saturated(image, shape))
        .filter_map(|shape| measure(image, shape))
        .collect()
}

type Pixel = (usize, usize);

fn is_saturated(image: GrayImage<'_>, shape: &[Pixel]) -> bool {
    shape.iter().any(|&(x, y)| image.at(x, y) == u8::MAX)
}

/// Which pixels belong to a dot, and the same as a list, row by row.
struct Marked {
    grid: Vec<bool>,
    positions: Vec<usize>,
}

fn marked_pixels(image: GrayImage<'_>, kind: DotKind) -> Marked {
    let (width, height) = (image.width(), image.height());
    let mut marked = Marked {
        grid: vec![false; width * height],
        positions: Vec::new(),
    };
    let rows: Vec<_> = image.rows().collect();
    // Sums over the rows around the current one, updated row by row. At most
    // 81 rows of 255 fit in 16 bits.
    let mut columns = vec![0u16; width];
    for row in rows.iter().take(AVERAGE_REACH) {
        add_row(&mut columns, row);
    }
    let mut totals = vec![0u32; width + 1];
    for (y, row) in rows.iter().enumerate() {
        if let Some(new) = rows.get(y + AVERAGE_REACH) {
            add_row(&mut columns, new);
        }
        if let Some(old) = y.checked_sub(AVERAGE_REACH + 1) {
            for (sum, &p) in columns.iter_mut().zip(rows[old]) {
                *sum -= u16::from(p);
            }
        }
        // Only this part of the row can hold a dot; often there is none.
        let could_match = |&p: &u8| kind == DotKind::Dark || p > MIN_BRIGHT;
        let Some(first) = row.iter().position(could_match) else {
            continue;
        };
        let last = row.iter().rposition(could_match).unwrap_or(first);
        let (start, end) = (around(first, width).0, around(last, width).1);
        let mut total = 0;
        for (after, &sum) in totals[start..=end]
            .iter_mut()
            .zip([0].iter().chain(&columns[start..end]))
        {
            total += u32::from(sum);
            *after = total;
        }
        let (top, bottom) = around(y, height);
        for x in first..=last {
            if !could_match(&row[x]) {
                continue;
            }
            let value = f64::from(row[x]);
            let (left, right) = around(x, width);
            let count = (right - left) * (bottom - top);
            let average = f64::from(totals[right] - totals[left]) / count as f64;
            let is_marked = match kind {
                DotKind::Dark => value < DARK_SHARE * average,
                DotKind::Bright => value > BRIGHT_SHARE * average,
            };
            if is_marked {
                marked.grid[y * width + x] = true;
                marked.positions.push(y * width + x);
            }
        }
    }
    marked
}

fn add_row(columns: &mut [u16], row: &[u8]) {
    for (sum, &p) in columns.iter_mut().zip(row) {
        *sum += u16::from(p);
    }
}

fn around(position: usize, size: usize) -> (usize, usize) {
    let start = position.saturating_sub(AVERAGE_REACH);
    (start, (position + AVERAGE_REACH + 1).min(size))
}

/// Groups touching marked pixels.
fn shapes(marked: Marked, width: usize) -> Vec<Vec<Pixel>> {
    let mut open = marked.grid;
    let height = open.len() / width;
    let mut shapes = Vec::new();
    for start in marked.positions {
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
    let whole: Vec<_> = shape.iter().map(|&pixel| (pixel, 1.0)).collect();
    let ellipse = Ellipse::around(&whole, PIXEL_SPREAD);
    let round = ellipse.long <= MAX_STRETCH * ellipse.short;
    let area = std::f64::consts::PI * ellipse.long * ellipse.short;
    round && FILL.contains(&(shape.len() as f64 / area))
}

/// The ellipse with the same spread as a group of pixels. Each pixel counts by
/// the share of it that belongs to the shape.
struct Ellipse {
    long: f64,
    short: f64,
    direction: Vector2<f64>,
}

impl Ellipse {
    fn around(shape: &[(Pixel, f64)], correction: f64) -> Self {
        let count: f64 = shape.iter().map(|(_, share)| share).sum();
        let mean = |f: &dyn Fn(f64, f64) -> f64| {
            let values = shape
                .iter()
                .map(|&((x, y), share)| share * f(x as f64, y as f64));
            values.sum::<f64>() / count
        };
        let (cx, cy) = (mean(&|x, _| x), mean(&|_, y| y));
        let xx = mean(&|x, _| (x - cx).powi(2)) + correction;
        let yy = mean(&|_, y| (y - cy).powi(2)) + correction;
        let xy = mean(&|x, y| (x - cx) * (y - cy));
        let middle = f64::midpoint(xx, yy);
        let offset = ((xx - yy) / 2.0).hypot(xy);
        let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
        // The spread of a filled ellipse is a quarter of its radius squared.
        Self {
            long: 2.0 * (middle + offset).max(0.0).sqrt(),
            short: 2.0 * (middle - offset).max(0.0).sqrt(),
            direction: Vector2::new(angle.cos(), angle.sin()),
        }
    }
}

fn measure(image: GrayImage<'_>, shape: &[Pixel]) -> Option<Dot> {
    let left = shape.iter().map(|p| p.0).min()?.checked_sub(MARGIN)?;
    let top = shape.iter().map(|p| p.1).min()?.checked_sub(MARGIN)?;
    let right = shape.iter().map(|p| p.0).max()? + MARGIN;
    let bottom = shape.iter().map(|p| p.1).max()? + MARGIN;
    // A dot cut by the image edge would have a wrong centre.
    if right >= image.width() || bottom >= image.height() {
        return None;
    }
    let border = (left..=right)
        .flat_map(|x| [image.at(x, top), image.at(x, bottom)])
        .chain((top..=bottom).flat_map(|y| [image.at(left, y), image.at(right, y)]));
    let background = median(border.collect());
    let inside = median(shape.iter().map(|&(x, y)| image.at(x, y)).collect());

    // Average position weighted by contrast, which uses the soft edge pixels.
    // Contrast is negative for bright dots, which cancels out in the division.
    let (mut sum, mut sum_x, mut sum_y) = (0.0, 0.0, 0.0);
    let mut body = Vec::new();
    for y in top..=bottom {
        for x in left..=right {
            let contrast = background - f64::from(image.at(x, y));
            sum += contrast;
            sum_x += contrast * (x - left) as f64;
            sum_y += contrast * (y - top) as f64;
            // A pixel half as bright as the dot is half covered by it.
            let share = contrast / (background - inside);
            if share > 0.0 {
                body.push(((x, y), share.min(1.0)));
            }
        }
    }
    if sum == 0.0 || body.is_empty() {
        return None;
    }
    let ellipse = Ellipse::around(&body, -PIXEL_SPREAD);
    Some(Dot {
        center: Point2::new(left as f64 + sum_x / sum, top as f64 + sum_y / sum),
        radii: [
            ellipse.direction * ellipse.long,
            Vector2::new(-ellipse.direction.y, ellipse.direction.x) * ellipse.short,
        ],
    })
}

fn median(mut values: Vec<u8>) -> f64 {
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or(0).into()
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

    fn dots(pixels: &[u8]) -> Vec<Dot> {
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
                let error = (found[0].center - Point2::new(cx, cy)).norm();
                assert!(error < 0.05, "{error}");
                let [radius, short] = found[0].radii;
                assert!((short.norm() - b).abs() < 0.05, "{short}");
                assert!((radius.norm() - a).abs() < 0.05, "{radius}");
                if a > b {
                    assert!((radius.y / radius.x - 0.577).abs() < 0.03, "{radius}");
                }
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
        assert!((found[0].center - Point2::new(100.3, 90.6)).norm() < 0.05);
        assert!(bright(true).is_empty());
    }

    #[test]
    fn erases_a_dot_but_not_its_surroundings() {
        let dark = draw(|x, y| ((x - 100.0) / 12.0).hypot((y - 90.0) / 7.0) < 1.0);
        let mut pixels: Vec<u8> = dark.iter().map(|p| 150 - p).collect();
        let found = find_dots(GrayImage::new(&pixels, SIZE).unwrap(), DotKind::Bright);
        assert_eq!(found.len(), 1);
        erase_dots(&mut pixels, SIZE, &found);
        assert!(pixels.iter().all(|&p| p <= 10));
        assert_eq!(pixels[90 * SIZE + 100], 0);
        assert_eq!(pixels[90 * SIZE + 120], 10, "beside the long side");
        assert_eq!(pixels[102 * SIZE + 100], 10, "below the short side");

        // Dots at the edge of the image must not cause a panic.
        let edge = Dot {
            center: Point2::new(199.0, 199.0),
            ..found[0]
        };
        erase_dots(&mut pixels, SIZE, &[edge]);
    }

    #[test]
    fn local_average_matches_a_direct_sum() {
        // Larger than the averaged area, with bright and dark patches.
        let (width, height) = (130, 110);
        let pixels: Vec<u8> = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                (x * 7 % 60 + y * 5 % 40 + 150 * usize::from((x / 20 + y / 25) % 4 == 0)) as u8
            })
            .collect();
        let image = GrayImage::new(&pixels, width).unwrap();
        for kind in [DotKind::Dark, DotKind::Bright] {
            let marked = marked_pixels(image, kind);
            assert!(!marked.positions.is_empty());
            for y in 0..height {
                for x in 0..width {
                    let (left, right) = around(x, width);
                    let (top, bottom) = around(y, height);
                    let sum: usize = (top..bottom)
                        .flat_map(|y| (left..right).map(move |x| usize::from(image.at(x, y))))
                        .sum();
                    let average = sum as f64 / ((right - left) * (bottom - top)) as f64;
                    let value = f64::from(image.at(x, y));
                    let expected = match kind {
                        DotKind::Dark => value < DARK_SHARE * average,
                        DotKind::Bright => value > (BRIGHT_SHARE * average).max(MIN_BRIGHT.into()),
                    };
                    assert_eq!(marked.grid[y * width + x], expected);
                }
            }
        }
    }

    #[test]
    fn finds_the_dot_inside_a_coded_ring_but_not_the_ring() {
        let found = dots(&draw(|x, y| {
            let distance = (x - 100.0).hypot(y - 100.0);
            distance < 8.0 || ((18.0..26.0).contains(&distance) && x > 90.0 && y > 85.0)
        }));
        assert_eq!(found.len(), 1);
        assert!((found[0].center - Point2::new(100.0, 100.0)).norm() < 0.05);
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
