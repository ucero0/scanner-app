//! Scans of one part in several positions, kept as a tree on disk (story
//! A-04). Every branch stores only its movement: the scans themselves never
//! change.

mod tree;

use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use alignment::{
    AlignError, Alignment, Surface, align, align_by_points, balance, drift, measure, own_axes,
};
use fusion::{Cloud, ColoredPoint, PlyError, merge, read_ply, write_colored_ply};
use nalgebra::{Isometry3, Point3, Vector3};
use rayon::prelude::*;
use thiserror::Error;
use tracking::find_pose;

pub use alignment::{Base, Evidence, Match, OwnAxes};
pub use tree::{Motion, Position, Scan, Tree};

const TREE_FILE: &str = "project.toml";
const SCAN_FOLDER: &str = "scans";
/// Removed scans go here, because the project may hold the only copy.
const REMOVED_FOLDER: &str = "removed";
/// All scans merged into one clean cloud.
const COMBINED_FILE: &str = "combined.ply";
/// When scans of one position share less surface, the part was moved.
const MIN_SHARED: f64 = 0.5;
/// When the shape disagrees more with the markers, in millimetres, the part was
/// moved a little. Two pairs of real scans had 0.05 when the part stood still,
/// and a bust turned by about 1 degree had 0.20.
const MAX_DRIFT: f64 = 0.1;

pub struct Project {
    folder: PathBuf,
    tree: Tree,
}

/// The distance between the points of the merged cloud, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing(f32);

impl Spacing {
    /// Scans have no more points than the lower limit asks for, and the upper one
    /// leaves hardly any shape.
    pub const LIMITS: RangeInclusive<f32> = 0.05..=5.0;

    pub fn new(millimetres: f32) -> Option<Self> {
        let is_allowed = Self::LIMITS.contains(&millimetres);
        is_allowed.then_some(Self(millimetres))
    }

    pub fn millimetres(self) -> f32 {
        self.0
    }
}

impl Default for Spacing {
    /// On real scans, 0.1 mm was no less noisy and took five times as long.
    fn default() -> Self {
        Self(0.2)
    }
}

/// How a scan found its place.
#[derive(Debug, Clone, PartialEq)]
pub enum Placed {
    /// It is the first one, and the others are placed on it.
    First,
    /// By the markers on the plate, with this many in both scans.
    ByMarkers(usize, Alignment),
    ByShape(Alignment),
    /// By three clicked places, and then by its shape.
    ByPoints(Alignment),
}

/// A scan whose points were moved to the part.
pub struct PlacedScan {
    pub name: String,
    pub cloud: Cloud,
}

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("there is no project in {}", .0.display())]
    NoProject(PathBuf),
    #[error("could not use {}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("could not use {}", path.display())]
    Scan { path: PathBuf, source: PlyError },
    #[error("{} is damaged: {problem}", path.display())]
    Damaged { path: PathBuf, problem: String },
    #[error("this project was made by a newer version of the app")]
    Newer,
    #[error("a name must not be empty")]
    NoName,
    #[error("there is already a scan called {0}")]
    NameTaken(String),
    #[error("there is already a position called {0}; points can only place a moved part")]
    PositionTaken(String),
    #[error("there is no scan called {0}")]
    NoScan(String),
    #[error("the project has no scans yet")]
    Empty,
    #[error("the part's own axes were not found")]
    NoAxes(#[source] AlignError),
    #[error(
        "the scan does not fit to the others of this position, so the part was probably moved; \
         add it as a new position"
    )]
    Moved,
    #[error("the scan was not added")]
    NotAligned(#[from] AlignError),
}

/// Whether the folder has a project in it.
pub fn is_project(folder: &Path) -> bool {
    folder.join(TREE_FILE).is_file()
}

