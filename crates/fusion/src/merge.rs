//! Makes one clean cloud from several scans of the same part (story A-07).
//!
//! Every new point lies where its neighbours from all scans say the surface is.
//! Neighbours that face another way hardly count, which keeps edges sharp.

use nalgebra::{Isometry3, Matrix3, Point3, SymmetricEigen, Vector3};
use rayon::prelude::*;

use crate::grid::Grid;
use crate::{Cloud, ColoredPoint};

/// Neighbours up to this many spacings away count.
const REACH: f32 = 2.5;
/// But at least this far, in millimetres. Closer neighbours share their errors,
/// so a finer cloud would only show more noise.
const MIN_REACH: f32 = 0.5;
/// Scans of one place can be this far apart, in millimetres. On the nose of a
/// bust, a Full-field HD scan was 0.23 mm off (2026-12-23).
const LAYERS: f32 = 0.4;
/// More points in one cube don't make it any more certain, because errors of the
/// calibration and the position are the same for all of them.
const MAX_COUNT: usize = 8;
/// Fewer neighbours than this are not a surface.
const MIN_NEIGHBOURS: usize = 6;
/// How different two directions may be to count as the same side, as the length
/// of their difference: about 40 degrees.
const SAME_SIDE: f32 = 0.7;
/// How often each point moves to the surface of its neighbours.
const PLACE_ROUNDS: usize = 4;
/// The first of them look further across the surface, to leave a layer that is a
/// little off. One is not enough for points on its far side.
const WIDE_ROUNDS: usize = 2;
/// Two points on one side are never closer than this many spacings.
const CLOSEST: f32 = 0.7;
/// Separate pieces with fewer points than this are strays.
const MIN_PIECE: usize = 60;
/// For points that no scan has a colour for.
pub const NO_COLOR: [u8; 3] = [200; 3];

/// A small piece of one scan's surface.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    pub position: Vector3<f32>,
    /// Outwards.
    pub normal: Vector3<f32>,
    pub to_scanner: Vector3<f32>,
    pub color: Option<Vector3<f32>>,
    pub weight: f32,
    /// How much its scan counts. A noisy one counts less.
    pub trust: f32,
}

/// A point of the new cloud.
struct Placed {
    point: ColoredPoint,
    normal: Vector3<f32>,
    /// How much the scans say about this place.
    support: f32,
}

fn reach(spacing: f32) -> f32 {
    (REACH * spacing).max(MIN_REACH)
}

/// Merges scans after moving each to its place. `spacing` is the distance between
/// the new points, in millimetres. Points without a direction to the scanner and
/// strays are left out.
pub fn merge(scans: &[(Cloud, Isometry3<f64>)], spacing: f32) -> Vec<ColoredPoint> {
    let reach = reach(spacing);
    let spots = scans.par_iter().map(|scan| spots(scan, spacing));
    let mut spots: Vec<_> = spots.collect::<Vec<_>>().concat();
    let grid = Grid::sort(&mut spots, reach, |s| s.position);
    let normals = grid.map(
        &spots,
        |s| s.position,
        |spot, near| direction(spot, near, reach),
    );
    for (spot, normal) in spots.iter_mut().zip(normals) {
        spot.normal = normal;
    }
    let chosen = spread(&spots, &grid, spacing);
    let points = chosen.par_iter().with_min_len(256);
    let points: Vec<_> = points
        .filter_map(|i| place(&spots[*i], &spots, &grid, reach))
        .collect();
    without_strays(without_doubles(points, spacing), reach)
}

/// Averages a scan's points in cubes as large as the spacing, and finds the
/// surface's directions. Smaller cubes took up to eight times as long and gave no
/// better result on real scans.
fn spots((cloud, motion): &(Cloud, Isometry3<f64>), spacing: f32) -> Vec<Spot> {
    let motion = motion.cast::<f32>();
    let color = |i: usize| {
        let colors = cloud.colors.as_ref()?;
        Some(Vector3::from(colors[i].map(f32::from)))
    };
    let points = cloud.points.par_iter().enumerate().map(|(i, p)| Spot {
        position: (motion * p.position).coords,
        normal: Vector3::zeros(),
        to_scanner: motion * p.to_scanner,
        color: color(i),
        weight: 1.0,
        trust: 1.0,
    });
    let mut points: Vec<_> = points
        .filter(|p| p.to_scanner != Vector3::zeros())
        .collect();
    let grid = Grid::sort(&mut points, spacing, |p| p.position);
    let cubes = grid.cubes();
    let mut spots: Vec<_> = cubes
        .into_par_iter()
        .map(|cube| average(&points[cube]))
        .collect();

    let reach = reach(spacing);
    let grid = Grid::sort(&mut spots, reach, |s| s.position);
    let planes = grid.map(
        &spots,
        |s| s.position,
        |spot, near| plane(spot, near.iter().copied().flatten(), reach),
    );
    let mut distances: Vec<_> = planes.iter().flatten().map(|(_, d)| d.abs()).collect();
    if distances.is_empty() {
        return Vec::new();
    }
    let middle = distances.len() / 2;
    let noise = *distances.select_nth_unstable_by(middle, f32::total_cmp).1;
    // The limit keeps perfect data finite.
    let trust = 1.0 / noise.max(0.01 * spacing).powi(2);
    let spots = spots.into_iter().zip(planes);
    let spots = spots.filter_map(|(spot, plane)| {
        Some(Spot {
            normal: plane?.0,
            weight: spot.weight * trust,
            trust,
            ..spot
        })
    });
    spots.collect()
}

