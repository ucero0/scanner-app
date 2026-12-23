//! Finds laser lines with sub-pixel precision (stories L-01 and L-02).
//!
//! Lines are measured along image rows. For a straight line, the row profile
//! is symmetric around the line's centre at any angle. Only lines almost
//! parallel to the rows are missed, and those cannot give depth anyway,
//! because the two cameras are side by side.

use std::ops::Range;

/// An 8-bit grey image, row by row.
#[derive(Debug, Clone, Copy)]
pub struct GrayImage<'a> {
    pixels: &'a [u8],
    width: usize,
}

impl<'a> GrayImage<'a> {
    /// `None` when the pixels do not fill whole rows.
    pub fn new(pixels: &'a [u8], width: usize) -> Option<Self> {
        (width > 0 && pixels.len().is_multiple_of(width)).then_some(Self { pixels, width })
    }

    pub fn width(self) -> usize {
        self.width
    }

    pub fn height(self) -> usize {
        self.pixels.len() / self.width
    }

    pub fn at(self, x: usize, y: usize) -> u8 {
        self.pixels[y * self.width + x]
    }

    pub(crate) fn rows(self) -> impl Iterator<Item = &'a [u8]> {
        self.pixels.chunks_exact(self.width)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineSettings {
    /// How much brighter than its surroundings a line must be, in grey levels.
    pub min_contrast: u8,
    /// Accepted width at half brightness, measured along the row, in pixels.
    pub min_width: f64,
    pub max_width: f64,
    /// Largest sideways step between neighbouring rows, in pixels.
    pub max_step: f64,
    /// Shorter pieces are treated as noise or reflections.
    pub min_rows: usize,
}

impl Default for LineSettings {
    fn default() -> Self {
        Self {
            min_contrast: 40,
            min_width: 1.0,
            max_width: 40.0,
            max_step: 5.0,
            min_rows: 10,
        }
    }
}

/// Centre of a laser line on one image row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokePoint {
    pub x: f64,
    pub row: usize,
    /// The centre is flat white, so its true brightness is unknown.
    pub saturated: bool,
}

/// An unbroken piece of laser line: one point per row, from top to bottom.
pub type Stroke = Vec<StrokePoint>;

pub fn find_strokes(image: GrayImage<'_>, settings: &LineSettings) -> Vec<Stroke> {
    let mut finished = Vec::new();
    let mut open: Vec<Stroke> = Vec::new();
    for (row, pixels) in image.rows().enumerate() {
        let mut points: Vec<_> = find_peaks(pixels, row, settings)
            .into_iter()
            .map(Some)
            .collect();
        for mut stroke in std::mem::take(&mut open) {
            let end = stroke[stroke.len() - 1].x;
            let distance = |p: &Option<StrokePoint>| p.map_or(f64::INFINITY, |p| (p.x - end).abs());
            let next = points
                .iter_mut()
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .filter(|p| distance(p) <= settings.max_step)
                .and_then(Option::take);
            if let Some(point) = next {
                stroke.push(point);
                open.push(stroke);
            } else {
                finished.push(stroke);
            }
        }
        open.extend(points.into_iter().flatten().map(|p| vec![p]));
    }
    finished.extend(open);
    finished.retain(|s| s.len() >= settings.min_rows);
    finished
}

fn find_peaks(pixels: &[u8], row: usize, settings: &LineSettings) -> Vec<StrokePoint> {
    // Wider than any accepted line, so a line never counts as background.
    let window = settings.max_width.ceil() as usize * 2 + 1;
    let min_contrast = settings.min_contrast;
    let mut peaks = Vec::new();
    let spans = bright_spans(pixels, min_contrast, window);
    if spans.is_empty() {
        return peaks;
    }
    let height = height_near(pixels, &spans, window);
    let mut soft = Vec::new();
    let mut x = 0;
    while let Some(start) = next_bright(&height, x, min_contrast) {
        x = start;
        let length = height[x..].iter().position(|&v| v < min_contrast);
        let end = length.map_or(height.len(), |l| x + l);
        if let Some(peak) = measure_peak(pixels, &height, x..end, row, settings, &mut soft) {
            peaks.push(peak);
        }
        x = end;
    }
    peaks
}

/// The first pixel from `start` on with at least `min` brightness. Dark blocks
/// are skipped as a whole.
fn next_bright(pixels: &[u8], start: usize, min: u8) -> Option<usize> {
    let mut from = start;
    for block in pixels.get(start..)?.chunks(BLOCK) {
        if block.iter().fold(0, |most, &p| most.max(p)) >= min {
            return Some(from + block.iter().position(|&p| p >= min)?);
        }
        from += block.len();
    }
    None
}

