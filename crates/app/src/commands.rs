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
    NewPart,
    AddScan,
    Merge,
    Body(BodyId),
    Preferences,
    Update,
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
}
