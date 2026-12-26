//! Puts an object on the coordinate planes by faces that the user chose (story
//! A-13). The first face decides what is square to it, the second one stops the
//! object from turning on it, and zero follows from what is left.

use nalgebra::{Isometry3, Matrix3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};
use recon::PlaneFit;
use thiserror::Error;

use crate::Surface;
use crate::own_axes::{area, ends, without_strays};
use crate::surface::Spot;

/// A chosen place may be this far from the surface, in millimetres.
const REACH: f64 = 2.0;
/// The first piece that shows the direction, in millimetres around the place.
const FIRST_RADIUS: f64 = 1.5;
/// In the first piece, directions differ more than on a whole face, in degrees.
const FIRST_TOLERANCE: f64 = 15.0;
/// The face is followed outwards in steps. A direction from a small piece is not
/// exact enough to find the far end of a long face.
const RADII: [f64; 6] = [3.0, 6.0, 12.0, 25.0, 50.0, f64::INFINITY];
/// Each step is repeated until the plane stays, but not more often than this.
const ROUNDS: usize = 20;
/// What is this close to the plane belongs to the face, in millimetres.
const THICKNESS: f64 = 0.2;
/// Surface that faces further away doesn't belong to the face, in degrees. Noise turns
/// single spots of a small face by this much.
const SAME_WAY: f64 = 15.0;
/// Smaller faces don't show a direction, in square millimetres.
const MIN_AREA: f64 = 4.0;
/// A face is round when more of its change in direction follows from the place. Faces
/// of a real profile reached 0.04, and round ones and rounded edges at least 0.5.
const MAX_BEND: f64 = 0.3;
/// Two faces that are closer to parallel than this don't stop the turn, in degrees.
const MIN_ANGLE: f64 = 20.0;

/// Which side of the object a face becomes. It looks that way, and lies on the
/// coordinate plane that is square to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceSide {
    Bottom,
    Top,
    Front,
    Back,
    Left,
    Right,
}

impl FaceSide {
    pub const ALL: [Self; 6] = [
        Self::Bottom,
        Self::Top,
        Self::Front,
        Self::Back,
        Self::Left,
        Self::Right,
    ];

    /// The axis that is square to it: 0 for x, 1 for y and 2 for z.
    pub fn axis(self) -> usize {
        match self {
            Self::Left | Self::Right => 0,
            Self::Front | Self::Back => 1,
            Self::Bottom | Self::Top => 2,
        }
    }

    fn outwards(self) -> Vector3<f64> {
        let sign = match self {
            Self::Bottom | Self::Front | Self::Left => -1.0,
            Self::Top | Self::Back | Self::Right => 1.0,
        };
        let mut direction = Vector3::zeros();
        direction[self.axis()] = sign;
        direction
    }
}

/// A place on a flat face, and what that face becomes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChosenFace {
    pub place: Point3<f64>,
    pub side: FaceSide,
}

