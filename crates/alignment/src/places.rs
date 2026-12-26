//! Lists every place where a scan fits, for parts that look the same from
//! several sides (story A-12). The plate helps: the part stood on it, so the face
//! that one scan can't see lies on the plate, and a scan of the part turned over
//! shows that face. This also holds a profile that could slide.

use nalgebra::{Isometry3, Matrix3, Point3, SymmetricEigen, Vector3};

use crate::refine::{self, Fit};
use crate::rough;
use crate::surface::Surface;
use crate::{AlignError, Alignment, MIN_OVERLAP, RIVAL_SHARE};

/// More places than for one certain result: a square profile alone has eight.
const PLACES: usize = 32;
/// Markers further from one plane than this, in millimetres, are not on a plate.
const MAX_UNEVEN: f64 = 0.5;
/// Markers closer to one line than this, in millimetres, don't show a plane.
const MIN_WIDTH: f64 = 5.0;
/// Points further below the plate than this, in millimetres, are impossible.
const BELOW: f64 = 1.0;
/// This share of points may still be there, because strays are.
const MAX_BELOW: f64 = 0.02;
/// The plate may be wrong by this much, in millimetres, before the real surface no
/// longer means the same place.
const MAX_PLATE_ERROR: f64 = 1.0;
/// Places closer together than this, in millimetres, are one.
const SAME_PLACE: f64 = 6.0;
/// The part stands the same way when its direction up differs by less than this,
/// as a cosine: about 25 degrees.
const SAME_UP: f64 = 0.9;

/// The plate that the part stood on.
#[derive(Debug, Clone, Copy)]
struct Plate {
    middle: Point3<f64>,
    /// Towards the part.
    up: Vector3<f64>,
}

impl Plate {
    /// `None` when the markers don't show a plate.
    fn new(markers: &[Point3<f64>], points: &[(Point3<f64>, Vector3<f64>)]) -> Option<Self> {
        if markers.len() < 3 || points.is_empty() {
            return None;
        }
        let count = markers.len() as f64;
        let middle = markers.iter().map(|m| m.coords).sum::<Vector3<f64>>() / count;
        let spread: Matrix3<f64> = markers
            .iter()
            .map(|m| (m.coords - middle) * (m.coords - middle).transpose())
            .sum();
        let eigen = SymmetricEigen::new(spread);
        let flattest = eigen.eigenvalues.imin();
        // Typical distances from the middle, the smallest one first.
        let mut widths = [0, 1, 2].map(|i| (eigen.eigenvalues[i].max(0.0) / count).sqrt());
        widths.sort_by(f64::total_cmp);
        if widths[0] > MAX_UNEVEN || widths[1] < MIN_WIDTH {
            return None;
        }
        let normal = eigen.eigenvectors.column(flattest).into_owned();
        let object = points.iter().map(|(p, _)| p.coords).sum::<Vector3<f64>>();
        let object = object / points.len() as f64;
        Some(Self {
            middle: Point3::from(middle),
            up: normal * normal.dot(&(object - middle)).signum(),
        })
    }

    fn height(&self, point: &Point3<f64>) -> f64 {
        (point - self.middle).dot(&self.up)
    }
}

type Points = Vec<(Point3<f64>, Vector3<f64>)>;

/// One or more scans in their places, with what the plate tells about them.
pub struct Standing {
    seen: Surface,
    /// Also has the faces that stood on the plate.
    whole: Surface,
    plates: Vec<Plate>,
}

impl Standing {
    /// Each scan has its points, with their directions to the scanner, and the
    /// markers on its plate. Scans without markers help with their shape only.
    pub fn new(scans: &[(Points, Vec<Point3<f64>>)]) -> Result<Self, AlignError> {
        let (mut all, mut below, mut plates) = (Points::new(), Points::new(), Vec::new());
        for (points, markers) in scans {
            all.extend(points);
            let Some(plate) = Plate::new(markers, points) else {
                continue;
            };
            // Too large where the part hangs over the plate, but the other scan has
            // nothing there, so it does no harm.
            below.extend(points.iter().map(|(p, _)| {
                let on_plate = p - plate.up * plate.height(p);
                (on_plate, -plate.up)
            }));
            plates.push(plate);
        }
        let seen = Surface::new(&all)?;
        all.extend(&below);
        Ok(Self {
            seen,
            whole: Surface::new(&all)?,
            plates,
        })
    }

    /// With the faces that stood on the plate.
    pub fn whole(self) -> Surface {
        self.whole
    }

    /// The part can't have been in the plate.
    fn is_above_plates(&self, other: &Surface, motion: &Isometry3<f64>) -> bool {
        self.plates.iter().all(|plate| {
            let is_below = |p: &Point3<f64>| plate.height(&(motion * p)) < -BELOW;
            let below = other.spots.iter().filter(|s| is_below(&s.position));
            (below.count() as f64) < MAX_BELOW * other.spots.len() as f64
        })
    }
}

