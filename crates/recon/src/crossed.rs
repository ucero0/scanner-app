//! Measures bright markers that a laser line crosses (story T-01).
//!
//! The line hides part of the marker's edge and shifts its average position,
//! but an ellipse through the rest of the edge still gives the centre.

use std::f64::consts::TAU;

use nalgebra::{Matrix2, Point2, SMatrix, SVector, SymmetricEigen, Vector2};

use crate::dots::{AREA, Dot, MAX_STRETCH, MIN_BRIGHT, Pixel};
use crate::{GrayImage, dots};

/// Pixels this close to the edge of a bright area are removed, which breaks
/// thin laser lines off.
const TRIM: usize = 2;
/// Smallest part of a marker beside a line, after trimming, in pixels.
const MIN_CORE: usize = 12;
/// The edge is measured in this many directions around the centre.
const RAYS: usize = 72;
/// Longest accepted distance from the centre to the edge, in pixels.
const REACH: f64 = 60.0;
/// Distance between brightness samples along a ray, in pixels.
const STEP: f64 = 0.25;
/// Parts brighter than the marker by this factor belong to a line.
pub(crate) const LINE_SHARE: f64 = 1.3;
/// How much brighter than the background the area around the marker may be, as
/// a share of the marker's own contrast. More belongs to a line.
pub(crate) const RING_SHARE: f64 = 0.3;
/// Space next to the edge that must be free of lines, in pixels.
const CLEAR_INSIDE: f64 = 2.5;
const CLEAR_OUTSIDE: f64 = 4.0;
/// Width of the soft edge itself.
pub(crate) const SOFT: f64 = 1.5;
/// Each round starts from the centre that the round before it found.
const ROUNDS: usize = 3;
/// Ellipses through a few places each that are tried first.
const TRIES: usize = 24;
/// Places in each of them. Five are enough for an ellipse.
const TRY_PLACES: usize = 6;
/// Edge points farther from the ellipse are left out, in pixels.
const MAX_MISS: f64 = 0.4;
/// Typical distance between the edge points and the ellipse, in pixels.
const MAX_ERROR: f64 = 0.2;
/// At least this share of the edge must be visible.
const MIN_VISIBLE: f64 = 0.5;
/// Longest hidden part of the edge, as a share of a full turn.
const MAX_GAP: f64 = 0.35;

/// Areas that could be a marker, or the part of one on one side of a line.
/// `is_bright` tells which pixels stand out from their surroundings.
pub(crate) fn cores(
    image: GrayImage<'_>,
    is_bright: &[bool],
    positions: &[usize],
) -> Vec<Vec<Pixel>> {
    let (width, height) = (image.width(), image.height());
    let is_plain = |x: usize, y: usize| is_bright[y * width + x] && image.at(x, y) < u8::MAX;
    let is_inside = |&position: &usize| {
        let (x, y) = (position % width, position / width);
        let fits = x >= TRIM && y >= TRIM && x + TRIM < width && y + TRIM < height;
        fits && (y - TRIM..=y + TRIM).all(|y| (x - TRIM..=x + TRIM).all(|x| is_plain(x, y)))
    };
    let positions: Vec<_> = positions.iter().copied().filter(is_inside).collect();
    let mut found = dots::shapes(positions, image);
    found.retain(|core| (MIN_CORE..=*AREA.end()).contains(&core.len()));
    found
}

/// Finds the whole marker from a part of it.
pub(crate) fn measure_crossed(image: GrayImage<'_>, core: &[Pixel]) -> Option<Dot> {
    let count = core.len() as f64;
    let sum = |f: fn(&Pixel) -> usize| core.iter().map(f).sum::<usize>() as f64;
    let mut center = Point2::new(sum(|p| p.0) / count, sum(|p| p.1) / count);
    let inside = dots::median(core.iter().map(|&(x, y)| image.at(x, y)).collect());
    let background = background(image, center)?;
    if inside < f64::from(MIN_BRIGHT) || inside < dots::BRIGHT_SHARE * background {
        return None;
    }
    let mut fitted = None;
    for _ in 0..ROUNDS {
        let ellipse = fit(&edge(image, center, inside, background))?;
        center = ellipse.center;
        fitted = Some(ellipse);
    }
    let dot = fitted?;
    let [long, short] = dot.radii.map(|r| r.norm());
    let area = TAU / 2.0 * long * short;
    let is_dot = long <= MAX_STRETCH * short && AREA.contains(&(area as usize));
    is_dot.then_some(dot)
}

fn directions(count: usize) -> impl Iterator<Item = Vector2<f64>> {
    let angles = (0..count).map(move |i| i as f64 * TAU / count as f64);
    angles.map(|angle| Vector2::new(angle.cos(), angle.sin()))
}

