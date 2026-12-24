//! The markers found so far (story T-04).

use nalgebra::{Isometry3, Point3};

use crate::pose::{MIN_MARKERS, Pose, find_pose};

/// Sightings nearer than this, in millimetres, are the same marker.
const SAME_MARKER: f64 = 2.0;
/// A new marker must be seen this often in the same place, so that a brief
/// reflection never enters the map.
const MIN_SIGHTINGS: u32 = 5;
/// Single shots from clearly different places are few, but a reflection does
/// not stay in the same place from one to the next.
const MIN_SIGHTINGS_IN_SHOTS: u32 = 2;

/// Markers in the position they had when the map was started.
#[derive(Debug, Clone)]
pub struct MarkerMap {
    /// Average position of every marker.
    known: Vec<Point3<f64>>,
    /// How often each known marker was seen.
    sightings: Vec<u32>,
    candidates: Vec<Candidate>,
    /// Sightings that turn a candidate into a marker.
    needed: u32,
    /// The last known motion. The first view defines the map, so it starts with
    /// none.
    last: Isometry3<f64>,
}

#[derive(Debug, Clone)]
struct Candidate {
    average: Point3<f64>,
    sightings: u32,
}

/// Adds one sighting to an average.
fn include(average: &mut Point3<f64>, sightings: &mut u32, place: Point3<f64>) {
    *sightings += 1;
    *average += (place - *average) / f64::from(*sightings);
}

impl MarkerMap {
    /// Starts a map from one view. `None` when it has too few markers.
    pub fn start(seen: &[Point3<f64>]) -> Option<Self> {
        (seen.len() >= MIN_MARKERS).then(|| Self {
            known: seen.to_vec(),
            sightings: vec![1; seen.len()],
            candidates: Vec::new(),
            needed: MIN_SIGHTINGS,
            last: Isometry3::identity(),
        })
    }

    /// Builds a map from shots taken at clearly different places, such as the
    /// stops of a turntable. A shot that shows too few known markers is tried
    /// again after the others have added theirs.
    pub fn from_shots(shots: &[&[Point3<f64>]]) -> Option<Self> {
        let first = shots.iter().position(|seen| seen.len() >= MIN_MARKERS)?;
        Some(Self::start(shots[first])?.with_shots(&shots[first + 1..]))
    }

    /// As [`Self::from_shots`], but the map keeps the place of markers that are
    /// known already.
    pub fn from_known(known: &[Point3<f64>], shots: &[&[Point3<f64>]]) -> Option<Self> {
        Some(Self::start(known)?.with_shots(shots))
    }

    fn with_shots(mut self, shots: &[&[Point3<f64>]]) -> Self {
        self.needed = MIN_SIGHTINGS_IN_SHOTS;
        let mut waiting = shots.to_vec();
        loop {
            let before = waiting.len();
            waiting.retain(|seen| self.track(seen).is_none());
            if waiting.len() == before {
                return self;
            }
        }
    }

    pub fn markers(&self) -> &[Point3<f64>] {
        &self.known
    }

    /// Finds where a view fits, improves the markers it shows and learns the
    /// ones that are new.
    /// `None` means tracking is lost; the map then stays unchanged.
    pub fn track(&mut self, seen: &[Point3<f64>]) -> Option<Pose> {
        let pose = find_pose(seen, &self.known, &self.last)?;
        self.last = pose.motion;
        for &(s, marker) in &pose.pairs {
            let place = pose.motion * seen[s];
            include(&mut self.known[marker], &mut self.sightings[marker], place);
        }
        for point in seen {
            let place = pose.motion * point;
            if self.known.iter().all(|m| (m - place).norm() > SAME_MARKER) {
                self.note(place);
            }
        }
        Some(pose)
    }

