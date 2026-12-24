//! Scans and joins through the engine, and prints what it reports (stories L-06
//! and H-03).

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use device_api::FullFieldBrightness;
use engine::{
    EngineError, Event, HdTurn, JoinNews, RecordingToJoin, ScanCommand, TurntableCommand,
};
use scanning::{Finished, ShotNews};
use turntable::TurnSpeed;

use crate::front::Front;
use crate::points::print_error;

/// Points this close to the plate, in millimetres, are taken as the plate.
const PLATE_THICKNESS: f64 = 3.0;

#[derive(clap::Args)]
pub struct TurnScanArgs {
    /// Number of stops in a full turn
    #[arg(long, default_value_t = HdTurn::USUAL_STOPS, value_parser = stops_parser())]
    stops: u32,
    /// Take only this many of the stops, for a short test
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=72))]
    only: Option<u32>,
    /// How fast the table turns. Slower is safer for objects that stand loosely
    #[arg(long, default_value_t = 60.0)]
    seconds_per_turn: f64,
}

fn stops_parser() -> clap::builder::RangedI64ValueParser<u32> {
    let limits = HdTurn::STOPS;
    clap::value_parser!(u32).range(i64::from(*limits.start())..=i64::from(*limits.end()))
}

/// Takes all shots into a new folder, then joins them.
pub fn turn(
    front: &mut Front,
    folder: PathBuf,
    args: &TurnScanArgs,
    brightness: FullFieldBrightness,
    above: f64,
    allow_laser: bool,
) -> Result<()> {
    let speed = TurnSpeed::new(args.seconds_per_turn)?;
    front.send(TurntableCommand::SetTurnSpeed(speed))?;
    let turn = HdTurn {
        folder,
        step: HdTurn::step_of(args.stops)?,
        stops: args.only.map_or(args.stops, |only| only.min(args.stops)),
        brightness,
        above,
    };
    let start = Instant::now();
    let mut result = Ok(());
    front.run(ScanCommand::HdTurn(turn), allow_laser, |event| {
        match event {
            Event::TurnEnded(ended) => {
                result = ended;
                return Ok(true);
            }
            Event::Join(news) => show(news, &start),
            _ => {}
        }
        Ok(false)
    })?;
    // This is the only part of the scan. The stops of an unfinished turn count too.
    if front.has_open_scan() {
        run(front, ScanCommand::Stop, false)?;
    }
    Ok(result?)
}

/// Joins shots that were taken before.
pub fn shots(front: &mut Front, folder: PathBuf, above: f64) -> Result<()> {
    run(front, ScanCommand::JoinShots { folder, above }, false)
}

/// Joins the laser lines of all frames into one cloud.
pub fn recording(front: &mut Front, work: RecordingToJoin) -> Result<()> {
    let joined = run(front, ScanCommand::JoinRecording(Box::new(work)), false);
    joined.map_err(|error| match error.downcast_ref() {
        Some(EngineError::NothingOnPlate) => error.context("use --keep-all to save every point"),
        _ => error,
    })
}

fn run(front: &mut Front, command: ScanCommand, allow_laser: bool) -> Result<()> {
    let start = Instant::now();
    front.run(command, allow_laser, |event| match event {
        Event::Join(JoinNews::Done(result)) => {
            result?;
            println!("Done in {:.1} s", start.elapsed().as_secs_f64());
            Ok(true)
        }
        Event::Join(news) => {
            show(news, &start);
            Ok(false)
        }
        _ => Ok(false),
    })
}

fn show(news: JoinNews, start: &Instant) {
    match news {
        JoinNews::LookingForTable => println!("Looking for the turntable..."),
        JoinNews::TableConnected { version } => println!("Connected, version {version}"),
        JoinNews::Shot(ShotNews::WaitingForVideo) => {
            println!("Waiting for a frame. The first one can take 15 seconds.");
        }
        JoinNews::Shot(ShotNews::NoAnswer) => println!("A shot got no answer"),
        JoinNews::StopTaken { number, of } => {
            let seconds = start.elapsed().as_secs_f64();
            println!("Stop {number} of {of} after {seconds:.0} s");
        }
        JoinNews::ShotsJoined {
            marker_errors,
            markers,
        } => {
            let placed = marker_errors.iter().flatten().count();
            println!(
                "Placed {placed} of {} stops with {markers} markers",
                marker_errors.len()
            );
            for (stop, error) in (1..).zip(&marker_errors) {
                match error {
                    Some(error) => println!("Stop {stop}: markers fit within {error:.3} mm"),
                    None => println!("Stop {stop}: too few known markers"),
                }
            }
        }
        JoinNews::RecordingJoined { frames, finished } => {
            println!("Tracked {} of {frames} frames", finished.tracked);
            describe_plate(&finished);
        }
        JoinNews::Colored {
            shared_markers,
            marker_error,
            strays,
            unseen,
        } => {
            println!(
                "The photos share {shared_markers} markers with the scan, within \
                 {marker_error:.3} mm"
            );
            println!("Left out {strays} stray points and {unseen} that no photo shows");
        }
        JoinNews::Saved { path, points } => saved(&path, points),
        JoinNews::StopSeen(_) | JoinNews::Complete { .. } | JoinNews::Done(_) => {}
    }
}

fn saved(path: &Path, points: usize) {
    println!("Saved {points} points to {}", path.display());
}

fn describe_plate(finished: &Finished) {
    let surface: Vec<_> = finished
        .points
        .iter()
        .map(|p| p.position)
        .filter(|p| finished.plate.covers(p) && p.z.abs() < PLATE_THICKNESS)
        .collect();
    println!(
        "{} laser points, {} of them on the plate",
        finished.points.len(),
        surface.len()
    );
    if surface.is_empty() {
        return;
    }
    let height = surface.iter().map(|p| p.z).sum::<f64>() / surface.len() as f64;
    println!("Average height of the plate over the markers: {height:+.3} mm");
    print_error("Distance from a flat plate", &surface, |p| {
        (p.z - height).abs()
    });
}