/// Space around a line that its soft edges may reach.
const MARGIN: usize = 4;
/// Softens noise and hard edges, which would otherwise shift the centre.
const BLUR: [f64; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];

fn measure_peak(
    pixels: &[u8],
    height: &[u8],
    run: Range<usize>,
    row: usize,
    settings: &LineSettings,
    // Kept between calls, because there are thousands per image.
    soft: &mut Vec<f64>,
) -> Option<StrokePoint> {
    // Lines cut by the image edge would have a wrong centre.
    let start = run.start.checked_sub(MARGIN)?;
    let around = height.get(start..run.end + MARGIN)?;
    let reach = BLUR.len() / 2;
    let blurred = |w: &[u8]| -> f64 { w.iter().zip(BLUR).map(|(&v, b)| f64::from(v) * b).sum() };
    soft.clear();
    soft.extend(around.windows(BLUR.len()).map(blurred));

    let half = soft.iter().copied().fold(0.0, f64::max) / 2.0;
    let first = soft.iter().position(|&v| v > half)?;
    let last = soft.iter().rposition(|&v| v > half)?;
    // Two lines that touch would give a centre between them.
    if soft[first..=last].iter().any(|&v| v <= half) {
        return None;
    }
    let before = soft.get(first.checked_sub(1)?)?;
    let after = soft.get(last + 1)?;
    let left = first as f64 - (soft[first] - half) / (soft[first] - before);
    let right = last as f64 + (soft[last] - half) / (soft[last] - after);
    if !(settings.min_width..=settings.max_width).contains(&(right - left)) {
        return None;
    }

    Some(StrokePoint {
        // Of the methods we compared, the middle between the edges was the most
        // accurate, also for saturated lines.
        x: (start + reach) as f64 + f64::midpoint(left, right),
        row,
        saturated: pixels[run].contains(&u8::MAX),
    })
}

/// Pixels checked together when looking for bright ones.
const BLOCK: usize = 32;

/// Parts of a row around pixels of at least `min` brightness. Everything else
/// is too dark to hold a line, and in most rows that is all of it.
fn bright_spans(pixels: &[u8], min: u8, window: usize) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    for (index, block) in pixels.chunks(BLOCK).enumerate() {
        // Without an early exit, the compiler checks many pixels at once.
        if block.iter().fold(0, |most, &p| most.max(p)) < min {
            continue;
        }
        let start = (index * BLOCK).saturating_sub(MARGIN);
        let end = (index * BLOCK + block.len() + MARGIN).min(pixels.len());
        // Close spans share most of their surroundings.
        match spans.last_mut() {
            Some(last) if start <= last.end + window => last.end = end,
            _ => spans.push(start..end),
        }
    }
    spans
}

/// Height above the background inside the spans, and zero elsewhere.
fn height_near(pixels: &[u8], spans: &[Range<usize>], window: usize) -> Vec<u8> {
    let mut height = vec![0; pixels.len()];
    for span in spans {
        // The background looks half a window around, twice.
        let start = span.start.saturating_sub(window);
        let end = (span.end + window).min(pixels.len());
        let part = height_above_background(&pixels[start..end], window);
        height[span.clone()].copy_from_slice(&part[span.start - start..span.end - start]);
    }
    height
}

/// Removes everything wider than `window`, such as lit surfaces, and keeps
/// narrow bright lines (a morphological top-hat).
fn height_above_background(pixels: &[u8], window: usize) -> Vec<u8> {
    let lowest = slide(pixels, window, u8::MAX, u8::min);
    let background = slide(&lowest, window, u8::MIN, u8::max);
    let pairs = pixels.iter().zip(background);
    pairs.map(|(&p, b)| p.saturating_sub(b)).collect()
}

