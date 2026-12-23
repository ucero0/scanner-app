//! Keeps the scans of one part together (story A-04).

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Subcommand;
use part::{Base, Evidence, Merge, OwnAxes, Part, PartError, Placed, Spacing};

use crate::align::describe;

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

pub fn perform(action: PartAction) -> Result<()> {
    match action {
        PartAction::Add { part, scan, name } => add(&part, &scan, name),
        PartAction::Remove { part, name } => {
            let mut part = Part::open(&part)?;
            let kept = part.remove(&name)?;
            println!("Removed {name}; its file is now {}", kept.display());
            rebuild(&part)
        }
        PartAction::Merge {
            part,
            spacing,
            delete,
        } => {
            let mut part = Part::open(&part)?;
            if delete {
                part.delete_merge()?;
                println!("The scans are separate bodies again");
                return Ok(());
            }
            part.set_merge(Merge { spacing })?;
            rebuild(&part)
        }
        PartAction::Origin { part, reset } => {
            let mut part = Part::open(&part)?;
            if reset {
                part.reset_axes()?;
                println!("The part has the axes of its first scan again");
            } else {
                let start = Instant::now();
                let found = part.align_axes()?;
                println!("Found in {:.2} s", start.elapsed().as_secs_f64());
                describe_axes(&found);
            }
            rebuild(&part)
        }
        PartAction::List { part } => {
            list(&Part::open(&part)?);
            Ok(())
        }
    }
}

fn add(folder: &Path, scan: &Path, name: Option<String>) -> Result<()> {
    let mut part = match Part::open(folder) {
        Err(PartError::NoPart(_)) => Part::new(folder),
        part => part?,
    };
    let name = match name {
        Some(name) => name,
        None => scan
            .file_stem()
            .context("the scan has no file name")?
            .to_string_lossy()
            .into_owned(),
    };
    let start = Instant::now();
    let placed = part.add(scan, &name)?;
    println!("Added {name} in {:.2} s", start.elapsed().as_secs_f64());
    match placed {
        Placed::First => println!("It is the first scan, so the others are placed on it"),
        Placed::ByMarkers(count, fit) => {
            println!("Placed by {count} markers on the plate");
            describe(&fit);
            if fit.can_slide() {
                println!(
                    "This is only right if the part was not moved on the plate: its shape can't \
                     confirm it"
                );
            }
        }
        Placed::ByShape(fit) | Placed::ByPoints(fit) => {
            println!("Placed by its shape");
            describe(&fit);
        }
    }
    rebuild(&part)
}

fn describe_axes(found: &OwnAxes) {
    match found.evidence {
        Evidence::FacesAndWalls => println!(
            "Axes from the shape: {:.0}% of the surface is square to them, and {:.0}% more runs \
             along them",
            found.faces * 100.0,
            found.walls * 100.0
        ),
        Evidence::RoundShape => println!("Axes from the round shape of the part"),
        Evidence::Spread => {
            println!("The axes are a guess: the part has no clear flat faces or straight walls");
        }
    }
    let height = match found.base {
        Base::Face => "at the flat face it stands on",
        Base::LowestPoints => "at its lowest points, because no flat face was found there",
    };
    let level = if found.is_round {
        "on its round axis"
    } else {
        "under its middle"
    };
    println!("Zero is {level}, {height}");
    println!(
        "The part was turned by {:.2} degrees from the first scan",
        found.motion.rotation.angle().to_degrees()
    );
}

fn parse_spacing(text: &str) -> Result<Spacing, String> {
    let spacing = text.parse().ok().and_then(Spacing::new);
    spacing.ok_or_else(|| "use a number from 0.05 to 5".into())
}

fn rebuild(part: &Part) -> Result<()> {
    let start = Instant::now();
    let merged = part
        .rebuild()
        .context("the change is saved, but not the merged body")?;
    if let Some((path, points)) = merged {
        println!(
            "Merged into {} points in {:.2} s: {}",
            points.len(),
            start.elapsed().as_secs_f64(),
            path.display()
        );
    }
    Ok(())
}

fn list(part: &Part) {
    if part.scans().is_empty() {
        println!("The part has no scans");
    }
    for scan in part.scans() {
        println!("{} ({})", scan.name, scan.file);
    }
    if let Some(Merge { spacing }) = part.merge() {
        println!(
            "Merged with {} mm between the points",
            spacing.millimetres()
        );
    }
}