/// Where zero is along the two axes that the first face leaves open. It is always
/// on the first face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zero {
    /// In the middle of the object.
    Middle,
    /// On the second face, and on a third one if there is a place on it. Without
    /// them it is in the middle.
    Faces(Option<Point3<f64>>),
    /// Level with this place.
    At(Point3<f64>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceOrigin {
    pub first: ChosenFace,
    /// Without it, the object is turned as little as possible.
    pub second: Option<ChosenFace>,
    pub zero: Zero,
}

/// A flat face as it was found around a chosen place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoundFace {
    /// In square millimetres.
    pub area: f64,
    /// Typical distance of its points from a plane, in millimetres.
    pub flatness: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OnFaces {
    /// Moves the points onto the coordinate planes.
    pub motion: Isometry3<f64>,
    /// In the order in which they were chosen.
    pub faces: Vec<FoundFace>,
    /// Between the first two faces, in degrees. It shows whether they are square.
    pub angle: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FaceError {
    #[error("face {0} was not found; click it again, on the part")]
    NotOnSurface(usize),
    #[error("the part is not flat at face {0}; click the middle of a flat face")]
    NotFlat(usize),
    #[error("the first two faces are parallel; choose a second one that is square to the first")]
    Parallel,
    #[error("two faces can't be on the same plane; choose another side for one of them")]
    SamePlane,
    #[error("the third face is not square to the first two")]
    ThirdNotSquare,
}

pub fn on_faces(surface: &Surface, origin: &FaceOrigin) -> Result<OnFaces, FaceError> {
    let spots = &without_strays(&surface.spots);
    let first = Face::at(spots, &origin.first.place).map_err(|e| e.of(1))?;
    let mut faces = vec![first.found];
    let up = origin.first.side;
    let mut second = None;
    if let Some(chosen) = origin.second {
        if chosen.side.axis() == up.axis() {
            return Err(FaceError::SamePlane);
        }
        let face = Face::at(spots, &chosen.place).map_err(|e| e.of(2))?;
        faces.push(face.found);
        second = Some((face, chosen.side));
    }
    let angle = second.as_ref().map(|(face, _)| {
        let cosine = first.outwards.dot(&face.outwards).clamp(-1.0, 1.0);
        cosine.acos().to_degrees()
    });
    if angle.is_some_and(|angle| angle.min(180.0 - angle) < MIN_ANGLE) {
        return Err(FaceError::Parallel);
    }
    let turn = match &second {
        Some((face, side)) => turn_onto([&first.outwards, &face.outwards], [up, *side]),
        None => smallest_turn(&first.outwards, &up.outwards()),
    };

    let middle = |axis: usize| {
        let direction = turn.inverse() * unit(axis);
        ends(spots, &direction).iter().sum::<f64>() / 2.0
    };
    let mut zero = [0, 1, 2].map(middle);
    let height = |place: &Point3<f64>, axis: usize| (turn * place)[axis];
    match origin.zero {
        Zero::Middle => {}
        Zero::At(place) => zero = [0, 1, 2].map(|axis| height(&place, axis)),
        Zero::Faces(third) => {
            if let Some((face, side)) = &second {
                zero[side.axis()] = height(&face.center, side.axis());
                if let Some(place) = third {
                    let third = Face::at(spots, &place).map_err(|e| e.of(3))?;
                    let axis = 3 - up.axis() - side.axis();
                    let limit = MIN_ANGLE.to_radians().cos();
                    if (turn * third.outwards)[axis].abs() < limit {
                        return Err(FaceError::ThirdNotSquare);
                    }
                    faces.push(third.found);
                    zero[axis] = height(&third.center, axis);
                }
            }
        }
    }
    zero[up.axis()] = height(&first.center, up.axis());
    let shift = Translation3::from(-Vector3::from(zero));
    Ok(OnFaces {
        motion: Isometry3::from_parts(shift, UnitQuaternion::from_rotation_matrix(&turn)),
        faces,
        angle,
    })
}

fn unit(axis: usize) -> Vector3<f64> {
    let mut direction = Vector3::zeros();
    direction[axis] = 1.0;
    direction
}

/// The first direction gets exactly onto its side, the second as close as possible.
/// They must not be parallel.
fn turn_onto(from: [&Vector3<f64>; 2], onto: [FaceSide; 2]) -> Rotation3<f64> {
    let frame = |first: &Vector3<f64>, second: &Vector3<f64>| {
        let third = first.cross(second).normalize();
        Matrix3::from_columns(&[*first, third.cross(first), third])
    };
    let onto = onto.map(FaceSide::outwards);
    let turn = frame(&onto[0], &onto[1]) * frame(from[0], from[1]).transpose();
    Rotation3::from_matrix_unchecked(turn)
}

fn smallest_turn(from: &Vector3<f64>, onto: &Vector3<f64>) -> Rotation3<f64> {
    Rotation3::rotation_between(from, onto).unwrap_or_else(|| {
        // Exactly opposite, so any axis square to it does. This one is x or z.
        let axis = if onto.x == 0.0 {
            Vector3::x_axis()
        } else {
            Vector3::z_axis()
        };
        Rotation3::from_axis_angle(&axis, std::f64::consts::PI)
    })
}

enum NoFace {
    NotOnSurface,
    NotFlat,
}

impl NoFace {
    fn of(self, number: usize) -> FaceError {
        match self {
            Self::NotOnSurface => FaceError::NotOnSurface(number),
            Self::NotFlat => FaceError::NotFlat(number),
        }
    }
}

struct Face {
    center: Point3<f64>,
    outwards: Vector3<f64>,
    found: FoundFace,
}

impl Face {
    /// All flat surface in one plane with the place. Pieces beside it count too, such
    /// as the two sides of a slot, because together they show the direction better.
    fn at(spots: &[Spot], place: &Point3<f64>) -> Result<Self, NoFace> {
        let away = |spot: &Spot| (spot.position - place).norm();
        let nearest = spots.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        let nearest = nearest.filter(|spot| away(spot) < REACH);
        let nearest = nearest.ok_or(NoFace::NotOnSurface)?;

        let limit = FIRST_TOLERANCE.to_radians().cos();
        let around = spots.iter().filter(|spot| {
            (spot.position - nearest.position).norm() < FIRST_RADIUS
                && spot.normal.dot(&nearest.normal) > limit
        });
        let around: Vec<_> = around.collect();
        let mut plane = Plane::fit(&around, &nearest.normal).ok_or(NoFace::NotFlat)?;
        let mut members = around;
        for radius in RADII {
            for _ in 0..ROUNDS {
                let near = spots.iter().filter(|spot| away(spot) < radius);
                members = near.filter(|spot| plane.has(spot)).collect();
                let before = plane.outwards;
                plane = Plane::fit(&members, &before).ok_or(NoFace::NotFlat)?;
                if plane.outwards.angle(&before) < 1e-5 {
                    break;
                }
            }
        }

        let total: f64 = members.iter().map(|spot| area(spot)).sum();
        if total < MIN_AREA || plane.bend(&members) > MAX_BEND {
            return Err(NoFace::NotFlat);
        }
        let squares = members.iter().map(|spot| plane.height(spot).powi(2));
        let flatness = (squares.sum::<f64>() / members.len() as f64).sqrt();
        Ok(Self {
            center: plane.center,
            outwards: plane.outwards,
            found: FoundFace {
                area: total,
                flatness,
            },
        })
    }
}

struct Plane {
    center: Point3<f64>,
    outwards: Vector3<f64>,
}

impl Plane {
    fn fit(spots: &[&Spot], outwards: &Vector3<f64>) -> Option<Self> {
        let places: Vec<_> = spots.iter().map(|spot| spot.position).collect();
        let plane = PlaneFit::new(&places)?;
        let normal = plane.normal.into_inner();
        Some(Self {
            center: plane.center,
            outwards: normal * normal.dot(outwards).signum(),
        })
    }

    fn height(&self, spot: &Spot) -> f64 {
        (spot.position - self.center).dot(&self.outwards)
    }

    /// How much of the change in direction follows from the place, from 0 to 1. On a
    /// round surface it is most of it, but noise on a flat one is the same everywhere.
    fn bend(&self, spots: &[&Spot]) -> f64 {
        let across = |v: Vector3<f64>| v - self.outwards * v.dot(&self.outwards);
        let count = spots.len() as f64;
        let leans = spots.iter().map(|spot| across(spot.normal));
        let mean = leans.clone().sum::<Vector3<f64>>() / count;
        let (mut places, mut both, mut total) = (Matrix3::zeros(), Matrix3::zeros(), 0.0);
        for (spot, lean) in spots.iter().zip(leans) {
            let place = across(spot.position - self.center);
            let lean = lean - mean;
            places += place * place.transpose();
            both += lean * place.transpose();
            total += lean.norm_squared();
        }
        // Nothing is spread out along the direction of the face.
        let limit = 1e-9 * places.trace();
        let explained = places.pseudo_inverse(limit);
        let explained =
            explained.map_or(0.0, |inverse| (both * inverse * both.transpose()).trace());
        if total > 0.0 { explained / total } else { 0.0 }
    }

    fn has(&self, spot: &Spot) -> bool {
        let limit = SAME_WAY.to_radians().cos();
        self.height(spot).abs() < THICKNESS && spot.normal.dot(&self.outwards) > limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_shapes::{block, moved, poses, rod, surface};

    /// 30 x 20 x 10 mm, standing on zero under its middle.
    fn places() -> [(FaceSide, Point3<f64>); 6] {
        [
            (FaceSide::Bottom, Point3::new(4.0, 3.0, 0.0)),
            (FaceSide::Top, Point3::new(-4.0, 3.0, 10.0)),
            (FaceSide::Front, Point3::new(4.0, -10.0, 5.0)),
            (FaceSide::Back, Point3::new(4.0, 10.0, 5.0)),
            (FaceSide::Left, Point3::new(-15.0, 3.0, 5.0)),
            (FaceSide::Right, Point3::new(15.0, 3.0, 5.0)),
        ]
    }

    fn face(side: FaceSide, pose: &Isometry3<f64>) -> ChosenFace {
        let (_, place) = places().into_iter().find(|(s, _)| *s == side).unwrap();
        ChosenFace {
            place: pose * place,
            side,
        }
    }

    /// Where the block's own places end up.
    fn assert_moves(found: &OnFaces, pose: &Isometry3<f64>, shift: [f64; 3]) {
        for (side, place) in places() {
            let end = found.motion * pose * place;
            let error = end - (place + Vector3::from(shift));
            assert!(error.norm() < 0.05, "{side:?} is off by {error}");
        }
    }

    #[test]
    fn two_faces_and_the_middle_put_the_block_back() {
        for pose in poses() {
            let surface = surface(&moved(&block(30.0, 20.0, 10.0, true), &pose));
            for (first, _) in places() {
                for (second, _) in places() {
                    let origin = FaceOrigin {
                        first: face(first, &pose),
                        second: Some(face(second, &pose)),
                        zero: Zero::Middle,
                    };
                    let found = on_faces(&surface, &origin);
                    if first.axis() == second.axis() {
                        assert_eq!(found, Err(FaceError::SamePlane));
                        continue;
                    }
                    let found = found.unwrap();
                    // The first face is on zero, and the block is centred otherwise.
                    let place = face(first, &Isometry3::identity()).place;
                    let mut shift = [0.0, 0.0, -5.0];
                    shift[first.axis()] = -place[first.axis()];
                    assert_moves(&found, &pose, shift);
                    assert!((found.angle.unwrap() - 90.0).abs() < 0.1);
                    assert!(found.faces.iter().all(|f| f.flatness < 0.03));
                }
            }
        }
    }

    #[test]
    fn zero_is_in_a_corner_or_at_a_place() {
        let pose = poses()[1];
        let surface = surface(&moved(&block(30.0, 20.0, 10.0, true), &pose));
        let origin = |zero| FaceOrigin {
            first: face(FaceSide::Bottom, &pose),
            second: Some(face(FaceSide::Front, &pose)),
            zero,
        };
        let left = face(FaceSide::Left, &pose).place;
        for (zero, shift) in [
            (Zero::Faces(Some(left)), [15.0, 10.0, 0.0]),
            (Zero::Faces(None), [0.0, 10.0, 0.0]),
            // Its height is that of the first face.
            (
                Zero::At(pose * Point3::new(5.0, 6.0, 10.0)),
                [-5.0, -6.0, 0.0],
            ),
        ] {
            assert_moves(&on_faces(&surface, &origin(zero)).unwrap(), &pose, shift);
        }
        let top = face(FaceSide::Top, &pose).place;
        let wrong = on_faces(&surface, &origin(Zero::Faces(Some(top))));
        assert_eq!(wrong, Err(FaceError::ThirdNotSquare));
    }

    #[test]
    fn any_face_can_become_any_side() {
        let rest = Isometry3::identity();
        let surface = surface(&block(30.0, 20.0, 10.0, true));
        let origin = |side| FaceOrigin {
            first: ChosenFace {
                side,
                ..face(FaceSide::Bottom, &rest)
            },
            second: None,
            zero: Zero::Middle,
        };
        let turned = |side| on_faces(&surface, &origin(side)).unwrap().motion.rotation;
        assert!(turned(FaceSide::Bottom).angle() < 1e-3, "nothing to turn");
        for side in FaceSide::ALL {
            let outwards = turned(side) * -Vector3::z();
            assert!((outwards - side.outwards()).norm() < 1e-3, "{side:?}");
        }
    }

    #[test]
    fn wrong_places_are_refused() {
        let rest = Isometry3::identity();
        let shape = surface(&block(30.0, 20.0, 10.0, true));
        let mut origin = FaceOrigin {
            first: face(FaceSide::Bottom, &rest),
            second: Some(ChosenFace {
                side: FaceSide::Front,
                ..face(FaceSide::Top, &rest)
            }),
            zero: Zero::Middle,
        };
        assert_eq!(on_faces(&shape, &origin), Err(FaceError::Parallel));
        origin.first.place.z = -30.0;
        assert_eq!(on_faces(&shape, &origin), Err(FaceError::NotOnSurface(1)));

        let round = surface(&rod(10.0, 30.0, true));
        let on_wall = FaceOrigin {
            first: ChosenFace {
                place: Point3::new(10.0, 0.0, 15.0),
                side: FaceSide::Bottom,
            },
            second: None,
            zero: Zero::Middle,
        };
        assert_eq!(on_faces(&round, &on_wall), Err(FaceError::NotFlat(1)));
    }
}
