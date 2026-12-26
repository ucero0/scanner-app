//! What is on the toolbar, as data: tabs, groups and tools with fixed ids. It has
//! the shape of SolidCraft's own table (`Section` in its `engine/src/ribbon.rs`), so
//! that the Scan tab can move there one day (story U-14). `offers.rs` decides what
//! is possible now, and `ribbon.rs` draws.

use crate::camera::Side;
use device_api::Button;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Scanning, and everything that is done with the point clouds.
    Scan,
    View,
}

impl Tab {
    pub const ALL: [Self; 2] = [Self::Scan, Self::View];

    pub fn name(self) -> &'static str {
        match self {
            Self::Scan => "Scan",
            Self::View => "View",
        }
    }
}

/// A group of a tab.
pub struct Section {
    pub tab: Tab,
    pub name: &'static str,
    /// The first so many tools have a button. The menu of the group has them all.
    pub promoted: usize,
    pub tools: &'static [Tool],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    NewScan,
    ScanSettings,
    Start,
    Pause,
    Stop,
    Save,
    /// One of the scanner's own buttons.
    Press(Button),
    UseTable,
    MoveTable,
    StopTable,
    ConnectTable,
    DisconnectTable,
    NewPart,
    Open,
    ClosePart,
    AddScan,
    EditCloud,
    ShowOnly,
    TakeOut,
    AlignOrigin,
    OriginFromFaces,
    OriginFromSymmetry,
    AlignByPoints,
    ResetOrigin,
    MergeBodies,
    DeleteMerge,
    ShowScans,
    ShowMerged,
    LookFrom(Side),
    Fit,
    ScannerView,
    Markers,
    Cameras,
    Grid,
    Origin,
    DarkTheme,
    Preferences,
}

pub struct Spec {
    /// Stays the same. A tool that stands for one command of the engine has its id.
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub help: &'static str,
}

pub const SECTIONS: &[Section] = &[
    Section {
        tab: Tab::Scan,
        name: "Prepare",
        promoted: 2,
        tools: &[Tool::NewScan, Tool::ScanSettings],
    },
    Section {
        tab: Tab::Scan,
        name: "Capture",
        promoted: 4,
        tools: &[
            Tool::Start,
            Tool::Pause,
            Tool::Stop,
            Tool::Save,
            Tool::Press(Button::Play),
            Tool::Press(Button::Mode),
            Tool::Press(Button::Plus),
            Tool::Press(Button::Minus),
        ],
    },
    Section {
        tab: Tab::Scan,
        name: "Turntable",
        promoted: 3,
        tools: &[
            Tool::UseTable,
            Tool::MoveTable,
            Tool::StopTable,
            Tool::ConnectTable,
            Tool::DisconnectTable,
        ],
    },
    Section {
        tab: Tab::Scan,
        name: "Part",
        promoted: 2,
        tools: &[Tool::NewPart, Tool::Open, Tool::ClosePart],
    },
    Section {
        tab: Tab::Scan,
        name: "Point Cloud",
        promoted: 2,
        tools: &[
            Tool::AddScan,
            Tool::EditCloud,
            Tool::ShowOnly,
            Tool::TakeOut,
        ],
    },
    Section {
        tab: Tab::Scan,
        name: "Align",
        promoted: 1,
        tools: &[Tool::AlignByPoints],
    },
    Section {
        tab: Tab::Scan,
        name: "Origin",
        promoted: 3,
        tools: &[
            Tool::AlignOrigin,
            Tool::OriginFromFaces,
            Tool::OriginFromSymmetry,
            Tool::ResetOrigin,
        ],
    },
    Section {
        tab: Tab::Scan,
        name: "Combine",
        promoted: 1,
        tools: &[Tool::MergeBodies, Tool::DeleteMerge],
    },
    Section {
        tab: Tab::Scan,
        name: "Show",
        promoted: 2,
        tools: &[Tool::ShowScans, Tool::ShowMerged],
    },
    Section {
        tab: Tab::View,
        name: "Look From",
        promoted: 6,
        tools: &[
            Tool::LookFrom(Side::Corner),
            Tool::LookFrom(Side::Top),
            Tool::LookFrom(Side::Front),
            Tool::LookFrom(Side::Right),
            Tool::Fit,
            Tool::ScannerView,
        ],
    },
    Section {
        tab: Tab::View,
        name: "Show",
        promoted: 4,
        tools: &[Tool::Markers, Tool::Cameras, Tool::Grid, Tool::Origin],
    },
    Section {
        tab: Tab::View,
        name: "Window",
        promoted: 2,
        tools: &[Tool::DarkTheme, Tool::Preferences],
    },
];

