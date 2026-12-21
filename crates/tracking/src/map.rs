//! The markers found so far (story T-04).

use nalgebra::{Point3, Vector3};

use crate::pose::{Pose, find_pose};

/// Sightings nearer than this, in millimetres, are the same marker.
const SAME_MARKER: f64 = 2.0;
/// A new marker must be seen this often in the same place, so that a brief
/// reflection never enters the map.
const MIN_SIGHTINGS: u32 = 5;
const MIN_FIRST_MARKERS: usize = 4;

/// Markers in the position they had when the map was started.
#[derive(Debug, Clone)]
pub struct MarkerMap {
    known: Vec<Point3<f64>>,
    candidates: Vec<Candidate>,
}

#[derive(Debug, Clone)]
struct Candidate {
    sum: Vector3<f64>,
    sightings: u32,
}

impl Candidate {
    fn average(&self) -> Point3<f64> {
        Point3::from(self.sum / f64::from(self.sightings))
    }
}

impl MarkerMap {
    /// Starts a map from one view. `None` when it has too few markers.
    pub fn start(seen: &[Point3<f64>]) -> Option<Self> {
        (seen.len() >= MIN_FIRST_MARKERS).then(|| Self {
            known: seen.to_vec(),
            candidates: Vec::new(),
        })
    }

    pub fn markers(&self) -> &[Point3<f64>] {
        &self.known
    }

    /// Finds where a view fits and learns the markers that are new in it.
    /// `None` means tracking is lost; the map then stays unchanged.
    pub fn track(&mut self, seen: &[Point3<f64>]) -> Option<Pose> {
        let pose = find_pose(seen, &self.known)?;
        for point in seen {
            let place = pose.motion * point;
            if self.known.iter().all(|m| (m - place).norm() > SAME_MARKER) {
                self.note(place);
            }
        }
        Some(pose)
    }

    fn note(&mut self, place: Point3<f64>) {
        let is_same = |c: &Candidate| (c.average() - place).norm() < SAME_MARKER;
        let Some(index) = self.candidates.iter().position(is_same) else {
            self.candidates.push(Candidate {
                sum: place.coords,
                sightings: 1,
            });
            return;
        };
        let candidate = &mut self.candidates[index];
        candidate.sum += place.coords;
        candidate.sightings += 1;
        if candidate.sightings >= MIN_SIGHTINGS {
            self.known
                .push(self.candidates.swap_remove(index).average());
        }
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::Isometry3;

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
