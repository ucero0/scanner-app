//! Puts an object on zero by the planes that it is symmetric about (story A-13). The
//! whole surface decides, so that a face that was scanned badly counts for little.
//!
//! The surface is mirrored, and the mirror image is fitted to the surface itself. The
//! true plane is halfway between the points and their images.

use nalgebra::{Isometry3, Matrix3, Point3, Rotation3, SVD, Translation3, UnitQuaternion, Vector3};
use rayon::prelude::*;
use thiserror::Error;

use crate::own_axes::{
    MIN_BASE, area, ends, flat_face, length, own_axes, quarter_turn_up, without_strays,
};
use crate::refine::{Fit, RESISTS};
use crate::surface::Spot;
use crate::{MIN_SUPPORT, Surface};

/// This much of the surface must have its mirror image in place.
const MIN_SHARED: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pose {
    /// On its largest flat face, as with [`own_axes`].
    Lying,
    /// With its longest side along z.
    Standing,
}

/// Where zero is along z.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeightZero {
    /// Where the object stands.
    Bottom,
    /// On the plane that it is symmetric about, if there is one. Otherwise at the
    /// bottom.
    SymmetryPlane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SymmetryOrigin {
    pub pose: Pose,
    pub height: HeightZero,
}

/// A plane that the object is symmetric about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mirror {
    /// The axis that is square to it: 0 for x, 1 for y and 2 for z.
    pub axis: usize,
    /// How much of the surface has its mirror image in place, from 0 to 1.
    pub shared: f64,
    /// Typical distance between the surface and its mirror image, in millimetres.
    pub error: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OnMirrors {
    /// Moves the points onto the coordinate planes.
    pub motion: Isometry3<f64>,
    /// At least one.
    pub mirrors: Vec<Mirror>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the part is not symmetric about a plane along its faces or its longest side")]
pub struct NotSymmetric;

struct Plane {
    normal: Vector3<f64>,
    offset: f64,
}

impl Plane {
    fn mirrored(&self, place: &Point3<f64>) -> Point3<f64> {
        place - self.normal * (2.0 * (place.coords.dot(&self.normal) - self.offset))
    }

    fn mirrored_direction(&self, direction: &Vector3<f64>) -> Vector3<f64> {
        direction - self.normal * (2.0 * direction.dot(&self.normal))
    }
}

/// Only planes near the object's own axes are found, and not those between them.
pub fn on_mirrors(surface: &Surface, origin: &SymmetryOrigin) -> Result<OnMirrors, NotSymmetric> {
    let spots = &without_strays(&surface.spots);
    let mut start = own_axes(surface).motion.rotation.to_rotation_matrix();
    if origin.pose == Pose::Standing {
        let lengths = [0, 1, 2].map(|axis| length(spots, &direction(&start, axis)));
        let longest = (0..3).max_by(|a, b| lengths[*a].total_cmp(&lengths[*b]));
        start = quarter_turn_up(longest.unwrap_or(2)) * start;
    }
    let found = (0..3).into_par_iter().filter_map(|axis| {
        let (plane, mirror) = find(surface, spots, &direction(&start, axis), axis)?;
        Some((plane, mirror))
    });
    let found: Vec<_> = found.collect();
    if found.is_empty() {
        return Err(NotSymmetric);
    }
    let turn = turn_onto(&found, &start);

    let mut zero =
        [0, 1, 2].map(|axis| ends(spots, &direction(&turn, axis)).iter().sum::<f64>() / 2.0);
    for (plane, mirror) in &found {
        zero[mirror.axis] = plane.offset;
    }
    let has_plane = found.iter().any(|(_, mirror)| mirror.axis == 2);
    if origin.height == HeightZero::Bottom || !has_plane {
        zero[2] = bottom(spots, &direction(&turn, 2));
    }
    let shift = Translation3::from(-Vector3::from(zero));
    Ok(OnMirrors {
        motion: Isometry3::from_parts(shift, UnitQuaternion::from_rotation_matrix(&turn)),
        mirrors: found.into_iter().map(|(_, mirror)| mirror).collect(),
    })
}

/// What becomes this axis.
fn direction(turn: &Rotation3<f64>, axis: usize) -> Vector3<f64> {
    turn.matrix().row(axis).transpose()
}

fn find(
    surface: &Surface,
    spots: &[Spot],
    normal: &Vector3<f64>,
    axis: usize,
) -> Option<(Plane, Mirror)> {
    // Without ends, a profile looks symmetric about any plane across it.
    let total: f64 = spots.iter().map(area).sum();
    let across = spots
        .iter()
        .filter(|s| s.normal.dot(normal).abs() > RESISTS);
    if across.map(area).sum::<f64>() < MIN_SUPPORT * total {
        return None;
    }
    let start = Plane {
        normal: *normal,
        offset: ends(spots, normal).iter().sum::<f64>() / 2.0,
    };
    let image = surface.changed(|spot| Spot {
        position: start.mirrored(&spot.position),
        normal: start.mirrored_direction(&spot.normal),
    });
    let fit = Fit::new(&image, surface, &Isometry3::identity()).finish(&image, surface);
    if fit.overlap < MIN_SHARED {
        return None;
    }
    // Mirroring and the small movement after it are together one mirror image again,
    // perhaps slid along the plane, which doesn't matter.
    let whole = |place: &Point3<f64>| fit.motion * start.mirrored(place);
    let turned = fit.motion.rotation * start.mirrored_direction(normal);
    let normal = (normal - turned).normalize();
    let halfway = nalgebra::center(&surface.center, &whole(&surface.center));
    let plane = Plane {
        offset: halfway.coords.dot(&normal),
        normal,
    };
    let mirror = Mirror {
        axis,
        shared: fit.overlap,
        error: fit.error,
    };
    Some((plane, mirror))
}

/// Turns the planes onto the coordinate planes. What they leave open stays as in
/// `start`.
fn turn_onto(found: &[(Plane, Mirror)], start: &Rotation3<f64>) -> Rotation3<f64> {
    if let [(plane, mirror)] = found {
        let back = Rotation3::rotation_between(&plane.normal, &direction(start, mirror.axis));
        return start * back.unwrap_or_else(Rotation3::identity);
    }
    // Together they are hardly ever exactly square, so each one gives way a little.
    let mut squares = Matrix3::zeros();
    for (plane, mirror) in found {
        let mut axis = Vector3::zeros();
        axis[mirror.axis] = 1.0;
        squares += axis * plane.normal.transpose();
    }
    let svd = SVD::new(squares, true, true);
    let (Some(u), Some(v_t)) = (svd.u, svd.v_t) else {
        return *start;
    };
    let mut signs = Vector3::repeat(1.0);
    signs[svd.singular_values.imin()] = (u * v_t).determinant().signum();
    Rotation3::from_matrix_unchecked(u * Matrix3::from_diagonal(&signs) * v_t)
}

fn bottom(spots: &[Spot], up: &Vector3<f64>) -> f64 {
    let total: f64 = spots.iter().map(area).sum();
    let face = flat_face(spots, &-up);
    if face.area > MIN_BASE * total {
        -face.offset
    } else {
        ends(spots, up)[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_shapes::{Points, block, lump, moved, poses, surface};

    /// Where the points are along each axis.
    fn found_box(points: &Points, found: &OnMirrors) -> [[f64; 2]; 3] {
        let placed: Vec<_> = points.iter().map(|(p, _)| found.motion * p).collect();
        [0, 1, 2].map(|axis| {
            let places = placed.iter().map(|p| p[axis]);
            let low = places.clone().fold(f64::MAX, f64::min);
            [low, places.fold(f64::MIN, f64::max)]
        })
    }

    fn assert_box(points: &Points, found: &OnMirrors, expected: [[f64; 2]; 3]) {
        let ends = found_box(points, found);
        for (found, expected) in ends.as_flattened().iter().zip(expected.as_flattened()) {
            assert!((found - expected).abs() < 0.1, "{ends:?}, not {expected:?}");
        }
    }

    const LYING: SymmetryOrigin = SymmetryOrigin {
        pose: Pose::Lying,
        height: HeightZero::Bottom,
    };

    #[test]
    fn a_block_lies_or_stands_on_its_symmetry_planes() {
        let standing = SymmetryOrigin {
            pose: Pose::Standing,
            ..LYING
        };
        let centered = SymmetryOrigin {
            height: HeightZero::SymmetryPlane,
            ..standing
        };
        for pose in poses() {
            let points = moved(&block(40.0, 25.0, 15.0, true), &pose);
            let surface = surface(&points);
            let found = on_mirrors(&surface, &LYING).unwrap();
            assert_eq!(found.mirrors.len(), 3);
            assert!(found.mirrors.iter().all(|m| m.shared > 0.95));
            assert_box(&points, &found, [[-20.0, 20.0], [-12.5, 12.5], [0.0, 15.0]]);
            for (origin, height) in [(standing, [0.0, 40.0]), (centered, [-20.0, 20.0])] {
                let found = on_mirrors(&surface, &origin).unwrap();
                let ends = found_box(&points, &found);
                assert!((ends[2][0] - height[0]).abs() < 0.1, "{ends:?}");
                assert!((ends[2][1] - height[1]).abs() < 0.1, "{ends:?}");
                for [low, high] in &ends[..2] {
                    assert!((low + high).abs() < 0.1, "{ends:?}");
                }
            }
        }
    }

    /// A slanted end is no reason to tilt the part.
    #[test]
    fn a_badly_scanned_end_does_not_turn_the_part() {
        let mut points = block(20.0, 20.0, 50.0, true);
        for (place, _) in &mut points {
            if place.z > 25.0 {
                place.z += 0.01 * place.x;
            }
        }
        let standing = SymmetryOrigin {
            pose: Pose::Standing,
            ..LYING
        };
        let found = on_mirrors(&surface(&points), &standing).unwrap();
        let up = found.motion.rotation * Vector3::z();
        let lean = up.z.abs().acos().to_degrees();
        assert!(lean < 0.1, "{lean} degrees");
    }

    #[test]
    fn a_profile_without_ends_has_no_plane_across_it() {
        let points = block(20.0, 14.0, 50.0, true);
        let walls = points
            .into_iter()
            .filter(|(_, normal)| normal.z.abs() < 0.5);
        let found = on_mirrors(&surface(&walls.collect()), &LYING).unwrap();
        assert_eq!(found.mirrors.len(), 2, "{found:?}");
    }

    #[test]
    fn a_lump_is_not_symmetric() {
        assert_eq!(on_mirrors(&surface(&lump()), &LYING), Err(NotSymmetric));
    }
}