/// How the part stood on the plate, compared with its first scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stance {
    Same,
    TurnedOver,
    OnItsSide,
    /// A scan has no markers of a plate.
    Unknown,
}

/// One of the places where a scan fits.
#[derive(Debug, Clone, PartialEq)]
pub struct PossiblePlace {
    pub fit: Alignment,
    pub stance: Stance,
    /// No scan before saw the part standing like this.
    is_new_stance: bool,
}

impl PossiblePlace {
    fn new(fit: Alignment, moved: &Standing, fixed: &Standing) -> Self {
        let up = moved.plates.first().map(|plate| fit.motion * plate.up);
        let likeness = |plate: &Plate| up.map(|up| up.dot(&plate.up));
        let stance = match fixed.plates.first().and_then(likeness) {
            None => Stance::Unknown,
            Some(same) if same > SAME_UP => Stance::Same,
            Some(same) if same < -SAME_UP => Stance::TurnedOver,
            Some(_) => Stance::OnItsSide,
        };
        let is_known = |plate| likeness(plate).is_none_or(|same| same > SAME_UP);
        Self {
            fit,
            stance,
            is_new_stance: !fixed.plates.iter().any(is_known),
        }
    }
}

/// Every place where `moved` fits `fixed` about equally well. Those where the part
/// stands in a new way come first, because that is why it is scanned again.
pub fn places(moved: &Standing, fixed: &Standing) -> Result<Vec<PossiblePlace>, AlignError> {
    let mut fits: Vec<Fit> = Vec::new();
    for fit in rough::places(&moved.whole, &fixed.whole, PLACES) {
        if !fits.iter().any(|f| f.is_same_place(&fit, &moved.whole)) {
            fits.push(fit);
        }
    }
    let mut found: Vec<Alignment> = Vec::new();
    let mut worse: Option<Alignment> = None;
    for fit in fits {
        let fit = fit_exactly(&fit, moved, fixed);
        let is_possible = fixed.is_above_plates(&moved.seen, &fit.motion)
            && moved.is_above_plates(&fixed.seen, &fit.motion.inverse());
        if is_possible && fit.overlap >= MIN_OVERLAP && !fit.can_slide() {
            found.push(fit);
        } else if worse.as_ref().is_none_or(|w| w.overlap < fit.overlap) {
            worse = Some(fit);
        }
    }
    if found.is_empty() {
        return Err(match worse {
            None => AlignError::TooFewPoints,
            Some(fit) if fit.can_slide() => AlignError::CanSlide(Box::new(fit)),
            Some(fit) => AlignError::TooLittleShared(Box::new(fit)),
        });
    }
    let best = found.iter().map(|fit| fit.overlap).fold(0.0, f64::max);
    found.retain(|fit| fit.overlap > RIVAL_SHARE * best);
    // A profile can stop a bit too early while it slides along itself. The stop that
    // is held best is the right one.
    found.sort_by(|a, b| b.support.total_cmp(&a.support));
    let mut apart: Vec<Alignment> = Vec::new();
    for fit in found {
        let is_near = |other: &Alignment| distance(&fit, other, &moved.seen) < SAME_PLACE;
        if !apart.iter().any(is_near) {
            apart.push(fit);
        }
    }
    apart.sort_by(|a, b| b.overlap.total_cmp(&a.overlap));
    let places = apart.into_iter();
    let mut places: Vec<_> = places
        .map(|fit| PossiblePlace::new(fit, moved, fixed))
        .collect();
    places.sort_by_key(|place| !place.is_new_stance);
    Ok(places)
}

/// By what was really seen, if that holds the part. Otherwise the plate helps.
fn fit_exactly(start: &Fit, moved: &Standing, fixed: &Standing) -> Alignment {
    let whole = start.finish(&moved.whole, &fixed.whole);
    let seen = Fit::new(&moved.seen, &fixed.seen, &whole.motion).finish(&moved.seen, &fixed.seen);
    if !seen.can_slide() && distance(&whole, &seen, &moved.seen) < MAX_PLATE_ERROR {
        return seen;
    }
    Alignment {
        support: whole.support,
        ..refine::measure(&moved.seen, &fixed.seen, whole.motion)
    }
}

/// About how far apart both places are, in millimetres.
fn distance(one: &Alignment, other: &Alignment, moved: &Surface) -> f64 {
    let turn = one.motion.rotation.angle_to(&other.motion.rotation);
    let shift = (one.motion * moved.center - other.motion * moved.center).norm();
    turn * moved.radius + shift
}

