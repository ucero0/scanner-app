//! Everything the ribbon, the bars and the Browser can ask the window to do.

use crate::buttons::Button;
use crate::camera::Side;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Empties the view for the next scan with the scanner.
    NewScan,
    /// Also continues a paused scan.
    Start,
    Pause,
    Stop,
    /// Saves the scan and adds it to the part, or to a new one.
    Save,
    Press(Button),
    UseTurntable,
    StopTurntable,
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
    ToggleMarkers,
    ToggleCameras,
    ToggleGrid,
    ToggleOrigin,
    ToggleTheme,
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