pub fn sections(tab: Tab) -> impl Iterator<Item = &'static Section> {
    SECTIONS.iter().filter(move |section| section.tab == tab)
}

impl Tool {
    pub fn spec(self) -> Spec {
        let (id, label, icon, help) = match self {
            Self::NewScan => (
                "scan.new",
                "New Scan",
                "new_scan",
                "Empties the view for a scan with the scanner. Its laser lights up for a moment.",
            ),
            Self::ScanSettings => (
                "scan.settings",
                "Scan Settings",
                "settings",
                "The object, the method, the brightness and the distances to keep.",
            ),
            Self::Start => (
                "scan.start",
                "Start",
                "play",
                "Turns the light on and scans. The table turns too if it is in use.",
            ),
            Self::Pause => (
                "scan.pause",
                "Pause",
                "pause",
                "Turns the laser off. Resume goes on with the same scan.",
            ),
            Self::Stop => (
                "scan.stop",
                "Stop",
                "stop",
                "Turns the light off and joins everything scanned so far.",
            ),
            Self::Save => (
                "scan.save",
                "Save",
                "save",
                "Saves the scan and adds it to the open part, or to a new one.",
            ),
            Self::Press(Button::Play) => (
                "scanner.play",
                "Play",
                "remote",
                "As Play on the scanner: starts, pauses and goes on. Starting turns the light on.",
            ),
            Self::Press(Button::Mode) => (
                "scanner.mode",
                "Mode",
                "refresh",
                "As M on the scanner: Plus and Minus change the zoom or the brightness.",
            ),
            Self::Press(Button::Plus) => (
                "scanner.plus",
                "Plus",
                "plus",
                "As + on the scanner: zooms in, or makes the light brighter.",
            ),
            Self::Press(Button::Minus) => (
                "scanner.minus",
                "Minus",
                "minus",
                "As − on the scanner: zooms out, or makes the light darker.",
            ),
            Self::UseTable => (
                "turntable.use",
                "Use Table",
                "turntable",
                "Whether scans turn the table. Connects it if needed, which moves nothing.",
            ),
            Self::MoveTable => (
                "turntable.move",
                "Move Table",
                "orbit",
                "Turn and tilt the table by hand. Opening this moves nothing.",
            ),
            Self::StopTable => (
                "turntable.stop",
                "Stop Table",
                "table_stop",
                "Stops all movement of the table. A scan that uses it is paused.",
            ),
            Self::ConnectTable => (
                "turntable.connect",
                "Connect",
                "connect",
                "Connects the turntable over Bluetooth. Nothing moves.",
            ),
            Self::DisconnectTable => (
                "turntable.disconnect",
                "Disconnect",
                "disconnect",
                "Ends the connection to the turntable.",
            ),
            Self::NewPart => (
                "part.new",
                "New Part",
                "new",
                "A part keeps the scans of one object together.",
            ),
            Self::Open => (
                "file.open",
                "Open",
                "open",
                "Opens a part or a saved scan, or plays a recording.",
            ),
            Self::ClosePart => (
                "part.close",
                "Close Part",
                "close",
                "Everything in it is saved already.",
            ),
            Self::AddScan => (
                "part.add_scan",
                "Add Scan",
                "add_scan",
                "Adds a saved scan to the part, and finds its place there.",
            ),
            Self::EditCloud => (
                "cloud.edit",
                "Edit Cloud",
                "cloud_edit",
                "The colours, the dot size and the filters of a point cloud.",
            ),
            Self::ShowOnly => (
                "cloud.show_only",
                "Show Only This",
                "eye",
                "Hides all clouds of the part but the one chosen in the Browser.",
            ),
            Self::TakeOut => (
                "part.remove_scan",
                "Take Out of the Part",
                "take_out",
                "Takes the scans chosen in the Browser out of the part. Shift and Ctrl choose several.",
            ),
            Self::AlignOrigin => (
                "part.align_origin",
                "Auto Origin",
                "origin",
                "Puts the part on zero: its largest flat face down, zero under its middle or on \
                 its round axis.",
            ),
            Self::OriginFromFaces => (
                "part.origin_from_faces",
                "From Faces",
                "origin_faces",
                "Puts the part on zero by faces that you click: each one gets onto a coordinate \
                 plane.",
            ),
            Self::OriginFromSymmetry => (
                "part.origin_from_symmetry",
                "Mirror Planes",
                "origin_symmetry",
                "Puts the part on zero by the planes that it is symmetric about, such as the \
                 middle of a profile.",
            ),
            Self::AlignByPoints => (
                "part.read_to_click",
                "Align by 3 Points",
                "points",
                "Adds a scan that finds no place by itself: click the same three places on it \
                 and on the part.",
            ),
            Self::ResetOrigin => (
                "part.reset_origin",
                "Reset Origin",
                "origin_reset",
                "Back to the origin of the first scan.",
            ),
            Self::MergeBodies => (
                "part.merge",
                "Merge Bodies",
                "merge",
                "Joins all scans of the part into one clean cloud. The scans are kept.",
            ),
            Self::DeleteMerge => (
                "part.delete_merge",
                "Delete Merge",
                "delete",
                "Takes the merged body away. The scans stay as they are.",
            ),
            Self::ShowScans => (
                "part.show_scans",
                "Scans",
                "layers",
                "Shows every scan of the part, without the merged body.",
            ),
            Self::ShowMerged => (
                "part.show_merged",
                "Merged Body",
                "merged",
                "Shows only the merged body of the part.",
            ),
            Self::LookFrom(side) => return look_from(side),
            Self::Fit => ("view.fit", "Fit", "fit", "Shows everything."),
            Self::ScannerView => (
                "view.scanner",
                "Scanner's View",
                "scanner",
                "Looks from where the scanner is, and moves along with it.",
            ),
            Self::Markers => (
                "view.markers",
                "Markers",
                "markers",
                "Shows the markers that the scan found.",
            ),
            Self::Cameras => (
                "view.cameras",
                "Camera Images",
                "camera",
                "Shows what the scanner's cameras see, below the 3D view.",
            ),
            Self::Grid => ("view.grid", "Grid", "grid", "Shows a grid at height zero."),
            Self::Origin => (
                "view.origin",
                "Origin",
                "axes",
                "Shows zero with its three axes.",
            ),
            Self::DarkTheme => (
                "view.theme",
                "Dark Theme",
                "theme",
                "Changes between dark and light colours.",
            ),
            Self::Preferences => (
                "view.preferences",
                "Preferences",
                "settings",
                "The mouse, the look of the window and updates.",
            ),
        };
        Spec {
            id,
            label,
            icon,
            help,
        }
    }
}