pub(crate) fn average(points: &[Spot]) -> Spot {
    let count = points.len() as f32;
    let sum = |value: fn(&Spot) -> Vector3<f32>| points.iter().map(value).sum::<Vector3<f32>>();
    Spot {
        position: sum(|p| p.position) / count,
        normal: Vector3::zeros(),
        to_scanner: sum(|p| p.to_scanner) / count,
        color: points[0]
            .color
            .map(|_| sum(|p| p.color.unwrap_or_default()) / count),
        weight: points.len().min(MAX_COUNT) as f32,
        trust: 1.0,
    }
}

/// The direction of the flat piece around a spot, and the spot's distance to it.
/// `None` for strays.
pub(crate) fn plane<'a>(
    spot: &Spot,
    near: impl Iterator<Item = &'a Spot>,
    reach: f32,
) -> Option<(Vector3<f32>, f32)> {
    let mut count = 0;
    let mut sum = Vector3::zeros();
    let mut squares = Matrix3::zeros();
    for other in near {
        let away = other.position - spot.position;
        if away.norm_squared() < reach * reach {
            count += 1;
            sum += away;
            squares += away * away.transpose();
        }
    }
    if count < MIN_NEIGHBOURS {
        return None;
    }
    let center = sum / count as f32;
    let spread = squares / count as f32 - center * center.transpose();
    let eigen = SymmetricEigen::new(spread);
    let normal: Vector3<f32> = eigen.eigenvectors.column(eigen.eigenvalues.imin()).into();
    let normal = normal * normal.dot(&spot.to_scanner).signum();
    Some((normal, center.dot(&normal)))
}

/// Falls from 1 to 0 at the limit.
fn fade(share: f32) -> f32 {
    (1.0 - share * share).max(0.0).powi(2)
}

/// How much a neighbour says about a surface that faces `normal`.
fn influence(other: &Spot, away: &Vector3<f32>, normal: &Vector3<f32>, reach: f32) -> f32 {
    let near = 1.0 - away.norm_squared() / (reach * reach);
    // Checked first, because most are too far away.
    if near <= 0.0 {
        return 0.0;
    }
    let same = 1.0 - (other.normal - normal).norm_squared() / (SAME_SIDE * SAME_SIDE);
    if same <= 0.0 {
        return 0.0;
    }
    other.weight * (near * same).powi(2)
}

/// The average direction of the neighbours on the same side of an edge.
fn direction(spot: &Spot, near: &[&[Spot]; 9], reach: f32) -> Vector3<f32> {
    let others = near.iter().copied().flatten();
    let sum: Vector3<f32> = others
        .map(|other| {
            let away = other.position - spot.position;
            other.normal * influence(other, &away, &spot.normal, reach)
        })
        .sum();
    sum.try_normalize(0.0).unwrap_or(spot.normal)
}

/// Whether two places are the same part of the surface, up to noise across it.
fn is_same_place(
    away: &Vector3<f32>,
    normal: &Vector3<f32>,
    other_normal: &Vector3<f32>,
    limit: f32,
) -> bool {
    let across = away.dot(normal);
    let along = (away.norm_squared() - across * across).max(0.0).sqrt();
    let is_same_side = other_normal.dot(normal) > 0.5;
    let is_same_layer = is_same_side && along < limit && across.abs() < LAYERS;
    is_same_layer || away.norm() < 0.5 * limit
}

