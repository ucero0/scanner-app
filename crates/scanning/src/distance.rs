//! How far away the object is, and which distances are kept (story U-04). The
//! error grows with the square of the distance.

use std::ops::RangeInclusive;

use calibration::Rectifier;
use device_api::Model;
use nalgebra::Point3;

use crate::View;

/// Enough points of a frame to know its distance.
const SAMPLE: usize = 500;
/// Fewer can be stray points.
const MIN_POINTS: usize = 10;
/// Frames without the object that don't matter yet: a third of a second.
const HOLD: usize = 30;

/// Laser points outside this range are not added to the scan. Markers always
/// count, so that a narrow range can't make tracking fail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DistanceRange {
    near: f64,
    far: f64,
}

impl DistanceRange {
    /// Points are only searched for here, in millimetres. The working distance
    /// of every supported scanner must lie inside.
    pub const LIMITS: RangeInclusive<f64> = 150.0..=600.0;
    /// Nearest and farthest stay at least this far apart.
    const MIN_WIDTH: f64 = 10.0;

    /// Values outside the limits, or too close together, are corrected.
    pub fn new(near: f64, far: f64) -> Self {
        let (first, last) = (*Self::LIMITS.start(), *Self::LIMITS.end());
        let near = near.clamp(first, last - Self::MIN_WIDTH);
        Self {
            near,
            far: far.clamp(near + Self::MIN_WIDTH, last),
        }
    }

    /// Where this scanner is meant to be used.
    pub fn working(model: Model) -> Self {
        let range = model.working_distance().range;
        Self::new(*range.start(), *range.end())
    }

    pub fn near(&self) -> f64 {
        self.near
    }

    pub fn far(&self) -> f64 {
        self.far
    }

    fn contains(&self, millimetres: f64) -> bool {
        (self.near..=self.far).contains(&millimetres)
    }
}

/// What a distance was measured on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The object, with the laser on it.
    Object,
    /// The object as scanned so far. The laser is not on it.
    UnlitObject,
    /// Anything the laser shows, because the scanner's position is unknown.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    /// From the cameras, not from the front of the scanner.
    pub millimetres: f64,
    pub target: Target,
}

/// Laser points of one frame with their distances, before the filter.
pub(crate) struct Sight(Vec<(Point3<f64>, f64)>);

/// What a frame shows of the object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glimpse {
    pub millimetres: f64,
    /// Share of the points that the filter leaves out.
    pub left_out: f64,
}

impl Sight {
    pub fn new(view: &View, rectifier: &Rectifier) -> Self {
        let step = view.laser.len().div_ceil(SAMPLE).max(1);
        let laser = view.laser.iter().step_by(step);
        Self(laser.map(|p| (*p, rectifier.distance(p))).collect())
    }

    /// `None` when too few points count.
    pub fn glimpse(
        &self,
        range: &DistanceRange,
        counts: impl Fn(&Point3<f64>) -> bool,
    ) -> Option<Glimpse> {
        let seen = self.0.iter().filter(|(p, _)| counts(p));
        let seen: Vec<f64> = seen.map(|p| p.1).collect();
        if seen.len() < MIN_POINTS {
            return None;
        }
        let outside = seen.iter().filter(|&&d| !range.contains(d)).count();
        Some(Glimpse {
            left_out: outside as f64 / seen.len() as f64,
            millimetres: median(seen)?,
        })
    }
}

/// Follows the object over several frames, because a single one can miss it.
#[derive(Default)]
pub(crate) struct Guide {
    /// The last frames with the laser on the object, and the number of the
    /// newest.
    lit: Option<(usize, Glimpse)>,
}

impl Guide {
    /// `lit` and `unknown` are from the newest frames, up to number `frame`.
    /// `scanned` measures the object as known so far.
    pub fn update(
        &mut self,
        frame: usize,
        lit: Vec<Glimpse>,
        unknown: Vec<Glimpse>,
        scanned: impl FnOnce() -> Option<f64>,
    ) -> (Option<Distance>, f64) {
        if let Some(glimpse) = middle(lit) {
            self.lit = Some((frame, glimpse));
        }
        let distance = |millimetres, target| Distance {
            millimetres,
            target,
        };
        match self.lit {
            Some((last, glimpse)) if frame - last <= HOLD => (
                Some(distance(glimpse.millimetres, Target::Object)),
                glimpse.left_out,
            ),
            _ => {
                let place = scanned().map(|d| distance(d, Target::UnlitObject));
                let unknown = middle(unknown);
                let unknown = unknown.map(|g| distance(g.millimetres, Target::Unknown));
                (place.or(unknown), 0.0)
            }
        }
    }
}