#[cfg(test)]
mod tests {
    use nalgebra::{Translation3, UnitQuaternion};

    use super::*;
    use crate::align;
    use crate::test_shapes::{lump, twofold};

    const HEIGHT: f64 = 40.0;

    /// What a scanner sees of a square bar that stands on the plate: not the lowest
    /// millimetre, and not the face it stands on.
    fn bar() -> Points {
        let mut points = Points::new();
        let steps = |length: f64| (0..=(length / 0.4) as i32).map(|i| f64::from(i) * 0.4);
        for x in steps(20.0) {
            for y in steps(20.0) {
                let top = Point3::new(x - 10.0, y - 10.0, HEIGHT);
                points.push((top, Vector3::z()));
            }
            for z in steps(HEIGHT - 1.0) {
                let (x, z) = (x - 10.0, z + 1.0);
                points.push((Point3::new(x, -10.0, z), -Vector3::y()));
                points.push((Point3::new(x, 10.0, z), Vector3::y()));
                points.push((Point3::new(-10.0, x, z), -Vector3::x()));
                points.push((Point3::new(10.0, x, z), Vector3::x()));
            }
        }
        points
    }

    fn plate() -> Vec<Point3<f64>> {
        let marker = |i: i32| {
            let (angle, reach) = (f64::from(i) * 2.4, 35.0 + f64::from(i * i % 37));
            Point3::new(reach * angle.cos(), reach * angle.sin(), 0.0)
        };
        (0..12).map(marker).collect()
    }

    fn standing(points: Points, markers: Vec<Point3<f64>>) -> Standing {
        Standing::new(&[(points, markers)]).unwrap()
    }

    /// Where the part lay in the second scan, seen from the first one.
    fn turned_over() -> Isometry3<f64> {
        Translation3::new(7.0, -4.0, HEIGHT)
            * UnitQuaternion::from_scaled_axis(Vector3::z() * 0.4)
            * UnitQuaternion::from_scaled_axis(Vector3::x() * std::f64::consts::PI)
    }

    #[test]
    fn a_bar_that_was_turned_over_fits_in_eight_places() {
        let (first, second) = (standing(bar(), plate()), standing(bar(), plate()));
        assert!(align(&second.seen, &first.seen).is_err(), "not certain");
        let found = places(&second, &first).unwrap();
        let stances: Vec<_> = found.iter().map(|place| place.stance).collect();
        let expected = [[Stance::TurnedOver; 4], [Stance::Same; 4]].concat();
        assert_eq!(stances, expected, "{found:?}");
        // Together they are one whole bar: no gap at either end and none too long.
        for place in &found {
            let top = place.fit.motion * Point3::new(0.0, 0.0, HEIGHT);
            let expected = match place.stance {
                Stance::TurnedOver => Point3::origin(),
                _ => Point3::new(0.0, 0.0, HEIGHT),
            };
            assert!((top - expected).norm() < 0.05, "{top}");
        }
    }

    #[test]
    fn without_a_plate_the_shape_alone_gives_the_places() {
        let away = turned_over();
        let moved = twofold()
            .iter()
            .map(|(p, d)| (away * p, away * d))
            .collect();
        let found = places(
            &standing(moved, Vec::new()),
            &standing(twofold(), Vec::new()),
        );
        let found = found.unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|place| place.stance == Stance::Unknown));
        let errors = found.iter().map(|place| {
            let there = place.fit.motion * away;
            (there * Point3::new(20.0, 5.0, 3.0) - Point3::new(20.0, 5.0, 3.0)).norm()
        });
        let best = errors.fold(f64::INFINITY, f64::min);
        assert!(best < 0.02, "{best}");
    }

    #[test]
    fn an_uneven_part_has_only_one_place() {
        let up = Translation3::new(0.0, 0.0, 30.0);
        let points: Points = lump().iter().map(|(p, d)| (up * p, *d)).collect();
        let found = places(
            &standing(points.clone(), plate()),
            &standing(points, plate()),
        );
        assert_eq!(found.unwrap().len(), 1);
    }

    #[test]
    fn only_flat_and_wide_markers_are_a_plate() {
        let points = bar();
        assert!(Plate::new(&plate(), &points).is_some());
        assert!(Plate::new(&plate()[..2], &points).is_none());
        let line: Vec<_> = (0..9)
            .map(|i| Point3::new(f64::from(i), 0.0, 0.0))
            .collect();
        assert!(Plate::new(&line, &points).is_none());
        let mut uneven = plate();
        uneven[3].z += 9.0;
        assert!(Plate::new(&uneven, &points).is_none());
        let found = Plate::new(&plate(), &points).unwrap();
        assert!(found.up.z > 0.99);
    }
}
