//! Finds an object's own axes and zero point from its surface (story A-10).
//!
//! Flat faces show the directions they face, and walls show the direction they
//! run along. The axes are the three square directions that explain most of the
//! surface. Only the general method is shared with other programs, not code.

use std::collections::{BTreeMap, HashMap};

use nalgebra::{
    Isometry3, Matrix2, Matrix3, Matrix6, Point3, Rotation3, SymmetricEigen, Translation3,
    UnitQuaternion, Vector2, Vector3, Vector6,
};

use recon::PlaneFit;

use crate::Surface;
use crate::surface::{SPACING, Spot, thin};

/// Faces and walls may be this far off an axis, in degrees.
const TOLERANCE: f64 = 5.0;
/// Size of the groups of similar directions, about 2 degrees.
const GROUP: f64 = 0.04;
/// A direction that less of the surface faces is not a face of the object.
const MIN_FACE_DIRECTION: f64 = 0.03;
/// Walls must be at least this much of the surface to show an axis. On a ball,
/// 9% of the surface looks like walls along any direction.
const MIN_WALLS: f64 = 0.25;
/// Directions closer than this are one face direction, in degrees.
const SAME_DIRECTION: f64 = 10.0;
/// A wall shows only that an axis lies in its plane, a face shows the axis.
const WALL_VALUE: f64 = 0.5;
/// Between the spots for what needs many tries, in millimetres.
const COARSE_SPACING: f64 = 1.0;
/// Pieces further apart than one to two times this don't touch, in millimetres.
const GAP: f64 = 1.0;
/// Pieces with a smaller share of the largest one's points are strays. The four
/// corners of a profile are separate pieces too, but large ones.
const MIN_PIECE: f64 = 0.05;
const SETTLE_ROUNDS: usize = 12;
/// A flat face may be uneven by this much, in millimetres.
const FACE_THICKNESS: f64 = 1.0;
/// On a flat face, this share of what faces its way within the tolerance does so
/// within half of it. On the side of a rod it is only half, on a ball a quarter.
const MIN_FLATNESS: f64 = 0.7;
/// The object can stand on a face with this share of the surface.
const MIN_BASE: f64 = 0.01;
/// Sizes this similar are the same, so the present position decides.
const SAME_AREA: f64 = 0.9;
const SAME_LENGTH: f64 = 0.98;
/// Points beyond these shares of the length don't count for the size.
const ENDS: [f64; 2] = [0.001, 0.999];
/// Lines square to a round surface may miss the axis by this share of the
/// object's radius, because noise tilts small pieces by a degree or two.
const ROUND_TOLERANCE: f64 = 0.03;
/// This share of the sides must be round around one axis.
const MIN_ROUND: f64 = 0.6;

/// What the directions of the axes rest on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// Flat faces or straight walls.
    FacesAndWalls,
    /// A round shape without straight walls, such as a vase.
    RoundShape,
    /// Only how the points are spread, which is a guess.
    Spread,
}

/// What is at height zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// The flat face that the object stands on.
    Face,
    /// The lowest scanned points, because there is no flat face below.
    LowestPoints,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OwnAxes {
    /// Moves the points so that the object stands on z = 0, with its long side
    /// along x.
    pub motion: Isometry3<f64>,
    pub evidence: Evidence,
    /// The share of the surface that is square to an axis, from 0 to 1.
    pub faces: f64,
    /// The share that runs along an axis without being square to another.
    pub walls: f64,
    pub base: Base,
    /// Zero is on the axis of a round object, and not under its middle.
    pub is_round: bool,
}

/// The object without stray pieces beside it, which would change its size.
struct Shape {
    spots: Vec<Spot>,
    /// Fewer spots, for what needs many tries.
    coarse: Vec<Spot>,
    center: Point3<f64>,
    /// Typical distance from the centre, in millimetres.
    radius: f64,
}

impl Shape {
    fn new(surface: &Surface) -> Self {
        let spots = without_strays(&surface.spots);
        let count = spots.len() as f64;
        let sum: Vector3<f64> = spots.iter().map(|s| s.position.coords).sum();
        let center = Point3::from(sum / count);
        let spread = spots.iter().map(|s| (s.position - center).norm_squared());
        Self {
            radius: (spread.sum::<f64>() / count).sqrt(),
            coarse: thin(&spots, COARSE_SPACING, |s| s.position),
            center,
            spots,
        }
    }
}

