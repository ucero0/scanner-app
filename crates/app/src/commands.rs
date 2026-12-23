//! Everything the ribbon, the bars and the Browser can ask the window to do.

use crate::buttons::Button;
use crate::camera::Side;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    ChooseScanner,
    /// Also continues a paused scan.
    Start,
    Pause,
    Stop,
    Save,
    Press(Button),
    UseTurntable,
    StopTurntable,
    /// Opens a card, or closes it when it is open.
    Toggle(Card),
    CloseProject,
    /// Puts the part on zero along its own axes, or back to those of its first scan.
    AlignOrigin,
    ResetOrigin,
    /// Only the scans of the project, or only its clean cloud.
    ShowPartScans,
    ShowCleanCloud,
    LookFrom(Side),
    Fit,
    ToggleMarkers,
    ToggleCameras,
    ToggleGrid,
    ToggleTheme,
}

/// A form over the 3D view. Only one is open at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Card {
    Scan,
    Turntable,
    NewProject,
    AddScan,
    Merge,
    Cloud(CloudId),
    Preferences,
}

/// A point cloud on screen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CloudId {
    /// The new or opened scan.
    Scan,
    /// All scans of the project in one.
    Clean,
    /// A scan of the project, by name.
    Part(String),
}
