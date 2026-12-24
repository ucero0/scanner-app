//! What the user chose for the window, kept in a file between starts (story
//! U-11).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::mouse::Preset;
use crate::origin::OriginEyes;
use crate::scene::Guides;
use crate::settings_file;

const NAME: &str = "window.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub mouse: Preset,
    pub is_dark: bool,
    pub shows_grid: bool,
    pub shows_origin: bool,
    pub origin_eyes: OriginEyes,
    /// Asks GitHub at the start and once a day whether there is a newer version.
    pub looks_for_updates: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mouse: Preset::default(),
            is_dark: true,
            shows_grid: true,
            shows_origin: true,
            origin_eyes: OriginEyes::default(),
            looks_for_updates: true,
        }
    }
}

impl Preferences {
    /// The usual ones when there are none yet, or when they can't be read.
    pub fn load() -> Self {
        settings_file::read(&settings_file::place(NAME)).unwrap_or_default()
    }

    pub fn guides(&self) -> Guides {
        Guides {
            grid: self.shows_grid,
            origin: self.shows_origin.then_some(self.origin_eyes),
        }
    }

    pub fn save(&self) -> Result<()> {
        settings_file::write(&settings_file::place(NAME), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::origin::OriginItem;

    #[test]
    fn choices_survive_and_newer_ones_are_left_out() {
        let chosen = Preferences {
            mouse: Preset::Blender,
            is_dark: false,
            shows_grid: false,
            shows_origin: false,
            origin_eyes: OriginEyes::default().with(OriginItem::XY, true),
            looks_for_updates: false,
        };
        let text = toml::to_string(&chosen).unwrap();
        assert_eq!(toml::from_str::<Preferences>(&text).unwrap(), chosen);
        let newer = "mouse = \"Blender\"\nsomething_new = 3";
        let read: Preferences = toml::from_str(newer).unwrap();
        assert_eq!(read.mouse, Preset::Blender);
    }
}
