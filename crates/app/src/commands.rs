//! Everything the ribbon, the bars and the Browser can ask the window to do.

use device_api::Button;

use crate::camera::Side;
use crate::mouse::Preset;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Goes to the engine as it is.
    Engine(engine::Command),
    /// Empties the view for the next scan with the scanner.
    NewScan,
    /// Also continues a paused scan.
    Start,
    /// Saves the scan and adds it to the part, or to a new one.
    Save,
    Press(Button),
    /// Opens a card, or closes it when it is open.
    Toggle(Card),
    ClosePart,
    /// Joins the scans of the part, or opens the form when they are joined.
    MergeBodies,
    DeleteMerge,
    /// Takes scans out of the part, by name.
    TakeOut(Vec<String>),
    /// Hides the other clouds of the part.
    ShowOnly(BodyId),
    /// Puts the part on zero along its own axes, or back to those of its first scan.
    AlignOrigin,
    ResetOrigin,
    /// Only the scans of the part, or only its merged body.
    ShowPartScans,
    ShowMergedBody,
    LookFrom(Side),
    Fit,
    /// Whether the view of a running scan looks from the scanner.
    ToggleScannerView,
    ToggleMarkers,
    ToggleCameras,
    ToggleGrid,
    ToggleOrigin,
    ToggleTheme,
    UseMouse(Preset),
    /// Asks GitHub for a newer version and shows the answer.
    LookForUpdate,
    /// Whether the app asks by itself.
    ToggleUpdateChecks,
    /// The button in the title bar goes away until the next version.
    SkipUpdate,
    /// It goes away for some days.
    PostponeUpdate,
    /// Closes the app and starts the new version.
    InstallUpdate,
}

impl<T: Into<engine::Command>> From<T> for Command {
    fn from(command: T) -> Self {
        Self::Engine(command.into())
    }
}

/// A form over the 3D view. Only one is open at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Card {
    Scan,
    Turntable,
    /// Saved scans, recordings and parts.
    Open,
    NewPart,
    AddScan(Placing),
    OriginFromFaces,
    OriginFromSymmetry,
    Merge,
    Body(BodyId),
    Preferences,
    Update,
}

impl Card {
    /// Whether one button of the toolbar opens and closes both.
    pub fn has_same_button(&self, other: &Self) -> bool {
        let is_by_points = |card: &Self| match card {
            Self::AddScan(placing) => Some(*placing == Placing::ThreePoints),
            _ => None,
        };
        self == other || is_by_points(self).is_some_and(|one| Some(one) == is_by_points(other))
    }
}

/// A body: a point cloud on screen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BodyId {
    /// The new or opened scan.
    Scan,
    /// All scans of the part in one.
    Merged,
    /// A scan of the part, by name.
    OfPart(String),
    /// A scan of the part that has no place yet, by name.
    Waiting(String),
}

/// How a new scan finds its place in the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placing {
    /// By itself, from the markers and the shape.
    Automatic,
    /// The user looks through the places where it fits.
    Places,
    /// The user clicks the same three places on it and on the part.
    ThreePoints,
}

impl Placing {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Places, Self::ThreePoints];

    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "Markers and Shape",
            Self::Places => "Possible Places",
            Self::ThreePoints => "3 Points",
        }
    }
}