impl Project {
    pub fn open(folder: &Path) -> Result<Self, ProjectError> {
        let path = folder.join(TREE_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(ProjectError::NoProject(folder.into()));
            }
            Err(source) => return Err(ProjectError::File { path, source }),
        };
        let tree: Tree = toml::from_str(&text).map_err(|error| ProjectError::Damaged {
            path,
            problem: error.to_string(),
        })?;
        if tree.version != tree::VERSION {
            return Err(ProjectError::Newer);
        }
        Ok(Self {
            folder: folder.into(),
            tree,
        })
    }

    /// Nothing is written before the first scan is added.
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.into(),
            tree: Tree::default(),
        }
    }

    pub fn positions(&self) -> &[Position] {
        &self.tree.positions
    }

    /// Places a scan, copies it into the project and adjusts all positions
    /// together. A `position` that exists
    /// already means that the part was not moved on the plate since then. After
    /// an error the project is as before.
    pub fn add(&mut self, file: &Path, name: &str, position: &str) -> Result<Placed, ProjectError> {
        self.add_with(file, name, position, None)
    }

    /// Like [`Self::add`], for a part that was moved and whose shape alone is not
    /// enough. Each match is a place in the file and the same place on the part, as
    /// in [`Self::placed_scans`].
    pub fn add_by_points(
        &mut self,
        file: &Path,
        name: &str,
        position: &str,
        matches: &[Match; 3],
    ) -> Result<Placed, ProjectError> {
        if self.tree.positions.iter().any(|p| p.name == position) {
            return Err(ProjectError::PositionTaken(position.into()));
        }
        let to_part = self.tree.to_axes().inverse();
        let matches = matches.map(|[in_file, shown]| [in_file, to_part * shown]);
        self.add_with(file, name, position, Some(&matches))
    }

    fn add_with(
        &mut self,
        file: &Path,
        name: &str,
        position: &str,
        matches: Option<&[Match; 3]>,
    ) -> Result<Placed, ProjectError> {
        if name.trim().is_empty() || position.trim().is_empty() {
            return Err(ProjectError::NoName);
        }
        if self.tree.scans().any(|(scan, _)| scan.name == name) {
            return Err(ProjectError::NameTaken(name.into()));
        }
        let cloud = read(file)?;
        let mut tree = self.tree.clone();
        let mut scan = Scan {
            name: name.into(),
            file: format!("{:03}.ply", tree.next_file),
            to_position: Motion(Isometry3::identity()),
        };
        tree.next_file += 1;
        let known = tree.positions.iter_mut().find(|p| p.name == position);
        let placed = if let Some(known) = known {
            let (motion, placed) = self.place_in_position(&cloud, known)?;
            scan.to_position = Motion(motion);
            known.scans.push(scan.clone());
            placed
        } else {
            let (to_part, placed) = self.place_on_part(&cloud, matches)?;
            tree.positions.push(Position {
                name: position.into(),
                to_part: Motion(to_part),
                scans: vec![scan.clone()],
            });
            placed
        };
        let copy = self.scan_path(&scan);
        make_folder(&self.folder.join(SCAN_FOLDER))?;
        fs::copy(file, &copy).map_err(|source| ProjectError::File { path: copy, source })?;
        self.balance(&mut tree)?;
        self.save(tree)?;
        Ok(placed)
    }

    /// The scan's file is moved to a folder of its own, not deleted. Returns
    /// where it is now.
    pub fn remove(&mut self, name: &str) -> Result<PathBuf, ProjectError> {
        let mut tree = self.tree.clone();
        let scan = tree
            .remove(name)
            .ok_or_else(|| ProjectError::NoScan(name.into()))?;
        let folder = self.folder.join(REMOVED_FOLDER);
        make_folder(&folder)?;
        // The tree first: a file that nobody names does no harm, but a missing
        // one does.
        self.save(tree)?;
        let to = folder.join(&scan.file);
        match fs::rename(self.scan_path(&scan), &to) {
            Ok(()) => Ok(to),
            Err(source) => Err(ProjectError::File { path: to, source }),
        }
    }

    /// Turns and moves the whole part so that it stands on zero along its own
    /// axes. The scans fit together as before. Call [`Self::combine`] afterwards.
    pub fn align_axes(&mut self) -> Result<OwnAxes, ProjectError> {
        let scans: Vec<_> = self.tree.scans().collect();
        if scans.is_empty() {
            return Err(ProjectError::Empty);
        }
        let scans = scans
            .par_iter()
            .map(|(scan, to_part)| Ok((read(&self.scan_path(scan))?, *to_part)));
        let scans: Vec<_> = scans.collect::<Result<_, ProjectError>>()?;
        let whole = surface(scans.iter().map(|(cloud, motion)| (cloud, *motion)))
            .map_err(ProjectError::NoAxes)?;
        let found = own_axes(&whole);
        let mut tree = self.tree.clone();
        tree.to_axes = Some(Motion(found.motion));
        self.save(tree)?;
        Ok(found)
    }

    /// Goes back to the axes of the first scan. Call [`Self::combine`] afterwards.
    pub fn reset_axes(&mut self) -> Result<(), ProjectError> {
        let mut tree = self.tree.clone();
        tree.to_axes = None;
        self.save(tree)
    }

    /// Whether the part has its own axes, and not those of the first scan.
    pub fn has_own_axes(&self) -> bool {
        self.tree.to_axes.is_some()
    }

    /// Every scan in its place on the part, along the part's axes.
    pub fn placed_scans(&self) -> Result<Vec<PlacedScan>, ProjectError> {
        let scans: Vec<_> = self.tree.scans().collect();
        let placed = scans.par_iter().map(|(scan, to_part)| {
            let mut cloud = read(&self.scan_path(scan))?;
            let place = (self.tree.to_axes() * to_part).cast::<f32>();
            for point in &mut cloud.points {
                point.position = place * point.position;
                point.to_scanner = place * point.to_scanner;
            }
            for marker in &mut cloud.markers {
                *marker = place * *marker;
            }
            Ok(PlacedScan {
                name: scan.name.clone(),
                cloud,
            })
        });
        placed.collect()
    }

    /// The clean cloud as it was last merged. `None` when it is missing.
    pub fn combined(&self) -> Result<Option<Cloud>, ProjectError> {
        let path = self.folder.join(COMBINED_FILE);
        path.is_file().then(|| read(&path)).transpose()
    }

    /// Merges all scans into one clean cloud and writes it. Returns its path and
    /// its points. Without scans the file goes away.
    pub fn combine(&self, spacing: Spacing) -> Result<(PathBuf, Vec<ColoredPoint>), ProjectError> {
        let path = self.folder.join(COMBINED_FILE);
        let scans: Vec<_> = self.tree.scans().collect();
        if scans.is_empty() {
            return match fs::remove_file(&path) {
                Err(source) if source.kind() != io::ErrorKind::NotFound => {
                    Err(ProjectError::File { path, source })
                }
                _ => Ok((path, Vec::new())),
            };
        }
        let to_axes = self.tree.to_axes();
        let scans = scans
            .par_iter()
            .map(|(scan, to_part)| Ok((read(&self.scan_path(scan))?, to_axes * to_part)));
        let scans: Vec<_> = scans.collect::<Result<_, ProjectError>>()?;
        let points = merge(&scans, spacing.0);
        // In one go, so that a crash never leaves half a file.
        let new = path.with_extension("new");
        write_colored_ply(&new, &points, &[]).map_err(|source| ProjectError::Scan {
            path: new.clone(),
            source,
        })?;
        fs::rename(&new, &path).map_err(|source| ProjectError::File {
            path: path.clone(),
            source,
        })?;
        Ok((path, points))
    }

    /// The part was not moved, so the markers on the plate show the place.
    fn place_in_position(
        &self,
        cloud: &Cloud,
        position: &Position,
    ) -> Result<(Isometry3<f64>, Placed), ProjectError> {
        let others = position.scans.iter().map(|scan| {
            let other = read(&self.scan_path(scan))?;
            Ok((other, scan.to_position.0))
        });
        let others: Vec<_> = others.collect::<Result<_, ProjectError>>()?;
        let (moved, fixed) = rayon::join(
            || surface([cloud_at_rest(cloud)]),
            || surface(others.iter().map(|(cloud, motion)| (cloud, *motion))),
        );
        let (moved, fixed) = (moved?, fixed?);
        let seen = to_f64(&cloud.markers);
        let by_markers = others.iter().filter_map(|(other, to_position)| {
            let pose = find_pose(&seen, &to_f64(&other.markers), &Isometry3::identity())?;
            Some((pose.pairs.len(), to_position * pose.motion))
        });
        let Some((shared, motion)) = by_markers.max_by_key(|(shared, _)| *shared) else {
            let found = align(&moved, &fixed)?;
            return Ok((found.motion, Placed::ByShape(found)));
        };
        let fit = measure(&moved, &fixed, &motion);
        if fit.overlap < MIN_SHARED || drift(&moved, &fixed, &motion) > MAX_DRIFT {
            return Err(ProjectError::Moved);
        }
        Ok((motion, Placed::ByMarkers(shared, fit)))
    }

    /// The part was moved, so only its shape shows the place.
    fn place_on_part(
        &self,
        cloud: &Cloud,
        matches: Option<&[Match; 3]>,
    ) -> Result<(Isometry3<f64>, Placed), ProjectError> {
        let scans: Vec<_> = self.tree.scans().collect();
        if scans.is_empty() {
            // Checks that later scans can be aligned to it.
            surface([cloud_at_rest(cloud)])?;
            return Ok((Isometry3::identity(), Placed::First));
        }
        let others = scans
            .par_iter()
            .map(|(scan, to_part)| Ok((read(&self.scan_path(scan))?, *to_part)));
        let others: Vec<_> = others.collect::<Result<_, ProjectError>>()?;
        let (moved, fixed) = rayon::join(
            || surface([cloud_at_rest(cloud)]),
            || surface(others.iter().map(|(cloud, motion)| (cloud, *motion))),
        );
        let (moved, fixed) = (moved?, fixed?);
        if let Some(matches) = matches {
            let found = align_by_points(&moved, &fixed, matches)?;
            return Ok((found.motion, Placed::ByPoints(found)));
        }
        let found = align(&moved, &fixed)?;
        Ok((found.motion, Placed::ByShape(found)))
    }

    /// Spreads the small errors over all positions. The first one stays.
    fn balance(&self, tree: &mut Tree) -> Result<(), ProjectError> {
        // The second one was just fitted to the first.
        if tree.positions.len() < 3 {
            return Ok(());
        }
        let surfaces = tree.positions.par_iter().map(|position| {
            let clouds = position.scans.iter().map(|scan| {
                let cloud = read(&self.scan_path(scan))?;
                Ok((cloud, scan.to_position.0))
            });
            let clouds: Vec<_> = clouds.collect::<Result<_, ProjectError>>()?;
            Ok(surface(
                clouds.iter().map(|(cloud, motion)| (cloud, *motion)),
            )?)
        });
        let surfaces: Vec<_> = surfaces.collect::<Result<_, ProjectError>>()?;
        let motions: Vec<_> = tree.positions.iter().map(|p| p.to_part.0).collect();
        for (position, motion) in tree.positions.iter_mut().zip(balance(&surfaces, &motions)) {
            position.to_part = Motion(motion);
        }
        Ok(())
    }

    fn scan_path(&self, scan: &Scan) -> PathBuf {
        self.folder.join(SCAN_FOLDER).join(&scan.file)
    }

    /// Replaces the file in one go, so that a crash never leaves half a tree.
    fn save(&mut self, tree: Tree) -> Result<(), ProjectError> {
        let path = self.folder.join(TREE_FILE);
        let text = toml::to_string(&tree).map_err(|error| ProjectError::Damaged {
            path: path.clone(),
            problem: error.to_string(),
        })?;
        let new = path.with_extension("new");
        fs::write(&new, text)
            .and_then(|()| fs::rename(&new, &path))
            .map_err(|source| ProjectError::File { path, source })?;
        self.tree = tree;
        Ok(())
    }
}

fn cloud_at_rest(cloud: &Cloud) -> (&Cloud, Isometry3<f64>) {
    (cloud, Isometry3::identity())
}

/// The surface of several scans together.
fn surface<'a>(
    clouds: impl IntoIterator<Item = (&'a Cloud, Isometry3<f64>)>,
) -> Result<Surface, AlignError> {
    let points = clouds.into_iter().flat_map(|(cloud, motion)| {
        let points = cloud.points.iter();
        points.map(move |p| {
            let to_scanner: Vector3<f64> = p.to_scanner.cast();
            (motion * p.position.cast::<f64>(), motion * to_scanner)
        })
    });
    Surface::new(&points.collect::<Vec<_>>())
}

fn to_f64(markers: &[Point3<f32>]) -> Vec<Point3<f64>> {
    markers.iter().map(|m| m.cast()).collect()
}

fn read(path: &Path) -> Result<Cloud, ProjectError> {
    read_ply(path).map_err(|source| ProjectError::Scan {
        path: path.into(),
        source,
    })
}

fn make_folder(path: &Path) -> Result<(), ProjectError> {
    fs::create_dir_all(path).map_err(|source| ProjectError::File {
        path: path.into(),
        source,
    })
}

#[cfg(test)]
mod tests;
