//! The scans of one part, kept together on disk (story A-04). Only their
//! movements are stored: the scans themselves never change.

mod tree;
mod version_1;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use alignment::{AlignError, Surface, align, align_by_points, balance, drift, measure, own_axes};
use fusion::{Cloud, ColoredPoint, PlyError, merge, read_ply, write_colored_ply};
use nalgebra::{Isometry3, Point3, Vector3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracking::find_pose;
use version_1::OldTree;

pub use alignment::{Alignment, Base, Evidence, Match, OwnAxes};
pub use tree::{Merge, Motion, Scan, Tree};

const TREE_FILE: &str = "project.toml";
const SCAN_FOLDER: &str = "scans";
/// Removed scans go here, because the part may hold the only copy.
const REMOVED_FOLDER: &str = "removed";
/// The merged body.
const COMBINED_FILE: &str = "combined.ply";
/// When scans that the markers join share less surface, the part was moved.
const MIN_SHARED: f64 = 0.5;
/// When the shape disagrees more with the markers, in millimetres, the part was
/// moved a little. Two pairs of real scans had 0.05 when the part stood still,
/// and a bust turned by about 1 degree had 0.20.
const MAX_DRIFT: f64 = 0.1;

/// What every version of the file starts with.
#[derive(Deserialize)]
struct Saved {
    version: u32,
}

/// A scan of the part with its points, and the movement that puts them there.
struct Moved {
    cloud: Cloud,
    setup: u32,
    to_part: Isometry3<f64>,
}

impl Moved {
    fn at_part(&self) -> (&Cloud, Isometry3<f64>) {
        (&self.cloud, self.to_part)
    }
}

/// Where a new scan belongs.
struct Place {
    setup: u32,
    to_part: Isometry3<f64>,
    how: Placed,
}

pub struct Part {
    folder: PathBuf,
    tree: Tree,
}

/// The distance between the points of the merged cloud, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f32", into = "f32")]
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

impl TryFrom<f32> for Spacing {
    type Error = &'static str;

    fn try_from(millimetres: f32) -> Result<Self, Self::Error> {
        Self::new(millimetres).ok_or("the point spacing is out of range")
    }
}

impl From<Spacing> for f32 {
    fn from(spacing: Spacing) -> Self {
        spacing.0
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
pub enum PartError {
    #[error("there is no part in {}", .0.display())]
    NoPart(PathBuf),
    #[error("could not use {}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("could not use {}", path.display())]
    Scan { path: PathBuf, source: PlyError },
    #[error("{} is damaged: {problem}", path.display())]
    Damaged { path: PathBuf, problem: String },
    #[error("this part was made by a newer version of the app")]
    Newer,
    #[error("a name must not be empty")]
    NoName,
    #[error("there is already a scan called {0}")]
    NameTaken(String),
    #[error("there is no scan called {0}")]
    NoScan(String),
    #[error("the part has no scans yet")]
    Empty,
    #[error("the part's own axes were not found")]
    NoAxes(#[source] AlignError),
    #[error("the scan was not added")]
    NotAligned(#[from] AlignError),
}

/// Whether the folder has a part in it.
pub fn is_part(folder: &Path) -> bool {
    folder.join(TREE_FILE).is_file()
}

impl Part {
    pub fn open(folder: &Path) -> Result<Self, PartError> {
        let path = folder.join(TREE_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(PartError::NoPart(folder.into()));
            }
            Err(source) => return Err(PartError::File { path, source }),
        };
        let damaged = |error: toml::de::Error| PartError::Damaged {
            path: path.clone(),
            problem: error.to_string(),
        };
        let mut tree = match toml::from_str(&text).map_err(damaged)? {
            Saved { version: 1 } => toml::from_str::<OldTree>(&text).map_err(damaged)?.into(),
            Saved {
                version: tree::VERSION,
            } => toml::from_str::<Tree>(&text).map_err(damaged)?,
            Saved { .. } => return Err(PartError::Newer),
        };
        if tree.merge.is_none() && folder.join(COMBINED_FILE).is_file() {
            // Made before merging was a feature that is saved.
            tree.merge = Some(Merge::default());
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

    /// In the order in which they were added.
    pub fn scans(&self) -> &[Scan] {
        &self.tree.scans
    }

    /// Finds the place of a scan by itself, copies it into the part and adjusts
    /// all scans together. After an error the part is as before.
    pub fn add(&mut self, file: &Path, name: &str) -> Result<Placed, PartError> {
        self.add_with(file, name, None)
    }

    /// Like [`Self::add`], when the shape alone is not enough. Each match is a
    /// place in the file and the same place on the part, as in
    /// [`Self::placed_scans`].
    pub fn add_by_points(
        &mut self,
        file: &Path,
        name: &str,
        matches: &[Match; 3],
    ) -> Result<Placed, PartError> {
        let to_part = self.tree.to_axes().inverse();
        let matches = matches.map(|[in_file, shown]| [in_file, to_part * shown]);
        self.add_with(file, name, Some(&matches))
    }

    fn add_with(
        &mut self,
        file: &Path,
        name: &str,
        matches: Option<&[Match; 3]>,
    ) -> Result<Placed, PartError> {
        if name.trim().is_empty() {
            return Err(PartError::NoName);
        }
        if self.tree.scans.iter().any(|scan| scan.name == name) {
            return Err(PartError::NameTaken(name.into()));
        }
        let place = self.place(&read(file)?, matches)?;
        let mut tree = self.tree.clone();
        let scan = Scan {
            name: name.into(),
            file: format!("{:03}.ply", tree.next_file),
            setup: place.setup,
            to_part: Motion(place.to_part),
        };
        tree.next_file += 1;
        let copy = self.scan_path(&scan);
        tree.scans.push(scan);
        make_folder(&self.folder.join(SCAN_FOLDER))?;
        fs::copy(file, &copy).map_err(|source| PartError::File { path: copy, source })?;
        self.balance(&mut tree)?;
        self.save(tree)?;
        Ok(place.how)
    }

    /// Takes out all these scans or none, and also undoes the merge if `and_merge`.
    /// The files of the scans are moved to a folder of their own, not deleted.
    /// Returns where they are now.
    pub fn remove(&mut self, names: &[String], and_merge: bool) -> Result<Vec<PathBuf>, PartError> {
        let mut tree = self.tree.clone();
        let take = |name: &String| {
            let scan = tree.remove(name);
            scan.ok_or_else(|| PartError::NoScan(name.clone()))
        };
        let scans: Vec<Scan> = names.iter().map(take).collect::<Result<_, _>>()?;
        if and_merge {
            // The file first: while it is there, the part counts as merged.
            self.forget_merged_body()?;
            tree.merge = None;
        }
        let folder = self.folder.join(REMOVED_FOLDER);
        make_folder(&folder)?;
        // The tree first: a file that nobody names does no harm, but a missing
        // one does.
        self.save(tree)?;
        // One that can't be moved doesn't keep the others back.
        let moved: Vec<_> = scans
            .iter()
            .map(|scan| {
                let to = folder.join(&scan.file);
                match fs::rename(self.scan_path(scan), &to) {
                    Ok(()) => Ok(to),
                    Err(source) => Err(PartError::File { path: to, source }),
                }
            })
            .collect();
        moved.into_iter().collect()
    }

    /// Turns and moves the whole part so that it stands on zero along its own
    /// axes. The scans fit together as before. Call [`Self::rebuild`] afterwards.
    pub fn align_axes(&mut self) -> Result<OwnAxes, PartError> {
        if self.tree.scans.is_empty() {
            return Err(PartError::Empty);
        }
        let whole = surface(self.read_scans()?.iter().map(Moved::at_part));
        let whole = whole.map_err(PartError::NoAxes)?;
        let found = own_axes(&whole);
        let mut tree = self.tree.clone();
        tree.to_axes = Some(Motion(found.motion));
        self.save(tree)?;
        Ok(found)
    }

    /// Goes back to the axes of the first scan. Call [`Self::rebuild`] afterwards.
    pub fn reset_axes(&mut self) -> Result<(), PartError> {
        let mut tree = self.tree.clone();
        tree.to_axes = None;
        self.save(tree)
    }

    /// Moves the part from the axes of its first scan to its own. `None` while
    /// it has none.
    pub fn own_axes(&self) -> Option<Isometry3<f64>> {
        self.tree.to_axes.map(|motion| motion.0)
    }

    pub fn merge(&self) -> Option<Merge> {
        self.tree.merge
    }

    /// Adds the merge, or changes it. Call [`Self::rebuild`] afterwards.
    pub fn set_merge(&mut self, merge: Merge) -> Result<(), PartError> {
        if self.tree.scans.is_empty() {
            return Err(PartError::Empty);
        }
        let mut tree = self.tree.clone();
        tree.merge = Some(merge);
        self.save(tree)
    }

    /// The scans are separate bodies again.
    pub fn delete_merge(&mut self) -> Result<(), PartError> {
        // The file first: while it is there, the part counts as merged.
        self.forget_merged_body()?;
        let mut tree = self.tree.clone();
        tree.merge = None;
        self.save(tree)
    }

    /// The merged body can be calculated again at any time.
    fn forget_merged_body(&self) -> Result<(), PartError> {
        let path = self.folder.join(COMBINED_FILE);
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                Err(PartError::File { path, source })
            }
            _ => Ok(()),
        }
    }

    /// Every scan in its place on the part, along the part's axes.
    pub fn placed_scans(&self) -> Result<Vec<PlacedScan>, PartError> {
        let placed = self.tree.scans.par_iter().map(|scan| {
            let mut cloud = read(&self.scan_path(scan))?;
            let place = (self.tree.to_axes() * scan.to_part.0).cast::<f32>();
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

    /// The merged body as it was last calculated. `None` when it is missing.
    pub fn merged_body(&self) -> Result<Option<Cloud>, PartError> {
        let path = self.folder.join(COMBINED_FILE);
        path.is_file().then(|| read(&path)).transpose()
    }

    /// Calculates the merged body again and writes it. Returns its path and its
    /// points, or `None` when there is no merge or nothing to join.
    pub fn rebuild(&self) -> Result<Option<(PathBuf, Vec<ColoredPoint>)>, PartError> {
        let path = self.folder.join(COMBINED_FILE);
        let has_scans = !self.tree.scans.is_empty();
        let Some(feature) = self.tree.merge.filter(|_| has_scans) else {
            self.forget_merged_body()?;
            return Ok(None);
        };
        let to_axes = self.tree.to_axes();
        let scans = self.read_scans()?.into_iter();
        let scans: Vec<_> = scans.map(|s| (s.cloud, to_axes * s.to_part)).collect();
        let points = merge(&scans, feature.spacing.0);
        // In one go, so that a crash never leaves half a file.
        let new = path.with_extension("new");
        write_colored_ply(&new, &points, &[]).map_err(|source| PartError::Scan {
            path: new.clone(),
            source,
        })?;
        fs::rename(&new, &path).map_err(|source| PartError::File {
            path: path.clone(),
            source,
        })?;
        Ok(Some((path, points)))
    }

    fn place(&self, cloud: &Cloud, matches: Option<&[Match; 3]>) -> Result<Place, PartError> {
        // Also checks that later scans can be aligned to it.
        let moved = surface([(cloud, Isometry3::identity())])?;
        let setup = self.tree.new_setup();
        if self.tree.scans.is_empty() {
            return Ok(Place {
                setup,
                to_part: Isometry3::identity(),
                how: Placed::First,
            });
        }
        let others = self.read_scans()?;
        if matches.is_none()
            && let Some(place) = place_by_markers(cloud, &moved, &others)?
        {
            return Ok(place);
        }
        let fixed = surface(others.iter().map(Moved::at_part))?;
        let (to_part, how) = if let Some(matches) = matches {
            let found = align_by_points(&moved, &fixed, matches)?;
            (found.motion, Placed::ByPoints(found))
        } else {
            let found = align(&moved, &fixed)?;
            (found.motion, Placed::ByShape(found))
        };
        Ok(Place {
            setup,
            to_part,
            how,
        })
    }

    /// Spreads the small errors over all setups. The first one stays.
    fn balance(&self, tree: &mut Tree) -> Result<(), PartError> {
        let setups = tree.setups();
        // The second one was just fitted to the first.
        if setups.len() < 3 {
            return Ok(());
        }
        // Every setup moves with its first scan.
        let places: Vec<_> = setups.iter().map(|scans| scans[0].to_part.0).collect();
        let surfaces = setups.par_iter().zip(&places).map(|(scans, place)| {
            let scans = scans.iter().map(|scan| self.read_scan(scan));
            let scans: Vec<_> = scans.collect::<Result<_, PartError>>()?;
            let to_setup = place.inverse();
            Ok(surface(
                scans.iter().map(|s| (&s.cloud, to_setup * s.to_part)),
            )?)
        });
        let surfaces: Vec<_> = surfaces.collect::<Result<_, PartError>>()?;
        let numbers: Vec<_> = setups.iter().map(|scans| scans[0].setup).collect();
        let balanced = balance(&surfaces, &places);
        // The first one is left out, so that rounding never moves it.
        for ((number, before), after) in numbers.iter().zip(&places).zip(balanced).skip(1) {
            let change = after * before.inverse();
            for scan in tree.scans.iter_mut().filter(|s| s.setup == *number) {
                scan.to_part.0 = change * scan.to_part.0;
            }
        }
        Ok(())
    }

    fn read_scans(&self) -> Result<Vec<Moved>, PartError> {
        let scans = self.tree.scans.par_iter().map(|scan| self.read_scan(scan));
        scans.collect()
    }

    fn read_scan(&self, scan: &Scan) -> Result<Moved, PartError> {
        Ok(Moved {
            cloud: read(&self.scan_path(scan))?,
            setup: scan.setup,
            to_part: scan.to_part.0,
        })
    }

    fn scan_path(&self, scan: &Scan) -> PathBuf {
        self.folder.join(SCAN_FOLDER).join(&scan.file)
    }

    /// Replaces the file in one go, so that a crash never leaves half a tree.
    fn save(&mut self, tree: Tree) -> Result<(), PartError> {
        let path = self.folder.join(TREE_FILE);
        let text = toml::to_string(&tree).map_err(|error| PartError::Damaged {
            path: path.clone(),
            problem: error.to_string(),
        })?;
        let new = path.with_extension("new");
        fs::write(&new, text)
            .and_then(|()| fs::rename(&new, &path))
            .map_err(|source| PartError::File { path, source })?;
        self.tree = tree;
        Ok(())
    }
}

/// The place that the markers on the plate show. `None` when they are not
/// recognised, or when the shape disagrees because the part was moved on the
/// plate.
fn place_by_markers(
    cloud: &Cloud,
    moved: &Surface,
    others: &[Moved],
) -> Result<Option<Place>, PartError> {
    let seen = to_f64(&cloud.markers);
    let found = others.par_iter().filter_map(|other| {
        let pose = find_pose(&seen, &to_f64(&other.cloud.markers), &Isometry3::identity())?;
        Some((other.setup, pose.pairs.len(), other.to_part * pose.motion))
    });
    let mut found: Vec<_> = found.collect();
    found.sort_by_key(|(_, shared, _)| Reverse(*shared));
    let mut tried = HashSet::new();
    // The part can have stood in several ways on the same plate.
    for (setup, shared, to_part) in found {
        if !tried.insert(setup) {
            continue;
        }
        let same = others.iter().filter(|other| other.setup == setup);
        let fixed = surface(same.map(Moved::at_part))?;
        let fit = measure(moved, &fixed, &to_part);
        if fit.overlap >= MIN_SHARED && drift(moved, &fixed, &to_part) <= MAX_DRIFT {
            return Ok(Some(Place {
                setup,
                to_part,
                how: Placed::ByMarkers(shared, fit),
            }));
        }
    }
    Ok(None)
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

fn read(path: &Path) -> Result<Cloud, PartError> {
    read_ply(path).map_err(|source| PartError::Scan {
        path: path.into(),
        source,
    })
}

fn make_folder(path: &Path) -> Result<(), PartError> {
    fs::create_dir_all(path).map_err(|source| PartError::File {
        path: path.into(),
        source,
    })
}

#[cfg(test)]
mod tests;