/// Chooses evenly spread spots, from the best scan first. Where another scan is a
/// little off, its spots would make a second layer.
fn spread(spots: &[Spot], grid: &Grid, spacing: f32) -> Vec<usize> {
    let mut is_taken = vec![false; spots.len()];
    let mut chosen = Vec::new();
    let mut order: Vec<_> = (0..spots.len()).collect();
    order.par_sort_by(|a, b| spots[*b].trust.total_cmp(&spots[*a].trust));
    for i in order {
        if is_taken[i] {
            continue;
        }
        let spot = &spots[i];
        chosen.push(i);
        for j in grid.near(&spot.position).into_iter().flatten() {
            let other = &spots[j];
            let away = other.position - spot.position;
            is_taken[j] |= is_same_place(&away, &spot.normal, &other.normal, spacing);
        }
    }
    chosen
}

/// Moves a spot to the surface of its neighbours.
fn place(start: &Spot, spots: &[Spot], grid: &Grid, reach: f32) -> Option<Placed> {
    let near = grid.near(&start.position);
    let near = || near.iter().flat_map(|range| &spots[range.clone()]);
    let (mut position, mut normal) = (start.position, start.normal);
    let mut color = (Vector3::zeros(), 0.0);
    let mut to_scanner = Vector3::zeros();
    let mut support = 0.0;
    for round in 0..PLACE_ROUNDS {
        let limit = if round < WIDE_ROUNDS {
            reach
        } else {
            0.5 * reach
        };
        let mut total = 0.0;
        let mut distance = 0.0;
        let mut direction = Vector3::zeros();
        color = (Vector3::zeros(), 0.0);
        to_scanner = Vector3::zeros();
        for other in near() {
            let away = other.position - position;
            let weight = influence(other, &away, &normal, reach);
            if weight <= 0.0 {
                continue;
            }
            // Between both directions, which is exact on round surfaces. Either
            // one alone would make them thinner or thicker.
            let across = away.dot(&(other.normal + normal).normalize());
            let weight = weight * fade(across / limit);
            total += weight;
            distance += weight * across;
            direction += other.normal * weight;
            to_scanner += other.to_scanner * weight;
            if let Some(value) = other.color {
                color.0 += value * weight;
                color.1 += weight;
            }
        }
        if total <= 0.0 {
            return None;
        }
        position += normal * (distance / total);
        normal = direction.try_normalize(0.0)?;
        support = total;
    }
    let point = ColoredPoint {
        position: Point3::from(position),
        color: if color.1 > 0.0 {
            (color.0 / color.1).map(|v| v.round() as u8).into()
        } else {
            NO_COLOR
        },
        to_scanner: to_scanner.try_normalize(0.0)?,
    };
    Some(Placed {
        point,
        normal,
        support,
    })
}

/// Leaves out points that moving brought beside a better supported one.
fn without_doubles(mut points: Vec<Placed>, spacing: f32) -> Vec<ColoredPoint> {
    let limit = CLOSEST * spacing;
    let grid = Grid::sort(&mut points, limit.hypot(LAYERS), |p| {
        p.point.position.coords
    });
    let mut order: Vec<_> = (0..points.len()).collect();
    order.par_sort_by(|a, b| points[*b].support.total_cmp(&points[*a].support));
    let mut is_dropped = vec![false; points.len()];
    for i in order {
        if is_dropped[i] {
            continue;
        }
        let best = &points[i];
        for j in grid.near(&best.point.position.coords).into_iter().flatten() {
            let other = &points[j];
            let away = other.point.position - best.point.position;
            is_dropped[j] |= j != i && is_same_place(&away, &best.normal, &other.normal, limit);
        }
    }
    let points = points.into_iter().zip(is_dropped);
    let kept = points.filter(|(_, is_dropped)| !is_dropped);
    kept.map(|(placed, _)| placed.point).collect()
}

/// Leaves out small pieces that touch nothing else.
fn without_strays(mut points: Vec<ColoredPoint>, reach: f32) -> Vec<ColoredPoint> {
    let grid = Grid::sort(&mut points, reach, |p| p.position.coords);
    let mut piece = vec![usize::MAX; points.len()];
    let mut sizes = Vec::new();
    for start in 0..points.len() {
        if piece[start] != usize::MAX {
            continue;
        }
        let number = sizes.len();
        let mut size = 0;
        let mut waiting = vec![start];
        piece[start] = number;
        while let Some(i) = waiting.pop() {
            size += 1;
            let place = points[i].position;
            for j in grid.near(&place.coords).into_iter().flatten() {
                if piece[j] == usize::MAX && (points[j].position - place).norm() < reach {
                    piece[j] = number;
                    waiting.push(j);
                }
            }
        }
        sizes.push(size);
    }
    let points = points.into_iter().zip(piece);
    let kept = points.filter(|(_, piece)| sizes[*piece] >= MIN_PIECE);
    kept.map(|(point, _)| point).collect()
}

#[cfg(test)]
mod tests;