/// Leaves out pieces that touch nothing and are small beside the largest one.
fn without_strays(spots: &[Spot]) -> Vec<Spot> {
    let cube = |s: &Spot| <[i32; 3]>::from(s.position.coords.map(|v| (v / GAP).floor() as i32));
    let mut cubes: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    for (index, spot) in spots.iter().enumerate() {
        cubes.entry(cube(spot)).or_default().push(index);
    }
    let mut pieces: Vec<Vec<usize>> = Vec::new();
    for spot in spots {
        let Some(mut piece) = cubes.remove(&cube(spot)) else {
            continue;
        };
        let mut waiting = vec![cube(spot)];
        while let Some([x, y, z]) = waiting.pop() {
            for i in 0..27 {
                let next = [x + i % 3 - 1, y + i / 3 % 3 - 1, z + i / 9 - 1];
                if let Some(found) = cubes.remove(&next) {
                    piece.extend(found);
                    waiting.push(next);
                }
            }
        }
        pieces.push(piece);
    }
    let largest = pieces.iter().map(Vec::len).max().unwrap_or(0) as f64;
    let kept = pieces
        .into_iter()
        .filter(|p| p.len() as f64 >= MIN_PIECE * largest);
    kept.flatten().map(|i| spots[i]).collect()
}

/// Pieces of surface that face almost the same way or exactly opposite.
struct Group {
    normal: Vector3<f64>,
    area: f64,
}

/// Three square directions.
type Axes = [Vector3<f64>; 3];

pub fn own_axes(surface: &Surface) -> OwnAxes {
    let shape = &Shape::new(surface);
    let spots = &shape.spots;
    let total: f64 = spots.iter().map(area).sum();
    let groups = groups(spots);
    let mut directions = face_directions(&groups, total);
    directions.extend(wall_direction(&groups, total));

    let best = candidates(&directions, shape)
        .into_iter()
        .map(|axes| (value(&axes, &groups), axes))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let (axes, evidence) = match best {
        Some((_, axes)) => (settle(axes, spots), Evidence::FacesAndWalls),
        None => match turning_direction(shape) {
            Some(axis) => {
                let side = outline_side(shape, &axis);
                (square_up(&axis, &side), Evidence::RoundShape)
            }
            None => (spread(shape), Evidence::Spread),
        },
    };
    let (faces, walls) = shares(&axes, &groups);
    stand(shape, &axes, total).into_result(evidence, faces / total, walls / total)
}

/// The area that a spot stands for, in square millimetres. One spot is kept per
/// cube, and a slanted surface goes through more cubes than a straight one.
fn area(spot: &Spot) -> f64 {
    SPACING * SPACING / spot.normal.lp_norm(1)
}

fn groups(spots: &[Spot]) -> Vec<Group> {
    let mut sums: BTreeMap<[i32; 3], (Vector3<f64>, f64)> = BTreeMap::new();
    for spot in spots {
        // The two sides of a plate belong together.
        let key = spot.normal.map(|v| (v / GROUP).round() as i32);
        let is_opposite = <[i32; 3]>::from(key) < [0; 3];
        let sign = if is_opposite { -1.0 } else { 1.0 };
        let key = if is_opposite { -key } else { key };
        let sum = sums.entry(key.into()).or_default();
        sum.0 += spot.normal * (sign * area(spot));
        sum.1 += area(spot);
    }
    let groups = sums.into_values().filter_map(|(sum, area)| {
        let normal = sum.try_normalize(0.0)?;
        Some(Group { normal, area })
    });
    groups.collect()
}

/// The directions that much of the surface faces, the largest first.
fn face_directions(groups: &[Group], total: f64) -> Vec<Vector3<f64>> {
    let limit = TOLERANCE.to_radians().cos();
    let facing = |direction: &Vector3<f64>| {
        let near = groups.iter().map(|g| (g, g.normal.dot(direction)));
        let near = near.filter(|(_, cosine)| cosine.abs() > limit);
        near.fold((Vector3::zeros(), 0.0), |(sum, area), (g, cosine)| {
            (sum + g.normal * (g.area * cosine.signum()), area + g.area)
        })
    };
    let mut peaks: Vec<_> = groups.iter().map(|g| facing(&g.normal)).collect();
    peaks.retain(|(_, area)| *area > MIN_FACE_DIRECTION * total);
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let same = SAME_DIRECTION.to_radians().cos();
    let mut directions: Vec<Vector3<f64>> = Vec::new();
    for (sum, _) in peaks {
        let direction = sum.normalize();
        if directions.iter().all(|d| d.dot(&direction).abs() < same) {
            directions.push(direction);
        }
    }
    directions
}