/// Brightness of the dark ring around a marker.
fn background(image: GrayImage<'_>, center: Point2<f64>) -> Option<f64> {
    let darkest = |direction: Vector2<f64>| {
        let places = (0..REACH as usize).map(|s| center + direction * s as f64);
        let samples = places.map_while(|place| sample(image, place));
        samples.min_by(f64::total_cmp)
    };
    let mut values: Vec<_> = directions(RAYS / 2).filter_map(darkest).collect();
    values.sort_unstable_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// Visible places on the edge around a point inside the marker.
fn edge(
    image: GrayImage<'_>,
    center: Point2<f64>,
    inside: f64,
    background: f64,
) -> Vec<Point2<f64>> {
    let contrast = inside - background;
    let half = background + contrast / 2.0;
    let steps = |distance: f64| (distance / STEP) as usize;
    let mut samples = Vec::new();
    let mut find = |direction: Vector2<f64>| {
        samples.clear();
        let mut end = None;
        for step in 0..(REACH / STEP) as usize {
            let value = sample(image, center + direction * (step as f64 * STEP))?;
            samples.push(value);
            if end.is_none() && value < half {
                end = Some(step);
            }
            if end.is_some_and(|end| step + 1 == end + steps(CLEAR_OUTSIDE)) {
                break;
            }
        }
        let end = end?;
        let before = samples.get(end.checked_sub(steps(CLEAR_INSIDE))?..end)?;
        let after = samples.get(end + steps(SOFT)..end + steps(CLEAR_OUTSIDE))?;
        let is_line = before.iter().any(|&v| v > LINE_SHARE * inside)
            || after
                .iter()
                .any(|&v| v > background + RING_SHARE * contrast);
        let (last, next) = (samples[end - 1], samples[end]);
        let distance = (end as f64 - (half - next) / (last - next)) * STEP;
        (!is_line).then(|| center + direction * distance)
    };
    directions(RAYS).filter_map(&mut find).collect()
}

/// Brightness between pixels.
fn sample(image: GrayImage<'_>, at: Point2<f64>) -> Option<f64> {
    if at.x < 0.0 || at.y < 0.0 {
        return None;
    }
    let (x, y) = (at.x as usize, at.y as usize);
    if x + 1 >= image.width() || y + 1 >= image.height() {
        return None;
    }
    let (u, v) = (at.x.fract(), at.y.fract());
    let pixel = |x, y| f64::from(image.at(x, y));
    let upper = pixel(x, y) * (1.0 - u) + pixel(x + 1, y) * u;
    let lower = pixel(x, y + 1) * (1.0 - u) + pixel(x + 1, y + 1) * u;
    Some(upper * (1.0 - v) + lower * v)
}

/// The ellipse through most of these places. A few of them can lie on a line.
fn fit(points: &[Point2<f64>]) -> Option<Dot> {
    let near = |dot: &Dot| -> Vec<Point2<f64>> {
        let is_near = |p: &&Point2<f64>| miss(dot, p).abs() <= MAX_MISS;
        points.iter().filter(is_near).copied().collect()
    };
    // One place from each part of the edge, mixed differently in every try.
    let part = (points.len() / TRY_PLACES).max(1);
    let place = |attempt: usize, i: usize| {
        let mixed = attempt * 31 + i * 17 + attempt * i * 13;
        points.get(i * part + mixed % part).copied()
    };
    let some = |attempt| (0..TRY_PLACES).filter_map(move |i| place(attempt, i));
    let tries = (0..TRIES).filter_map(|attempt| through(&some(attempt).collect::<Vec<_>>()));
    let mut kept = tries.map(|dot| near(&dot)).max_by_key(Vec::len)?;
    let mut dot = through(&kept)?;
    for _ in 0..ROUNDS {
        kept = near(&dot);
        dot = through(&kept)?;
    }
    if (kept.len() as f64) < MIN_VISIBLE * RAYS as f64 {
        return None;
    }
    let squares: f64 = kept.iter().map(|p| miss(&dot, p).powi(2)).sum();
    let error = (squares / kept.len() as f64).sqrt();
    (error <= MAX_ERROR && largest_gap(&dot, &kept) <= MAX_GAP).then_some(dot)
}

/// About how far a place is outside the ellipse, in pixels.
fn miss(dot: &Dot, point: &Point2<f64>) -> f64 {
    let offset = point - dot.center;
    offset.norm() * (1.0 - 1.0 / dot.share(point).max(f64::EPSILON))
}

/// The longest part of a turn around the centre without any place.
fn largest_gap(dot: &Dot, points: &[Point2<f64>]) -> f64 {
    let turn = |p: &Point2<f64>| (p.y - dot.center.y).atan2(p.x - dot.center.x) / TAU;
    let mut turns: Vec<_> = points.iter().map(turn).collect();
    turns.sort_unstable_by(f64::total_cmp);
    let (Some(first), Some(last)) = (turns.first(), turns.last()) else {
        return 1.0;
    };
    let gaps = turns.windows(2).map(|w| w[1] - w[0]);
    gaps.fold(1.0 + first - last, f64::max)
}

/// Least squares for a x² + b x y + c y² + d x + e y = 1, with the numbers
/// kept near one.
fn through(points: &[Point2<f64>]) -> Option<Dot> {
    if points.len() < 5 {
        return None;
    }
    let count = points.len() as f64;
    let middle = points.iter().map(|p| p.coords).sum::<Vector2<f64>>() / count;
    let scale = points
        .iter()
        .map(|p| (p.coords - middle).norm())
        .sum::<f64>()
        / count;
    let mut squares = SMatrix::<f64, 5, 5>::zeros();
    let mut sums = SVector::<f64, 5>::zeros();
    for p in points {
        let q = (p.coords - middle) / scale;
        let row = SVector::from([q.x * q.x, q.x * q.y, q.y * q.y, q.x, q.y]);
        squares += row * row.transpose();
        sums += row;
    }
    let [a, b, c, d, e] = squares.cholesky()?.solve(&sums).into();
    let shape = Matrix2::new(a, b / 2.0, b / 2.0, c);
    let slope = Vector2::new(d, e);
    let center = shape.try_inverse()? * slope * -0.5;
    let size = 1.0 + center.dot(&(shape * center));
    let axes = SymmetricEigen::new(shape / size);
    let radius = |i: usize| -> Option<Vector2<f64>> {
        let value = axes.eigenvalues[i];
        (value > 0.0).then(|| axes.eigenvectors.column(i) * (scale / value.sqrt()))
    };
    let mut radii = [radius(0)?, radius(1)?];
    if radii[0].norm() < radii[1].norm() {
        radii.swap(0, 1);
    }
    Some(Dot {
        center: Point2::from(middle + center * scale),
        radii,
    })
}
