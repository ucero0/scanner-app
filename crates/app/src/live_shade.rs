//! Works out which way the surface faces while a scan still grows, so that it has
//! the same shade as a saved one (story U-03). A scan must not lose frames for it:
//! it uses one core, on another thread, and rests most of the time.

use std::time::{Duration, Instant};

use eframe::egui;
use fusion::{Cloud, CloudPoint};
use nalgebra::Vector3;
use rayon::ThreadPoolBuilder;

use crate::preparing::Preparing;

/// Rests this many times longer than the work took.
const REST: u32 = 3;
const SHORTEST_REST: Duration = Duration::from_millis(100);

struct Work {
    /// For each point, or empty if there was no thread for it.
    normals: Vec<Vector3<f32>>,
    took: Duration,
}

pub struct LiveShade {
    context: egui::Context,
    preparing: Preparing<Vec<CloudPoint>, Work>,
    points: Vec<CloudPoint>,
    /// The first ones have a shade, although it can change when more come.
    shaded: usize,
    rest_until: Option<Instant>,
}

impl LiveShade {
    pub fn new(context: egui::Context) -> Self {
        Self {
            preparing: Preparing::new(context.clone(), work_out),
            context,
            points: Vec::new(),
            shaded: 0,
            rest_until: None,
        }
    }

    pub fn add(&mut self, points: &[CloudPoint]) {
        self.points.extend_from_slice(points);
    }

    pub fn forget(&mut self) {
        self.preparing.forget();
        self.points = Vec::new();
        self.shaded = 0;
        self.rest_until = None;
    }

    /// The directions of the first points, when there is something new. Call it for
    /// every picture.
    pub fn next(&mut self) -> Option<Vec<Vector3<f32>>> {
        let normals = self.preparing.next().map(|result| match result {
            Ok(Work { normals, took }) => {
                self.rest_until = Some(Instant::now() + (took * REST).max(SHORTEST_REST));
                normals
            }
            Err(error) => {
                tracing::warn!(%error, "the running scan has no shade");
                self.rest_until = None;
                Vec::new()
            }
        });
        if !self.preparing.is_working() && self.shaded < self.points.len() {
            let now = Instant::now();
            match self.rest_until.filter(|end| *end > now) {
                Some(end) => self.context.request_repaint_after(end - now),
                None => {
                    self.shaded = self.points.len();
                    self.preparing.add(self.points.clone());
                }
            }
        }
        normals.filter(|normals| !normals.is_empty())
    }
}

fn work_out(points: Vec<CloudPoint>) -> Work {
    let start = Instant::now();
    let cloud = Cloud {
        points,
        colors: None,
        markers: Vec::new(),
    };
    // The usual threads belong to the scan.
    let normals = match ThreadPoolBuilder::new().num_threads(1).build() {
        Ok(own) => own.install(|| fusion::normals(&cloud, 0.0)),
        Err(error) => {
            tracing::warn!(%error, "the running scan has no shade");
            Vec::new()
        }
    };
    Work {
        normals,
        took: start.elapsed(),
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use nalgebra::Point3;

    use super::*;

    /// A flat piece that the scanner sees at an angle.
    fn piece(rows: std::ops::Range<u16>) -> Vec<CloudPoint> {
        let place = |i: u16, row| Point3::new(f32::from(i) * 0.2, f32::from(row) * 0.2, 0.0);
        let points = rows.flat_map(|row| (0..50).map(move |i| place(i, row)));
        let point = |position| CloudPoint {
            position,
            frame: 0,
            distance: 0.0,
            to_scanner: Vector3::new(0.6, 0.0, 0.8),
        };
        points.map(point).collect()
    }

    fn wait(shade: &mut LiveShade) -> Vec<Vector3<f32>> {
        let start = Instant::now();
        loop {
            if let Some(normals) = shade.next() {
                return normals;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "it never comes");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_growing_cloud_gets_its_shade_again_and_then_there_is_peace() {
        let mut shade = LiveShade::new(egui::Context::default());
        assert!(shade.next().is_none());
        shade.add(&piece(0..20));
        assert_eq!(wait(&mut shade).len(), 1000);
        shade.add(&piece(20..50));
        let normals = wait(&mut shade);
        assert_eq!(normals.len(), 2500);
        // The surface's own direction, and not the one to the scanner.
        assert!(normals.iter().all(|normal| normal.z > 0.99));
        shade.rest_until = None;
        assert!(shade.next().is_none());
        assert!(!shade.preparing.is_working(), "nothing new came");
    }

    #[test]
    fn it_rests_and_forgets() {
        let mut shade = LiveShade::new(egui::Context::default());
        shade.add(&piece(0..20));
        wait(&mut shade);
        shade.add(&piece(20..21));
        assert!(shade.next().is_none());
        assert!(!shade.preparing.is_working(), "the scan needs the time");
        shade.rest_until = None;
        shade.next();
        assert!(shade.preparing.is_working());
        shade.forget();
        assert!(!shade.preparing.is_working());
        shade.add(&piece(0..10));
        assert_eq!(wait(&mut shade).len(), 500, "only the new cloud");
    }
}