/// The direction that most walls run along.
fn wall_direction(groups: &[Group], total: f64) -> Option<Vector3<f64>> {
    let limit = TOLERANCE.to_radians().sin();
    let walls = |direction: &Vector3<f64>| {
        let along = groups
            .iter()
            .filter(|g| g.normal.dot(direction).abs() < limit);
        along.fold((Matrix3::zeros(), 0.0), |(squares, area), g| {
            (
                squares + g.normal * g.normal.transpose() * g.area,
                area + g.area,
            )
        })
    };
    let (squares, area) = half_ball()
        .map(|direction| walls(&direction))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if area < MIN_WALLS * total {
        return None;
    }
    let eigen = SymmetricEigen::new(squares);
    let mut sizes = eigen.eigenvalues;
    sizes.as_mut_slice().sort_by(f64::total_cmp);
    // Walls that all face one way run along every direction in their plane.
    let is_certain = sizes[1] > MIN_FACE_DIRECTION * total;
    let direction = eigen.eigenvectors.column(eigen.eigenvalues.imin());
    is_certain.then(|| direction.into_owned())
}

/// Directions about 3 degrees apart. Their opposites are left out.
fn half_ball() -> impl Iterator<Item = Vector3<f64>> {
    const COUNT: u32 = 2500;
    /// Turning by this angle at each step never lines points up.
    const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653;
    (0..COUNT).map(|i| {
        let z = (f64::from(i) + 0.5) / f64::from(COUNT);
        let around = f64::from(i) * GOLDEN_ANGLE;
        let level = (1.0 - z * z).sqrt();
        Vector3::new(level * around.cos(), level * around.sin(), z)
    })
}

/// Every way to make axes from two directions, or from one and the object's
/// outline seen along it.
fn candidates(directions: &[Vector3<f64>], shape: &Shape) -> Vec<Axes> {
    let limit = TOLERANCE.to_radians().sin();
    let mut candidates = Vec::new();
    for (i, first) in directions.iter().enumerate() {
        let others = directions[i + 1..].iter();
        let square: Vec<_> = others.filter(|d| d.dot(first).abs() < limit).collect();
        candidates.extend(square.into_iter().map(|second| square_up(first, second)));
        candidates.push(square_up(first, &outline_side(shape, first)));
    }
    candidates
}

/// The first direction stays, and the second one is turned as little as possible.
fn square_up(first: &Vector3<f64>, second: &Vector3<f64>) -> Axes {
    let third = first.cross(second).normalize();
    [*first, third.cross(first), third]
}

/// One side of the smallest rectangle around the object, seen along a direction.
fn outline_side(shape: &Shape, direction: &Vector3<f64>) -> Vector3<f64> {
    // The coarse level is exact enough for a rectangle.
    let spots = &shape.coarse;
    let start = any_square_to(direction);
    let other = direction.cross(&start);
    let side = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        start * cos + other * sin
    };
    let size = |degrees: f64| {
        let side = side(degrees);
        length(spots, &side) * length(spots, &direction.cross(&side))
    };
    let smallest = |angles: &mut dyn Iterator<Item = f64>| {
        let sizes = angles.map(|angle| (size(angle), angle));
        sizes
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0.0, |(_, angle)| angle)
    };
    let rough = smallest(&mut (0..45).map(|i| f64::from(i) * 2.0));
    side(smallest(
        &mut (-10..=10).map(|i| rough + f64::from(i) * 0.2),
    ))
}

fn any_square_to(direction: &Vector3<f64>) -> Vector3<f64> {
    let mut axis = Vector3::zeros();
    axis[direction.iamin()] = 1.0;
    direction.cross(&axis).normalize()
}

/// How much of the surface is square to an axis, and how much runs along one.
fn shares(axes: &Axes, groups: &[Group]) -> (f64, f64) {
    let (sin, cos) = TOLERANCE.to_radians().sin_cos();
    let (mut faces, mut walls) = (0.0, 0.0);
    for group in groups {
        let cosines = axes.map(|axis| group.normal.dot(&axis).abs());
        if cosines.iter().any(|c| *c > cos) {
            faces += group.area;
        } else if cosines.iter().any(|c| *c < sin) {
            walls += group.area;
        }
    }
    (faces, walls)
}