fn middle(glimpses: Vec<Glimpse>) -> Option<Glimpse> {
    let left_out = median(glimpses.iter().map(|g| g.left_out).collect())?;
    let millimetres = median(glimpses.iter().map(|g| g.millimetres).collect())?;
    Some(Glimpse {
        millimetres,
        left_out,
    })
}

/// Removes laser points outside the range.
pub(crate) fn keep_range(view: &mut View, range: &DistanceRange, rectifier: &Rectifier) {
    view.laser.retain(|p| range.contains(rectifier.distance(p)));
}

/// The middle value. A few stray points don't change it.
pub(crate) fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let middle = values.len() / 2;
    Some(*values.select_nth_unstable_by(middle, f64::total_cmp).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sight(laser: &[(f64, usize)]) -> Sight {
        let points = |&(distance, count): &(f64, usize)| {
            std::iter::repeat_n((Point3::new(0.0, 0.0, distance), distance), count)
        };
        Sight(laser.iter().flat_map(points).collect())
    }

    #[test]
    fn every_scanner_can_use_its_whole_working_distance() {
        for model in device::MODELS {
            let range = DistanceRange::working(*model);
            let working = model.working_distance().range;
            assert_eq!(range.near()..=range.far(), working, "{}", model.name());
        }
    }

    #[test]
    fn a_range_is_always_possible() {
        let is = |near, far, expected| {
            let range = DistanceRange::new(near, far);
            assert_eq!((range.near(), range.far()), expected);
        };
        is(250.0, 350.0, (250.0, 350.0));
        is(0.0, 9999.0, (150.0, 600.0));
        is(400.0, 300.0, (400.0, 410.0));
        is(600.0, 600.0, (590.0, 600.0));
    }

    #[test]
    fn only_the_object_counts_and_not_the_table_behind_it() {
        let range = DistanceRange::working(device::default_model());
        let is_object = |p: &Point3<f64>| p.z < 300.0;
        let seen = sight(&[(280.0, 40), (420.0, 400)]).glimpse(&range, is_object);
        let expected = Glimpse {
            millimetres: 280.0,
            left_out: 0.0,
        };
        assert_eq!(seen, Some(expected));
        // A few stray points are not an object.
        let missed = sight(&[(280.0, 3), (420.0, 400)]).glimpse(&range, is_object);
        assert_eq!(missed, None);
        let far = sight(&[(280.0, 100), (420.0, 300)]).glimpse(&range, |_| true);
        assert_eq!(far.unwrap().left_out, 0.75);
    }

    #[test]
    fn the_object_is_followed_when_the_laser_leaves_it() {
        let glimpse = |millimetres| {
            vec![Glimpse {
                millimetres,
                left_out: 0.2,
            }]
        };
        let mut guide = Guide::default();
        let mut target = |frame, lit, unknown, scanned| {
            let (distance, left_out) = guide.update(frame, lit, unknown, || scanned);
            let distance = distance.map(|d| (d.millimetres, d.target));
            (distance, left_out)
        };
        // Before the position is known.
        assert_eq!(target(5, vec![], vec![], None), (None, 0.0));
        let (seen, _) = target(10, vec![], glimpse(180.0), None);
        assert_eq!(seen, Some((180.0, Target::Unknown)));

        let on_object = (Some((250.0, Target::Object)), 0.2);
        assert_eq!(target(20, glimpse(250.0), vec![], None), on_object);
        // Some frames miss the object.
        assert_eq!(target(20 + HOLD, vec![], vec![], Some(260.0)), on_object);
        let (seen, left_out) = target(21 + HOLD, vec![], vec![], Some(260.0));
        assert_eq!(seen, Some((260.0, Target::UnlitObject)));
        assert_eq!(left_out, 0.0);
    }
}
