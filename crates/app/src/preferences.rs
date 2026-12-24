//! What the user chose for the window, kept in a file between starts (story
//! U-11).

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use engine::library::{self, Kind};
use serde::{Deserialize, Serialize};

use crate::log_file;
use crate::mouse::Preset;
use crate::origin::OriginEyes;
use crate::scene::Guides;

const NAME: &str = "window.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub mouse: Preset,
    pub is_dark: bool,
    pub shows_grid: bool,
    pub shows_origin: bool,
    pub origin_eyes: OriginEyes,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mouse: Preset::default(),
            is_dark: true,
            shows_grid: true,
            shows_origin: true,
            origin_eyes: OriginEyes::default(),
        }
    }
}

/// In the folder of the log, beside the saved scans.
fn file() -> PathBuf {
    library::home(Kind::Scan)
        .with_file_name(log_file::FOLDER)
        .join(NAME)
}

impl Preferences {
    /// The usual ones when there are none yet, or when they can't be read.
    pub fn load() -> Self {
        let Ok(text) = fs::read_to_string(file()) else {
            return Self::default();
        };
        Self::read(&text)
    }

    fn read(text: &str) -> Self {
        toml::from_str(text).unwrap_or_else(|error| {
            tracing::warn!("preferences: {error}");
            Self::default()
        })
    }

    pub fn guides(&self) -> Guides {
        Guides {
            grid: self.shows_grid,
            origin: self.shows_origin.then_some(self.origin_eyes),
        }
    }

    pub fn save(&self) -> Result<()> {
        let file = file();
        let text = toml::to_string(self)?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&file, text).with_context(|| format!("could not write {}", file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::origin::OriginItem;

    #[test]
    fn choices_survive_and_damage_does_not_stop_the_window() {
        let chosen = Preferences {
            mouse: Preset::Blender,
            is_dark: false,
            shows_grid: false,
            shows_origin: false,
            origin_eyes: OriginEyes::default().with(OriginItem::XY, true),
        };
        let text = toml::to_string(&chosen).unwrap();
        assert_eq!(Preferences::read(&text), chosen);
        let newer = "mouse = \"Blender\"\nsomething_new = 3";
        assert_eq!(Preferences::read(newer).mouse, Preset::Blender);
        assert_eq!(Preferences::read("mouse = 5"), Preferences::default());
    }
}