fn value(axes: &Axes, groups: &[Group]) -> f64 {
    let (faces, walls) = shares(axes, groups);
    faces + WALL_VALUE * walls
}

/// Turns the axes a little, until all faces and walls together fit best. Faces
/// that lean in opposite ways, as in a mould, are averaged.
fn settle(mut axes: Axes, spots: &[Spot]) -> Axes {
    let (sin, cos) = TOLERANCE.to_radians().sin_cos();
    for _ in 0..SETTLE_ROUNDS {
        let mut squares = Matrix3::zeros();
        let mut sum = Vector3::zeros();
        for spot in spots {
            let cosines = axes.map(|axis| spot.normal.dot(&axis));
            // Either way, the surface should be exactly along these axes.
            let is_face = cosines.iter().any(|c| c.abs() > cos);
            let value = if is_face { 1.0 } else { WALL_VALUE };
            for (axis, cosine) in axes.iter().zip(cosines) {
                let share = cosine / sin;
                if share.abs() < 1.0 {
                    let weight = area(spot) * value * (1.0 - share * share).powi(2);
                    let change = axis.cross(&spot.normal);
                    squares += change * change.transpose() * weight;
                    sum += change * (cosine * weight);
                }
            }
        }
        // Nothing holds a round object around its axis, so that turn stays zero.
        let limit = 1e-6 * squares.trace();
        let Ok(inverse) = squares.pseudo_inverse(limit) else {
            break;
        };
        let turn = Rotation3::new(-(inverse * sum));
        axes = axes.map(|axis| turn * axis);
        if turn.angle() < 1e-7 {
            break;
        }
    }
    axes
}

/// The axis around which the shape can turn without a change. A ball has many, so
/// it has no answer.
fn turning_direction(shape: &Shape) -> Option<Vector3<f64>> {
    /// Any other movement must change the shape this much more.
    const MIN_CONTRAST: f64 = 4.0;
    // How far each small movement, a turn and a shift, pushes the surface out.
    let mut squares = Matrix6::zeros();
    for spot in &shape.spots {
        let turn = (spot.position - shape.center).cross(&spot.normal) / shape.radius;
        let push = Vector6::from_iterator(turn.iter().chain(spot.normal.iter()).copied());
        squares += push * push.transpose() * area(spot);
    }
    let eigen = SymmetricEigen::new(squares);
    let easiest = eigen.eigenvalues.imin();
    let limit = MIN_CONTRAST * eigen.eigenvalues[easiest];
    let others = eigen.eigenvalues.iter().enumerate();
    let is_only_one = others
        .filter(|(i, _)| *i != easiest)
        .all(|(_, v)| *v > limit);
    let movement = eigen.eigenvectors.column(easiest);
    let axis = Vector3::new(movement[0], movement[1], movement[2]).try_normalize(0.1)?;
    (is_only_one && round_center(shape, &axis).is_some()).then_some(axis)
}

/// The directions in which the points are spread most and least.
fn spread(shape: &Shape) -> Axes {
    let squares = shape.spots.iter().map(|spot| {
        let away = spot.position - shape.center;
        away * away.transpose() * area(spot)
    });
    let vectors = SymmetricEigen::new(squares.sum::<Matrix3<f64>>()).eigenvectors;
    [0, 1, 2].map(|i| vectors.column(i).into_owned())
}

/// How the object stands on its axes.
struct Standing {
    motion: Isometry3<f64>,
    base: Base,
    is_round: bool,
}

impl Standing {
    fn into_result(self, evidence: Evidence, faces: f64, walls: f64) -> OwnAxes {
        OwnAxes {
            motion: self.motion,
            evidence,
            faces,
            walls,
            base: self.base,
            is_round: self.is_round,
        }
    }
}

