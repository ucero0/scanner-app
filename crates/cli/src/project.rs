//! Keeps the scans of one part together (story A-04).

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Subcommand;
use project::{Base, Evidence, OwnAxes, Placed, Project, ProjectError, Spacing};

use crate::align::describe;

#[derive(Subcommand)]
pub enum ProjectAction {
    /// Fit a scan to the others and add a copy of it. The first one makes the
    /// project
    Add {
        /// Folder of the project. Keep it out of Git
        project: PathBuf,
        /// A PLY file made by scan, turn-scan or the window
        scan: PathBuf,
        /// How the part stands on the plate, such as "standing". Use the same
        /// name again only when it was not moved on the plate since then
        #[arg(long)]
        position: String,
        /// Name of the scan [default: its file name]
        #[arg(long)]
        name: Option<String>,
    },
    /// Take a scan out. Its file is kept in the folder "removed"
    Remove { project: PathBuf, name: String },
    /// Merge all scans into one clean cloud again, with another point spacing
    Merge {
        project: PathBuf,
        /// Distance between the points in millimetres, from 0.05 to 5
        #[arg(long, default_value = "0.2", value_parser = parse_spacing)]
        spacing: Spacing,
    },
    /// Turn the part to its own axes: standing on its largest flat face, with
    /// its long side along x and zero under its middle or on its round axis
    Origin {
        project: PathBuf,
        /// Go back to the axes of the first scan
        #[arg(long)]
        reset: bool,
    },
    /// Show the positions and their scans
    List { project: PathBuf },
}

pub fn perform(action: ProjectAction) -> Result<()> {
    match action {
        ProjectAction::Add {
            project,
            scan,
            position,
            name,
        } => add(&project, &scan, &position, name),
        ProjectAction::Remove { project, name } => {
            let mut project = Project::open(&project)?;
            let kept = project.remove(&name)?;
            println!("Removed {name}; its file is now {}", kept.display());
            combine(&project, Spacing::default())
        }
        ProjectAction::Merge { project, spacing } => combine(&Project::open(&project)?, spacing),
        ProjectAction::Origin { project, reset } => {
            let mut project = Project::open(&project)?;
            if reset {
                project.reset_axes()?;
                println!("The part has the axes of its first scan again");
            } else {
                let start = Instant::now();
                let found = project.align_axes()?;
                println!("Found in {:.2} s", start.elapsed().as_secs_f64());
                describe_axes(&found);
            }
            combine(&project, Spacing::default())
        }
        ProjectAction::List { project } => {
            list(&Project::open(&project)?);
            Ok(())
        }
    }
}

fn add(folder: &Path, scan: &Path, position: &str, name: Option<String>) -> Result<()> {
    let mut project = match Project::open(folder) {
        Err(ProjectError::NoProject(_)) => Project::new(folder),
        project => project?,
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
    let placed = project.add(scan, &name, position)?;
    println!(
        "Added {name} to {position} in {:.2} s",
        start.elapsed().as_secs_f64()
    );
    match placed {
        Placed::First => println!("It is the first scan, so the others are placed on it"),
        Placed::ByMarkers(count, fit) => {
            println!("Placed by {count} markers on the plate");
            describe(&fit);
        }
        Placed::ByShape(fit) | Placed::ByPoints(fit) => {
            println!("Placed by its shape");
            describe(&fit);
        }
    }
    combine(&project, Spacing::default())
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

fn combine(project: &Project, spacing: Spacing) -> Result<()> {
    let start = Instant::now();
    let (path, points) = project
        .combine(spacing)
        .context("the change is saved, but not the combined cloud")?;
    if points.is_empty() {
        println!("The project has no scans now");
    } else {
        println!(
            "Merged into {} points in {:.2} s: {}",
            points.len(),
            start.elapsed().as_secs_f64(),
            path.display()
        );
    }
    Ok(())
}

fn list(project: &Project) {
    if project.positions().is_empty() {
        println!("The project has no scans");
    }
    for position in project.positions() {
        println!("{}", position.name);
        for scan in &position.scans {
            println!("  {} ({})", scan.name, scan.file);
        }
    }
}
