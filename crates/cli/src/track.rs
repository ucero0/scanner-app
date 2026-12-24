use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use calibration::Rectifier;
use device::recorded_model;
use device_api::{RawFrame, StereoFrame};
use nalgebra::{Isometry3, Point3};
use recon::DotKind;
use recording::{Pace, SessionReader};
use scanning::{dots, recorded_rectifier};
use tracking::{MarkerMap, MarkerSettings, locate_markers};

use crate::dots::root_mean_square;
use crate::frames::process_all;

/// Turns are added up in steps of at least this many degrees. Adding every
/// frame would also add up the tiny jitter between frames.
const TURN_STEP: f64 = 2.0;
/// One row per marker seen in a tracked frame. Positions are in millimetres,
/// first as the scanner sees them, then in the map.
const TABLE_HEADER: &str = "frame,time,marker,seen_x,seen_y,seen_z,map_x,map_y,map_z\n";
/// Turn between two progress lines, in degrees.
const REPORT_EVERY: f64 = 30.0;

/// Positions of the markers in one frame.
fn see_markers(
    frame: &StereoFrame,
    rectifier: &Rectifier,
    settings: &MarkerSettings,
) -> Result<Vec<Point3<f64>>> {
    let left = dots(frame.left, frame.width, DotKind::Bright)?;
    let right = dots(frame.right, frame.width, DotKind::Bright)?;
    let markers = locate_markers(&left, &right, rectifier, settings);
    Ok(markers.iter().map(|m| m.position).collect())
}

pub fn follow(folder: &Path, settings: &MarkerSettings, save: Option<&Path>) -> Result<()> {
    let mut table = String::from(TABLE_HEADER);
    let mut reader = SessionReader::open(folder, Pace::OnRequest, recorded_model)?;
    let model = reader.model();
    let rectifier = recorded_rectifier(&reader)?;

    let mut map: Option<MarkerMap> = None;
    let mut last = Isometry3::identity();
    let mut step_start = last.rotation;
    let mut farthest = 0.0f64;
    let (mut frames, mut lost) = (0, 0);
    let (mut turned, mut reported) = (0.0, 0.0);
    let (mut errors, mut finding, mut tracking) = (Vec::new(), Duration::ZERO, Duration::ZERO);
    let look = |raw: &RawFrame| {
        let start = Instant::now();
        let points = see_markers(&model.stereo_frame(raw)?, &rectifier, settings)?;
        Ok((raw.time.as_secs_f64(), points, start.elapsed()))
    };
    process_all(&mut reader, look, |(time, points, elapsed)| {
        finding += elapsed;
        frames += 1;
        if map.is_none() {
            map = MarkerMap::start(&points);
        }
        let start = Instant::now();
        let pose = map.as_mut().and_then(|m| m.track(&points));
        tracking += start.elapsed();
        let Some(pose) = pose else {
            lost += 1;
            return Ok(());
        };
        last = pose.motion;
        farthest = farthest.max(last.translation.vector.norm());
        let step = step_start.angle_to(&last.rotation).to_degrees();
        if step >= TURN_STEP {
            turned += step;
            step_start = last.rotation;
        }
        errors.push(pose.error);
        for &(seen, marker) in &pose.pairs {
            let (s, m) = (points[seen], pose.motion * points[seen]);
            writeln!(
                table,
                "{},{:.4},{marker},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}",
                frames - 1,
                time,
                s.x,
                s.y,
                s.z,
                m.x,
                m.y,
                m.z
            )?;
        }
        if turned - reported >= REPORT_EVERY {
            reported = turned;
            println!("{time:6.2} s: turned {turned:.0} degrees");
        }
        Ok(())
    })?;
    let Some(map) = map.filter(|_| !errors.is_empty()) else {
        bail!("no recognisable markers of {} mm found", settings.diameter);
    };
    if let Some(path) = save {
        fs::write(path, table).with_context(|| format!("could not write {}", path.display()))?;
    }
    println!("Tracked {} of {frames} frames, lost {lost}", errors.len());
    println!("Markers in the map: {}", map.markers().len());
    println!(
        "Distance between seen and mapped markers: typical {:.3} mm",
        root_mean_square(&errors)
    );
    turned += step_start.angle_to(&last.rotation).to_degrees();
    println!("Sum of all turns: {turned:.1} degrees");
    println!("Farthest the scanner was from its start, seen from the markers: {farthest:.1} mm");
    println!(
        "Last frame compared with the first: {:.3} degrees",
        last.rotation.angle().to_degrees()
    );
    let average = |time: Duration| time.as_secs_f64() * 1e3 / f64::from(frames);
    println!(
        "Time per frame on one core: {:.1} ms to find markers, {:.1} ms to track",
        average(finding),
        average(tracking)
    );
    Ok(())
}