/// Chooses which axis is up, which one is x, and where zero is.
fn stand(shape: &Shape, axes: &Axes, total: f64) -> Standing {
    let spots = &shape.spots;
    let round = axes.map(|axis| round_center(shape, &axis));
    let sides = [0, 1, 2].map(|i| [(i, axes[i]), (i, -axes[i])]);
    let sides = sides.as_flattened();

    // The sum of all directions is zero for a closed shape. Otherwise it is as
    // large as the hole and points away from it. The hole is usually where the
    // object stood on the plate.
    let open: Vector3<f64> = spots.iter().map(|s| s.normal * -area(s)).sum();
    let flat = sides.iter().map(|(_, side)| {
        let face = flat_face(spots, side);
        face.area + open.dot(side).max(0.0)
    });
    let flat: Vec<_> = flat.collect();
    let has_base = flat.iter().any(|area| *area > MIN_BASE * total);
    let scores: Vec<_> = if has_base {
        flat
    } else if round.iter().any(Option::is_some) {
        let upright = sides.iter().map(|(i, _)| f64::from(round[*i].is_some()));
        upright.collect()
    } else {
        // The flattest way to lie.
        let heights = sides.iter().map(|(_, side)| length(spots, side));
        heights.map(|height| 1.0 / height).collect()
    };
    let best = scores.iter().copied().fold(0.0, f64::max);
    let good = sides.iter().zip(&scores);
    let good = good.filter(|(_, score)| **score >= SAME_AREA * best);
    // Between equals, the object is turned as little as possible.
    let (index, down) = good
        .map(|(side, _)| *side)
        .min_by(|a, b| a.1.z.total_cmp(&b.1.z))
        .unwrap_or(sides[0]);

    // The object stands flat, even when the rest of its shape leans a little.
    let level = level_with_base(spots, &down, total);
    let (axes, down) = (&axes.map(|axis| level * axis), level * down);
    let z = -down;
    let x = forward(spots, &axes[(index + 1) % 3], &axes[(index + 2) % 3]);
    let y = z.cross(&x);
    let face = flat_face(spots, &down);
    let (height, base) = if face.area > MIN_BASE * total {
        (-face.offset, Base::Face)
    } else {
        (ends(spots, &z)[0], Base::LowestPoints)
    };
    let middle = |axis: &Vector3<f64>| ends(spots, axis).iter().sum::<f64>() / 2.0;
    let level = match round[index] {
        Some(center) => [center.coords.dot(&x), center.coords.dot(&y)],
        None => [middle(&x), middle(&y)],
    };
    let turn = Rotation3::from_matrix_unchecked(Matrix3::from_rows(&[
        x.transpose(),
        y.transpose(),
        z.transpose(),
    ]));
    Standing {
        motion: Isometry3::from_parts(
            Translation3::new(-level[0], -level[1], -height),
            UnitQuaternion::from_rotation_matrix(&turn),
        ),
        base,
        is_round: round[index].is_some(),
    }
}

/// The small turn that makes a direction exactly square to the flat face there.
fn level_with_base(spots: &[Spot], down: &Vector3<f64>, total: f64) -> Rotation3<f64> {
    const ROUNDS: usize = 5;
    let base = flat_face(spots, down);
    // A small face says less about the direction than the whole shape.
    if base.area < MIN_FACE_DIRECTION * total {
        return Rotation3::identity();
    }
    let limit = TOLERANCE.to_radians().cos();
    let on_base = spots.iter().filter(|s| {
        let offset = s.position.coords.dot(down);
        s.normal.dot(down) > limit && (offset - base.offset).abs() < FACE_THICKNESS / 2.0
    });
    let mut places: Vec<_> = on_base.map(|s| s.position).collect();
    let mut turn = Rotation3::identity();
    for _ in 0..ROUNDS {
        let Some(plane) = PlaneFit::new(&places) else {
            break;
        };
        let normal = plane.normal.into_inner();
        let outwards = normal * normal.dot(down).signum();
        turn = Rotation3::rotation_between(down, &outwards).unwrap_or(turn);
        // Rounded edges and noise would tilt the plane.
        let mut distances: Vec<_> = places.iter().map(|p| plane.distance(p)).collect();
        let middle = distances.len() / 2;
        let typical = *distances.select_nth_unstable_by(middle, f64::total_cmp).1;
        places.retain(|p| plane.distance(p) <= 4.0 * typical);
    }
    turn
}

/// The long side, pointing as close as possible to the present x.
fn forward(spots: &[Spot], a: &Vector3<f64>, b: &Vector3<f64>) -> Vector3<f64> {
    let lengths = [length(spots, a), length(spots, b)];
    let is_square = lengths[0].min(lengths[1]) > SAME_LENGTH * lengths[0].max(lengths[1]);
    let is_first = if is_square {
        a.x.abs() >= b.x.abs()
    } else {
        lengths[0] > lengths[1]
    };
    let side = if is_first { a } else { b };
    if side.x < 0.0 { -side } else { *side }
}

/// A bit of surface that faces about the right way.
struct Piece {
    /// Distance from zero along the face's direction.
    offset: f64,
    area: f64,
    /// The same area if it faces the right way closely, or none.
    straight: f64,
}