/// Sliding minimum or maximum over a centred window of odd size. Each step
/// joins neighbouring windows into wider ones, which the processor can do for
/// many pixels at once. `neutral` stands for the space outside the image.
fn slide(values: &[u8], window: usize, neutral: u8, pick: impl Fn(u8, u8) -> u8) -> Vec<u8> {
    let half = window / 2;
    let mut joined = vec![neutral; values.len() + 2 * half];
    joined[half..half + values.len()].copy_from_slice(values);
    let mut covered = 1;
    while covered < window {
        let step = covered.min(window - covered);
        let pairs = joined.iter().zip(&joined[step..]);
        joined = pairs.map(|(&a, &b)| pick(a, b)).collect();
        covered += step;
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 400;
    const ROWS: usize = 100;

    /// Draws a soft line through (`x0`, 0) that moves `slope` pixels per row.
    fn draw(x0: f64, slope: f64, thickness: f64, peak: f64, background: f64) -> Vec<u8> {
        let mut pixels = Vec::new();
        for row in 0..ROWS {
            for x in 0..WIDTH {
                let sideways = x as f64 - (x0 + slope * row as f64);
                let distance = sideways / (1.0 + slope * slope).sqrt();
                let light = peak * (-0.5 * (distance / thickness).powi(2)).exp();
                pixels.push((background + light).round().min(255.0) as u8);
            }
        }
        pixels
    }

    fn strokes(pixels: &[u8]) -> Vec<Stroke> {
        let image = GrayImage::new(pixels, WIDTH).unwrap();
        find_strokes(image, &LineSettings::default())
    }

    #[test]
    fn centre_is_accurate_at_any_angle() {
        for slope in [-2.0, -1.0, -0.3, 0.0, 0.05, 0.7, 1.5] {
            for thickness in [1.0, 1.5, 2.5] {
                // The last value is far beyond white, so the line is saturated.
                for peak in [80.0, 180.0, 900.0] {
                    let x0 = 200.0 - slope * 50.0 + 0.3;
                    let found = strokes(&draw(x0, slope, thickness, peak, 20.0));
                    let case = (slope, thickness, peak);
                    assert_eq!(found.len(), 1, "{case:?}");
                    assert_eq!(found[0].len(), ROWS, "{case:?}");
                    for p in &found[0] {
                        let error = p.x - (x0 + slope * p.row as f64);
                        assert_eq!(p.saturated, peak > 235.0);
                        // Saturation destroys part of the line's shape, so no
                        // method can reach the normal limit there.
                        let limit = if p.saturated { 0.1 } else { 0.05 };
                        assert!(error.abs() <= limit, "{case:?}: {error}");
                    }
                }
            }
        }
    }

    #[test]
    fn weak_wide_and_short_shapes_are_rejected() {
        assert!(
            strokes(&draw(200.0, 0.0, 1.5, 30.0, 20.0)).is_empty(),
            "weak"
        );
        assert!(
            strokes(&draw(200.0, 0.0, 40.0, 200.0, 20.0)).is_empty(),
            "wide"
        );
        let mut short = draw(200.0, 0.0, 1.5, 200.0, 20.0);
        short[9 * WIDTH..].fill(20);
        assert!(strokes(&short).is_empty(), "short");
    }

    #[test]
    fn lines_cut_by_the_image_edge_are_rejected() {
        assert!(strokes(&draw(0.0, 0.0, 1.5, 200.0, 20.0)).is_empty());
        assert!(strokes(&draw(WIDTH as f64 - 1.0, 0.0, 1.5, 200.0, 20.0)).is_empty());
    }

    #[test]
    fn a_gap_splits_a_line() {
        let mut pixels = draw(200.0, 0.1, 1.5, 200.0, 20.0);
        pixels[40 * WIDTH..45 * WIDTH].fill(20);
        let found = strokes(&pixels);
        let rows: Vec<_> = found.iter().map(|s| (s[0].row, s.len())).collect();
        assert_eq!(rows, [(0, 40), (45, 55)]);
    }

    #[test]
    fn skipping_dark_parts_changes_nothing() {
        let mut state = 1u32;
        let mut random = |below: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % below
        };
        for _ in 0..300 {
            let length = 1 + random(400) as usize;
            let mut row: Vec<u8> = (0..length).map(|_| random(30) as u8).collect();
            for _ in 0..random(4) {
                let start = random(length as u32) as usize;
                let end = (start + 1 + random(90) as usize).min(length);
                row[start..end].fill(random(256) as u8);
            }
            let whole = height_above_background(&row, 21);
            let spans = bright_spans(&row, 40, 21);
            let part = height_near(&row, &spans, 21);
            for x in 0..length {
                if spans.iter().any(|s| s.contains(&x)) {
                    assert_eq!(part[x], whole[x]);
                } else {
                    assert!(whole[x] < 40);
                }
            }
        }
    }

    #[test]
    fn sliding_minimum_matches_a_direct_search() {
        let values: Vec<u8> = (0..200u32).map(|i| (i * i * 37 % 251) as u8).collect();
        let fast = slide(&values, 9, u8::MAX, u8::min);
        for (i, &found) in fast.iter().enumerate() {
            let window = &values[i.saturating_sub(4)..(i + 5).min(values.len())];
            assert_eq!(Some(&found), window.iter().min());
        }
    }

    #[test]
    fn rejects_incomplete_images() {
        assert!(GrayImage::new(&[0; 7], 4).is_none());
        assert!(GrayImage::new(&[0; 8], 0).is_none());
    }
}
