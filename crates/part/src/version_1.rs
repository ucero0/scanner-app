//! Reads parts from before the scans were one flat list. They were sorted into
//! positions: the ways in which the part stood on the plate (story A-11).

use serde::Deserialize;

use crate::tree::{Merge, Motion, Scan, Tree, VERSION};

#[derive(Deserialize)]
pub struct OldTree {
    next_file: u32,
    to_axes: Option<Motion>,
    merge: Option<Merge>,
    #[serde(default, rename = "position")]
    positions: Vec<Position>,
}

#[derive(Deserialize)]
struct Position {
    to_part: Motion,
    #[serde(rename = "scan")]
    scans: Vec<OldScan>,
}

#[derive(Deserialize)]
struct OldScan {
    name: String,
    file: String,
    to_position: Motion,
}

impl From<OldTree> for Tree {
    fn from(old: OldTree) -> Self {
        let scans = (1..).zip(old.positions).flat_map(|(setup, position)| {
            let to_part = position.to_part.0;
            position.scans.into_iter().map(move |scan| Scan {
                name: scan.name,
                file: scan.file,
                setup,
                to_part: Motion(to_part * scan.to_position.0),
            })
        });
        let mut scans: Vec<_> = scans.collect();
        // Files are numbered as they are added. The length puts 1000 after 999.
        scans.sort_by(|a, b| (a.file.len(), &a.file).cmp(&(b.file.len(), &b.file)));
        Self {
            version: VERSION,
            next_file: old.next_file,
            to_axes: old.to_axes,
            merge: old.merge,
            scans,
            waiting: Vec::new(),
        }
    }
}