struct FlatFace {
    area: f64,
    /// Distance from zero along the face's direction.
    offset: f64,
}

/// The largest area at one height that faces this way, or none when it is
/// rounded. Separate feet count together, because the object can stand on them.
fn flat_face(spots: &[Spot], direction: &Vector3<f64>) -> FlatFace {
    let limit = TOLERANCE.to_radians().cos();
    let strict = (TOLERANCE / 2.0).to_radians().cos();
    let mut pieces: Vec<_> = spots
        .iter()
        .map(|s| (s, s.normal.dot(direction)))
        .filter(|(_, cosine)| *cosine > limit)
        .map(|(s, cosine)| Piece {
            offset: s.position.coords.dot(direction),
            area: area(s),
            straight: if cosine > strict { area(s) } else { 0.0 },
        })
        .collect();
    pieces.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    let mut best = FlatFace {
        area: 0.0,
        offset: 0.0,
    };
    let (mut start, mut area, mut straight, mut sum) = (0, 0.0, 0.0, 0.0);
    for piece in &pieces {
        area += piece.area;
        straight += piece.straight;
        sum += piece.offset * piece.area;
        while piece.offset - pieces[start].offset > FACE_THICKNESS {
            let left = &pieces[start];
            area -= left.area;
            straight -= left.straight;
            sum -= left.offset * left.area;
            start += 1;
        }
        if area > best.area && straight > MIN_FLATNESS * area {
            best = FlatFace {
                area,
                offset: sum / area,
            };
        }
    }
    best
}

/// Lowest and highest place along a direction, without a few last points.
fn ends(spots: &[Spot], direction: &Vector3<f64>) -> [f64; 2] {
    let places = spots.iter().map(|s| s.position.coords.dot(direction));
    let mut places: Vec<_> = places.collect();
    let last = places.len() - 1;
    ENDS.map(|share| {
        let index = (last as f64 * share).round() as usize;
        *places.select_nth_unstable_by(index, f64::total_cmp).1
    })
}

fn length(spots: &[Spot], direction: &Vector3<f64>) -> f64 {
    let [low, high] = ends(spots, direction);
    high - low
}

