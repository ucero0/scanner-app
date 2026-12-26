//! A part as it is saved: its scans in one flat list, each with the movement
//! that puts it in its place (stories A-04 and A-11).

use nalgebra::{Isometry3, Quaternion, Translation3, UnitQuaternion};
use serde::{Deserialize, Serialize};

use crate::Spacing;

/// What older versions of the app can read too.
pub const VERSION: u32 = 2;
/// With scans that wait for a place, which older versions would lose.
pub const VERSION_WAITING: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub version: u32,
    /// Counts up and never goes back, so that no file name is used twice.
    pub next_file: u32,
    /// Moves points of the part to its own axes (story A-10). `None` while the
    /// first scan decides where zero is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_axes: Option<Motion>,
    /// Joins all scans into one body. `None` while they are separate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<Merge>,
    /// In the order in which they were added.
    #[serde(default, rename = "scan")]
    pub scans: Vec<Scan>,
    /// Scans of the part whose place is not known yet (story A-12).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<Waiting>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub name: String,
    /// In the part's folder for scans.
    pub file: String,
}

/// The feature that joins all scans into one clean body, like SolidCraft's
/// Combine. It is calculated again whenever the scans change.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Merge {
    /// In millimetres.
    pub spacing: Spacing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    pub name: String,
    /// In the part's folder for scans.
    pub file: String,
    /// Scans with the same number saw the part at the same place on the plate.
    /// The markers join them, so they only move together.
    pub setup: u32,
    /// Moves the points in the file to the part.
    pub to_part: Motion,
}

/// A turn and a shift, in a form that reads back exactly.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SavedMotion", into = "SavedMotion")]
pub struct Motion(pub Isometry3<f64>);

#[derive(Serialize, Deserialize)]
struct SavedMotion {
    /// A quaternion: x, y, z and w.
    turn: [f64; 4],
    /// In millimetres.
    shift: [f64; 3],
}

impl From<Motion> for SavedMotion {
    fn from(Motion(motion): Motion) -> Self {
        Self {
            turn: motion.rotation.coords.into(),
            shift: motion.translation.vector.into(),
        }
    }
}

impl TryFrom<SavedMotion> for Motion {
    type Error = &'static str;

    fn try_from(saved: SavedMotion) -> Result<Self, Self::Error> {
        let turn = Quaternion::from_vector(saved.turn.into());
        let is_turn = (turn.norm() - 1.0).abs() < 1e-6;
        if !is_turn || !saved.shift.iter().all(|v| v.is_finite()) {
            return Err("a movement is damaged");
        }
        Ok(Self(Isometry3::from_parts(
            Translation3::from(saved.shift),
            UnitQuaternion::new_unchecked(turn),
        )))
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            version: VERSION,
            next_file: 1,
            to_axes: None,
            merge: None,
            scans: Vec::new(),
            waiting: Vec::new(),
        }
    }
}

impl Tree {
    /// The scans of every setup, in the order of their first scans.
    pub fn setups(&self) -> Vec<Vec<&Scan>> {
        let mut setups: Vec<Vec<&Scan>> = Vec::new();
        for scan in &self.scans {
            match setups.iter_mut().find(|s| s[0].setup == scan.setup) {
                Some(setup) => setup.push(scan),
                None => setups.push(vec![scan]),
            }
        }
        setups
    }

    /// For a scan that no markers join to the others.
    pub fn new_setup(&self) -> u32 {
        self.scans
            .iter()
            .map(|s| s.setup)
            .max()
            .map_or(1, |n| n + 1)
    }

    /// The movement from the part to where it is shown and exported.
    pub fn to_axes(&self) -> Isometry3<f64> {
        self.to_axes
            .map_or_else(Isometry3::identity, |motion| motion.0)
    }

    /// The oldest version that can hold it.
    pub fn version(&self) -> u32 {
        if self.waiting.is_empty() {
            VERSION
        } else {
            VERSION_WAITING
        }
    }

    pub fn has_name(&self, name: &str) -> bool {
        let mut names = self.scans.iter().map(|scan| &scan.name);
        names.any(|n| n == name) || self.waiting.iter().any(|scan| scan.name == name)
    }

    /// Takes a scan out and returns its file. The others keep their places.
    pub fn remove(&mut self, name: &str) -> Option<String> {
        if let Some(index) = self.waiting.iter().position(|scan| scan.name == name) {
            return Some(self.waiting.remove(index).file);
        }
        let index = self.scans.iter().position(|scan| scan.name == name)?;
        let scan = self.scans.remove(index);
        if self.scans.is_empty() {
            // The next first scan can lie anywhere.
            self.to_axes = None;
            self.merge = None;
        }
        Some(scan.file)
    }
}