fn look_from(side: Side) -> Spec {
    let (id, label, icon, help) = match side {
        Side::Corner => (
            "view.home",
            "Home",
            "view_corner",
            "Looks from a corner, from above.",
        ),
        Side::Top => ("view.top", "Top", "view_top", "Looks straight down."),
        Side::Front => (
            "view.front",
            "Front",
            "view_front",
            "Looks along the y axis.",
        ),
        Side::Right => (
            "view.right",
            "Right",
            "view_right",
            "Looks against the x axis.",
        ),
    };
    Spec {
        id,
        label,
        icon,
        help,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_tool_is_there_once_with_an_id_and_an_icon_of_its_own() {
        let tools: Vec<_> = SECTIONS.iter().flat_map(|s| s.tools).collect();
        let ids: HashSet<_> = tools.iter().map(|tool| tool.spec().id).collect();
        assert_eq!(ids.len(), tools.len());
        for tool in tools {
            let spec = tool.spec();
            assert!(crate::look::has_icon(spec.icon), "{}", spec.icon);
            assert!(!spec.help.is_empty(), "{}", spec.id);
        }
    }

    #[test]
    fn scanning_and_point_clouds_share_one_tab_that_would_fit_into_solidcraft() {
        let names = |tab| sections(tab).map(|s| s.name).collect::<Vec<_>>();
        let scan = names(Tab::Scan);
        assert!(scan.contains(&"Capture") && scan.contains(&"Point Cloud"));
        for tab in Tab::ALL {
            let names = names(tab);
            let unique: HashSet<_> = names.iter().collect();
            assert_eq!(unique.len(), names.len(), "the kit needs different names");
        }
        // What SolidCraft allows a plugin's workspace.
        assert!(SECTIONS.iter().map(|s| s.tools.len()).sum::<usize>() <= 60);
        for section in SECTIONS {
            assert!((1..=section.tools.len()).contains(&section.promoted));
        }
    }
}