    fn note(&mut self, place: Point3<f64>) {
        let is_same = |c: &Candidate| (c.average - place).norm() < SAME_MARKER;
        let Some(index) = self.candidates.iter().position(is_same) else {
            self.candidates.push(Candidate {
                average: place,
                sightings: 1,
            });
            return;
        };
        let candidate = &mut self.candidates[index];
        include(&mut candidate.average, &mut candidate.sightings, place);
        if candidate.sightings >= self.needed {
            let marker = self.candidates.swap_remove(index);
            self.known.push(marker.average);
            self.sightings.push(marker.sightings);
        }
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::{Isometry3, Vector3};

    use super::*;

    /// Unevenly spaced markers around a plate, one every 15 degrees.
    fn ring() -> Vec<Point3<f64>> {
        (0..24)
            .map(|i| {
                let angle = f64::from(i * 15).to_radians();
                let radius = 60.0 + f64::from(i * i * 7 % 41);
                Point3::new(radius * angle.cos(), radius * angle.sin(), 0.0)
            })
            .collect()
    }

    #[test]
    fn learns_the_whole_plate_during_one_turn() {
        let plate = ring();
        let view = |degrees: i32| -> Vec<Point3<f64>> {
            let turn = Vector3::z() * f64::from(degrees).to_radians();
            let turn = Isometry3::new(Vector3::zeros(), turn);
            // Only the half facing the scanner is visible.
            let turned = plate.iter().map(|p| turn * p);
            turned.filter(|p| p.x > 0.0).collect()
        };
        let mut map = MarkerMap::start(&view(0)).unwrap();
        for degrees in 0..=360 {
            let pose = map.track(&view(degrees)).unwrap();
            let expected = f64::from(degrees.min(360 - degrees));
            assert!((pose.motion.rotation.angle().to_degrees() - expected).abs() < 0.01);
        }
        assert_eq!(map.markers().len(), plate.len());
    }

    #[test]
    fn shots_in_any_order_build_the_whole_plate() {
        let plate = ring();
        let shot = |degrees: i32| -> Vec<Point3<f64>> {
            let turn = Vector3::z() * f64::from(degrees).to_radians();
            let turn = Isometry3::new(Vector3::zeros(), turn);
            let turned = plate.iter().map(|p| turn * p);
            // Fewer than half are visible.
            turned.filter(|p| p.x > 20.0).collect()
        };
        // The second shot shows nothing known until the others have been used.
        let mut angles = vec![0, 180];
        angles.extend((1..24).map(|i| i * 15).filter(|&a| a != 180));
        let shots: Vec<_> = angles.into_iter().map(shot).collect();
        let shots: Vec<_> = shots.iter().map(Vec::as_slice).collect();
        let map = MarkerMap::from_shots(&shots).unwrap();
        assert_eq!(map.markers().len(), plate.len());
        let last = Isometry3::identity();
        for shot in shots {
            assert!(find_pose(shot, map.markers(), &last).is_some());
        }
        assert!(MarkerMap::from_shots(&[&plate[..3]]).is_none());
    }

    #[test]
    fn repeated_sightings_correct_a_bad_first_one() {
        let plate = ring();
        let mut first = plate.clone();
        first[3].z += 0.3;
        let mut map = MarkerMap::start(&first).unwrap();
        for _ in 0..100 {
            map.track(&plate).unwrap();
        }
        // Compared by distances, because the whole map may shift a little.
        for (marker, truth) in map.markers().iter().zip(&plate) {
            let found = (marker - map.markers()[3]).norm();
            assert!((found - (truth - plate[3]).norm()).abs() < 0.01);
        }
    }

    #[test]
    fn a_brief_reflection_is_not_learned() {
        let plate = ring();
        let mut map = MarkerMap::start(&plate).unwrap();
        let mut seen = plate.clone();
        seen.push(Point3::new(0.0, 0.0, 40.0));
        for _ in 0..4 {
            map.track(&seen).unwrap();
        }
        assert_eq!(map.markers().len(), plate.len());
        map.track(&seen).unwrap();
        assert_eq!(map.markers().len(), plate.len() + 1);
        assert!(MarkerMap::start(&plate[..3]).is_none());
        assert_eq!(map.track(&plate[..2]), None);
    }
}