/// A point on the axis, when the object is round around this direction. Then
/// every line square to the surface meets the axis.
fn round_center(shape: &Shape, axis: &Vector3<f64>) -> Option<Point3<f64>> {
    /// Flatter pieces don't show where the axis is.
    const MIN_SLOPE: f64 = 0.3;
    const TRIES: usize = 500;
    let x = any_square_to(axis);
    let y = axis.cross(&x);
    // Seen along the axis, each surface line is `side · place = offset`.
    let lines = shape.coarse.iter().filter_map(|spot| {
        let normal = Vector2::new(spot.normal.dot(&x), spot.normal.dot(&y));
        let normal = normal.try_normalize(MIN_SLOPE)?;
        let side = Vector2::new(-normal.y, normal.x);
        let place = spot.position - shape.center;
        Some((side, side.dot(&Vector2::new(place.dot(&x), place.dot(&y)))))
    });
    let lines: Vec<_> = lines.collect();
    let tolerance = (ROUND_TOLERANCE * shape.radius).max(0.2);
    let near = |place: &Vector2<f64>| {
        let place = *place;
        lines
            .iter()
            .filter(move |(side, offset)| (side.dot(&place) - offset).abs() < tolerance)
    };
    let crossing = |attempt: usize| {
        // Always the same pairs, spread over the whole shape.
        let (a, b) = (
            lines.get(attempt * 7919 % lines.len())?,
            lines.get((attempt * 104_729 + lines.len() / 3) % lines.len())?,
        );
        let sides = Matrix2::from_rows(&[a.0.transpose(), b.0.transpose()]);
        if sides.determinant().abs() < 0.3 {
            return None;
        }
        Some(sides.try_inverse()? * Vector2::new(a.1, b.1))
    };
    if lines.is_empty() {
        return None;
    }
    let mut place = (0..TRIES)
        .filter_map(crossing)
        .max_by_key(|place| near(place).count())?;
    for _ in 0..5 {
        let mut squares = Matrix2::zeros();
        let mut sum = Vector2::zeros();
        for (side, offset) in near(&place) {
            squares += side * side.transpose();
            sum += side * *offset;
        }
        place = squares.try_inverse()? * sum;
    }
    let is_round = near(&place).count() as f64 >= MIN_ROUND * lines.len() as f64;
    is_round.then(|| shape.center + x * place.x + y * place.y)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;
    use crate::test_shapes::{Points, lump, surface, vase};

    /// Distance between made-up points, in millimetres.
    const STEP: f64 = 0.3;

    fn noise(seed: usize) -> f64 {
        ((seed * 7919) % 61) as f64 * 1e-3 - 0.03
    }

    /// A flat piece from a corner along two sides, facing `a` x `b`.
    fn sheet(points: &mut Points, corner: Vector3<f64>, a: Vector3<f64>, b: Vector3<f64>) {
        let normal = a.cross(&b).normalize();
        let steps = |side: &Vector3<f64>| (side.norm() / STEP).ceil() as usize;
        let (rows, columns) = (steps(&a), steps(&b));
        for i in 0..=rows {
            for j in 0..=columns {
                let place = corner + a * (i as f64 / rows as f64) + b * (j as f64 / columns as f64);
                let place = place + normal * noise(i * columns + j);
                points.push((Point3::from(place), normal));
            }
        }
    }

    /// A block around z, standing on zero.
    fn block(length: f64, width: f64, height: f64, has_bottom: bool) -> Points {
        let (x, y, z) = (
            Vector3::x() * length,
            Vector3::y() * width,
            Vector3::z() * height,
        );
        let low = -(x + y) / 2.0;
        let mut points = Points::new();
        sheet(&mut points, low + z, x, y);
        sheet(&mut points, low, x, z);
        sheet(&mut points, low, z, y);
        sheet(&mut points, low + y, z, x);
        sheet(&mut points, low + x, y, z);
        if has_bottom {
            sheet(&mut points, low, y, x);
        }
        points
    }

    /// Round around z, standing on zero.
    fn rod(radius: f64, height: f64, has_ends: bool) -> Points {
        let mut points = Points::new();
        let around = (TAU * radius / STEP) as usize;
        for i in 0..around {
            let angle = i as f64 / around as f64 * TAU;
            let normal = Vector3::new(angle.cos(), angle.sin(), 0.0);
            for j in 0..=(height / STEP) as usize {
                let place = normal * (radius + noise(i * 211 + j));
                points.push((
                    Point3::from(place + Vector3::z() * (j as f64 * STEP)),
                    normal,
                ));
            }
        }
        let steps = (radius / STEP) as i32;
        for (i, j) in (-steps..=steps).flat_map(|i| (-steps..=steps).map(move |j| (i, j))) {
            let place = Vector3::new(f64::from(i), f64::from(j), 0.0) * STEP;
            if has_ends && place.norm() < radius {
                points.push((Point3::from(place), -Vector3::z()));
                points.push((Point3::from(place + Vector3::z() * height), Vector3::z()));
            }
        }
        points
    }

    fn moved(points: &Points, motion: &Isometry3<f64>) -> Points {
        let moved = points.iter().map(|(p, d)| (motion * p, motion * d));
        moved.collect()
    }

    fn poses() -> [Isometry3<f64>; 4] {
        let pose =
            |turn: [f64; 3]| Isometry3::new(Vector3::new(40.0, -15.0, 60.0), Vector3::from(turn));
        [
            pose([0.0, 0.0, 0.4]),
            pose([0.7, -0.3, 1.1]),
            pose([2.9, 0.5, -0.2]),
            pose([0.0, 1.6, 0.9]),
        ]
    }

    /// The corners of the box around the points after finding their axes.
    fn found_box(points: &Points, found: &OwnAxes) -> [Vector3<f64>; 2] {
        let placed: Vec<_> = points.iter().map(|(p, _)| found.motion * p).collect();
        let corner = |choose: fn(f64, f64) -> f64, start| {
            let places = placed.iter().map(|p| p.coords);
            places.fold(Vector3::repeat(start), |a, b| a.zip_map(&b, choose))
        };
        [corner(f64::min, f64::MAX), corner(f64::max, f64::MIN)]
    }

    fn assert_box(points: &Points, found: &OwnAxes, expected: [[f64; 3]; 2]) {
        for (corner, expected) in found_box(points, found).iter().zip(expected) {
            let error = (corner - Vector3::from(expected)).abs().max();
            assert!(error < 0.1, "{corner} instead of {expected:?}: {found:?}");
        }
    }

    #[test]
    fn a_block_lies_on_its_largest_face_with_its_long_side_along_x() {
        for pose in poses() {
            // Standing on its smallest face at first.
            let points = moved(&block(15.0, 25.0, 40.0, true), &pose);
            let found = own_axes(&surface(&points));
            assert_box(&points, &found, [[-20.0, -12.5, 0.0], [20.0, 12.5, 15.0]]);
            assert_eq!(found.evidence, Evidence::FacesAndWalls);
            assert_eq!((found.base, found.is_round), (Base::Face, false));
            assert!(found.faces > 0.8, "{found:?}");
            // The faces themselves are straight, not only the corners.
            for (_, normal) in &points {
                let largest = (found.motion * normal).abs().max();
                assert!(largest > 0.05f64.to_radians().cos(), "{largest}");
            }
        }
    }

    #[test]
    fn a_scan_without_its_underside_is_not_turned_over() {
        let turn = Isometry3::rotation(Vector3::new(0.0, 0.0, 0.5));
        let points = moved(&block(40.0, 25.0, 15.0, false), &turn);
        let found = own_axes(&surface(&points));
        assert_box(&points, &found, [[-20.0, -12.5, 0.0], [20.0, 12.5, 15.0]]);
        assert_eq!(found.base, Base::LowestPoints);
        let up = found.motion * Vector3::z();
        assert!(up.z > 0.999, "{up}");
    }

    #[test]
    fn a_round_object_has_zero_on_its_axis() {
        for has_ends in [true, false] {
            for pose in poses() {
                let points = moved(&rod(12.0, 30.0, has_ends), &pose);
                let found = own_axes(&surface(&points));
                assert!(found.is_round, "{found:?}");
                assert_box(&points, &found, [[-12.0, -12.0, 0.0], [12.0, 12.0, 30.0]]);
            }
        }
    }

    #[test]
    fn a_boss_beside_the_middle_does_not_move_the_axis() {
        // A round object with an arm: the middle of its box is not its axis.
        let mut points = rod(12.0, 30.0, true);
        let arm = Isometry3::translation(17.0, 0.0, 10.0);
        points.extend(moved(&block(10.0, 6.0, 6.0, true), &arm));
        let found = own_axes(&surface(&points));
        assert!(found.is_round, "{found:?}");
        let axis = found.motion * Point3::origin();
        assert!(axis.coords.xy().norm() < 0.05, "{axis}");
    }

    #[test]
    fn shapes_without_faces_are_round_or_a_guess() {
        for pose in poses() {
            let found = own_axes(&surface(&moved(&vase(), &pose)));
            assert_eq!(found.evidence, Evidence::RoundShape, "{found:?}");
            assert!(found.is_round, "{found:?}");
            let axis = found.motion * (pose * Vector3::z());
            assert!(axis.z.abs() > 0.3f64.to_radians().cos(), "{axis}");
        }
        let found = own_axes(&surface(&lump()));
        assert_eq!(found.evidence, Evidence::Spread, "{found:?}");
        assert!(!found.is_round);
    }

    #[test]
    fn the_result_is_a_real_movement_and_stays_the_same() {
        let points = moved(&block(15.0, 25.0, 40.0, true), &poses()[1]);
        let first = own_axes(&surface(&points));
        let turn = first.motion.rotation.to_rotation_matrix();
        assert!((turn.matrix().determinant() - 1.0).abs() < 1e-9);
        let again = own_axes(&surface(&moved(&points, &first.motion)));
        assert!(again.motion.rotation.angle() < 1e-3, "{again:?}");
        assert!(again.motion.translation.vector.norm() < 0.05, "{again:?}");
    }

    #[test]
    fn the_base_lies_flat_under_a_leaning_shape() {
        // The upper block leans by 2 degrees and has the larger walls.
        let mut points = block(40.0, 30.0, 4.0, true);
        let lean = Isometry3::new(Vector3::z() * 5.0, Vector3::y() * 2f64.to_radians());
        points.extend(moved(&block(20.0, 20.0, 25.0, true), &lean));
        let found = own_axes(&surface(&points));
        let up = found.motion * Vector3::z();
        assert!(up.z > 0.05f64.to_radians().cos(), "{up}");
    }

    #[test]
    fn stray_pieces_do_not_move_zero() {
        let mut points = block(40.0, 25.0, 15.0, true);
        let far = Isometry3::translation(60.0, -30.0, 5.0);
        points.extend(moved(&block(2.0, 3.0, 3.0, true), &far));
        let found = own_axes(&surface(&points));
        let zero = found.motion * Point3::origin();
        assert!(zero.coords.norm() < 0.05, "{found:?}");
    }
}
