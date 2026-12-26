//! The Open card: the parts, saved scans and recordings on disk.

use std::path::{Path, PathBuf};

use eframe::egui::Ui;
use engine::library::{Entry, Kind};
use solidcraft_ui_kit as ui_kit;

use crate::forms;

const KINDS: [Kind; 3] = [Kind::Part, Kind::Scan, Kind::Recording];

pub struct OpenCard {
    pub kind: Kind,
    chosen: Option<PathBuf>,
}

impl OpenCard {
    pub fn new() -> Self {
        Self {
            kind: Kind::Part,
            chosen: None,
        }
    }

    pub fn chosen(&self) -> Option<&Path> {
        self.chosen.as_deref()
    }

    /// `entries` are the files of the chosen kind.
    pub fn rows(&mut self, ui: &mut Ui, entries: &[Entry]) {
        if let Some(kind) = forms::choice(ui, "Kind", self.kind, &KINDS, name) {
            self.kind = kind;
            self.chosen = None;
            // The entries are still those of the other kind.
            return;
        }
        let entries = entries.iter().map(|e| (e.name.as_str(), e.path.as_path()));
        let entries: Vec<_> = entries.collect();
        ui_kit::row(ui, "Name", |ui| {
            forms::file_choice(ui, "file to open", &entries, &mut self.chosen)
        });
        forms::note(ui, explanation(self.kind));
    }
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Part => "Part",
        Kind::Scan => "Saved Scan",
        Kind::Recording => "Recording",
    }
}

fn explanation(kind: Kind) -> &'static str {
    match kind {
        Kind::Part => "Shows the part with its scans. An open part is closed; it is saved already.",
        Kind::Scan => "Shows the scan by itself. An open part is closed; it is saved already.",
        Kind::Recording => {
            "Plays it as a new scan at once. The scanner's light stays off and the table still."
        }
    }
}
