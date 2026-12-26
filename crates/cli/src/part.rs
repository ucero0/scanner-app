//! Keeps the scans of one part together (story A-04).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use engine::{Event, NewScan, News, Notice, PartCommand};
use part::{Evidence, Merge, OwnAxes, Part, PartError, Placed, Spacing, is_part};

use crate::align::{describe, stance_name};
use crate::front::Front;

#[derive(Subcommand)]
pub enum PartAction {
    /// Fit a scan to the others and add a copy of it. The first one makes the
    /// part
    Add {
        /// Folder of the part. Keep it out of Git
        part: PathBuf,
        /// A PLY file made by scan, turn-scan or the window
        scan: PathBuf,
        /// Name of the scan [default: its file name]
        #[arg(long)]
        name: Option<String>,
    },
    /// List every place where a scan fits that is in the part without a place, or
    /// put it at one of them
    Place {
        part: PathBuf,
        name: String,
        /// Put it at the place with this number in the list
        #[arg(long)]
        number: Option<usize>,
    },
    /// Take a scan out. Its file is kept in the folder "removed"
    Remove { part: PathBuf, name: String },
    /// Join all scans into one clean body, or change its point spacing. It is
    /// calculated again whenever the scans change
    Merge {
        part: PathBuf,
        /// Distance between the points in millimetres, from 0.05 to 5
        #[arg(long, default_value = "0.2", value_parser = parse_spacing)]
        spacing: Spacing,
        /// Undo the merge: the scans are separate bodies again
        #[arg(long)]
        delete: bool,
    },
    /// Turn the part to its own axes: standing on its largest flat face, with
    /// its long side along x and zero under its middle or on its round axis
    Origin {
        part: PathBuf,
        /// Go back to the axes of the first scan
        #[arg(long)]
        reset: bool,
    },
    /// Show the scans
    List { part: PathBuf },
}

pub fn perform(front: &mut Front, action: PartAction) -> Result<()> {
    let (folder, command) = match action {
        PartAction::List { part } => {
            list(&Part::open(&part)?);
            return Ok(());
        }
        PartAction::Add { part, scan, name } => {
            let name = match name {
                Some(name) => name,
                None => scan
                    .file_stem()
                    .context("the scan has no file name")?
                    .to_string_lossy()
                    .into_owned(),
            };
            (part, PartCommand::AddScan(NewScan { file: scan, name }))
        }
        PartAction::Place { part, name, number } => return place(front, part, &name, number),
        PartAction::Remove { part, name } => (
            part,
            PartCommand::RemoveScans {
                names: vec![name],
                and_merge: false,
            },
        ),
        PartAction::Merge {
            part, delete: true, ..
        } => (part, PartCommand::DeleteMerge),
        PartAction::Merge { part, spacing, .. } => (part, PartCommand::Merge(Merge { spacing })),
        PartAction::Origin { part, reset: true } => (part, PartCommand::ResetOrigin),
        PartAction::Origin { part, .. } => (part, PartCommand::AlignOrigin),
    };
    // Only adding makes a new part. Otherwise the name of the folder is wrong.
    if !matches!(command, PartCommand::AddScan(_)) && !is_part(&folder) {
        bail!(PartError::NoPart(folder));
    }
    open(front, folder)?;
    change(front, command)
}

fn change(front: &mut Front, command: PartCommand) -> Result<()> {
    let start = Instant::now();
    front.run(command, false, |event| match event {
        Event::Part(News::Done(notice)) => {
            finish(notice)?;
            println!("Done in {:.2} s", start.elapsed().as_secs_f64());
            Ok(true)
        }
        Event::Part(news) => {
            describe_news(&news);
            Ok(false)
        }
        _ => Ok(false),
    })
}

/// Lists the places first, so that a number means the same as in the list before.
fn place(front: &mut Front, part: PathBuf, name: &str, number: Option<usize>) -> Result<()> {
    let opened = Part::open(&part)?;
    let mut waiting = opened.waiting().into_iter();
    let (name, file) = waiting
        .find(|(waiting, _)| waiting == name)
        .with_context(|| format!("no scan called {name} waits for a place"))?;
    let scan = NewScan { file, name };
    open(front, part)?;
    let mut found = Vec::new();
    let find = PartCommand::FindPlaces(scan.clone());
    front.run(find, false, |event| match event {
        Event::Part(News::Places(_, _, places)) => {
            found = places;
            Ok(false)
        }
        Event::Part(News::Done(notice)) => finish(notice),
        _ => Ok(false),
    })?;
    for (place, number) in found.iter().zip(1..) {
        print!("{number}: {}. ", stance_name(place.stance));
        describe(&place.fit);
    }
    let Some(number) = number else {
        println!("Choose one with --number");
        return Ok(());
    };
    let chosen = number.checked_sub(1).and_then(|index| found.get(index));
    let chosen = chosen.with_context(|| format!("there is no place {number}"))?;
    change(front, PartCommand::AddAt(scan, chosen.fit.motion))
}

fn open(front: &mut Front, folder: PathBuf) -> Result<()> {
    front.run(PartCommand::Open(folder), false, |event| match event {
        Event::Part(News::Done(notice)) => finish(notice),
        _ => Ok(false),
    })
}

fn finish(notice: Option<Notice>) -> Result<bool> {
    match notice {
        Some(Notice::Problem(problem)) => bail!(problem),
        Some(Notice::Done(text)) => println!("{text}"),
        None => {}
    }
    Ok(true)
}

/// Numbers that the text at the end leaves out.
fn describe_news(news: &News) {
    match news {
        News::Added(
            Placed::ByMarkers(_, fit)
            | Placed::ByShape(fit)
            | Placed::ByPoints(fit)
            | Placed::Chosen(fit),
        ) => describe(fit),
        News::Turned(Some(found)) => describe_axes(found),
        News::Merged(Some(body)) => {
            println!("The merged body has {} points", body.cloud.points.len());
        }
        News::Added(Placed::First | Placed::Waiting(_))
        | News::Waits(_)
        | News::Places(..)
        | News::Turned(None)
        | News::Merged(None)
        | News::Scans(_)
        | News::ToClick(..)
        | News::Done(_) => {}
    }
}

fn describe_axes(found: &OwnAxes) {
    if found.evidence == Evidence::FacesAndWalls {
        println!(
            "Axes from the shape: {:.0}% of the surface is square to them, and {:.0}% more runs \
             along them",
            found.faces * 100.0,
            found.walls * 100.0
        );
    }
    println!(
        "The part was turned by {:.2} degrees from the first scan",
        found.motion.rotation.angle().to_degrees()
    );
}

fn parse_spacing(text: &str) -> Result<Spacing, String> {
    let spacing = text.parse().ok().and_then(Spacing::new);
    spacing.ok_or_else(|| "use a number from 0.05 to 5".into())
}

fn list(part: &Part) {
    if part.scans().is_empty() {
        println!("The part has no scans");
    }
    for scan in part.scans() {
        println!("{} ({})", scan.name, scan.file);
    }
    for (name, _) in part.waiting() {
        println!("{name} (no place yet: see `part place`)");
    }
    if let Some(Merge { spacing }) = part.merge() {
        println!(
            "Merged with {} mm between the points",
            spacing.millimetres()
        );
    }
}
