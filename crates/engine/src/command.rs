//! Everything a user can do, as data. The window and the command line send the
//! same commands to the [`Session`](crate::Session).

use std::ops::RangeInclusive;
use std::path::PathBuf;

use device_api::{FullFieldBrightness, LaserPattern, Surface};
use nalgebra::Isometry3;
use part::{FaceOrigin, Match, Merge, SymmetryOrigin};
use scanning::{DistanceRange, ScanSettings};
use thiserror::Error;
use turntable::{OutOfRange, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};

use crate::{FULL_TURN, NewScan, Source};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Scan(ScanCommand),
    Turntable(TurntableCommand),
    Part(PartCommand),
    Update(UpdateCommand),
}

/// How the scanner takes the shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Laser(LaserPattern),
    /// Full-field HD with colour, on the turntable. [`ScanCommand::HdTurn`] starts
    /// it, because it needs more than a laser scan.
    HdTurn,
}

/// `discards` answers whether the last scan may be lost when it is not saved.
/// Without it, such a command is refused with [`Refusal::UnsavedScan`].
#[derive(Debug, Clone, PartialEq)]
pub enum ScanCommand {
    /// Chooses where the next scan comes from. **The scanner's laser lights up**
    /// for a moment, because its camera opens for the button on it.
    New {
        source: Source,
        discards: bool,
    },
    Start {
        discards: bool,
    },
    Pause,
    /// Goes on with the same scan. After a full turn of the table, this begins
    /// another one.
    Resume,
    /// Ends the scan, joins all its parts and keeps what it has so far. Always
    /// works.
    Stop,
    /// Writes the scan to a new file in `folder`.
    Save {
        folder: PathBuf,
        /// Also adds it to the open part, or to a new one in this folder.
        parts: Option<PathBuf>,
    },
    /// Shows a saved scan. The result of a turn in HD can be saved like a new one.
    Open {
        path: PathBuf,
        discards: bool,
    },
    /// Scans a turn in Full-field HD and saves its shots. It begins a new scan, or
    /// belongs to the paused one. After it the scan is paused, for more turns.
    /// [`Self::Stop`] joins everything.
    HdTurn(HdTurn),
    /// Joins the shots of an earlier turn again.
    JoinShots {
        folder: PathBuf,
        /// Points lower than this over the plate are left out, in millimetres.
        above: f64,
    },
    /// Joins every frame of a recording, however long that takes.
    JoinRecording(Box<RecordingToJoin>),
    /// During a scan with the scanner, this interrupts it for some seconds.
    /// [`Method::HdTurn`] needs a connected turntable.
    SetMethod(Method),
    /// As [`Self::SetMethod`]. Also sets the brightness that suits it.
    SetSurface(Surface),
    /// Too much or too little becomes what the scanner can do.
    SetBrightness(u32),
    SetRange(DistanceRange),
    /// Sets everything of the earlier choices at once, before a scan (story U-13).
    Restore(ScanChoices),
}

/// What the user chose for laser scans the last time. [`Method::HdTurn`] is not
/// here, because it needs a connected turntable first.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanChoices {
    pub surface: Surface,
    pub pattern: LaserPattern,
    /// Without them, the usual ones for the scanner and the surface.
    pub levels: Option<ScanLevels>,
}

/// These suit one scanner model only.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanLevels {
    /// Too much or too little becomes what the scanner can do.
    pub laser_brightness: u32,
    pub hd_brightness: FullFieldBrightness,
    pub range: DistanceRange,
}

/// The table turns at its set speed.
#[derive(Debug, Clone, PartialEq)]
pub struct HdTurn {
    /// A new folder for the shots and the result.
    pub folder: PathBuf,
    /// From one stop to the next.
    pub step: TurnAngle,
    pub stops: u32,
    pub brightness: FullFieldBrightness,
    /// Points lower than this over the plate are left out, in millimetres.
    pub above: f64,
}

impl HdTurn {
    /// In a full turn. With fewer, neighbours share too few markers.
    pub const STOPS: RangeInclusive<u32> = 8..=72;
    pub const USUAL_STOPS: u32 = 24;

    /// The step for this many stops in a full turn.
    pub fn step_of(stops: u32) -> Result<TurnAngle, OutOfRange> {
        TurnAngle::new(FULL_TURN / f64::from(stops))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordingToJoin {
    pub recording: PathBuf,
    /// The lines are not used, because the recording has its own.
    pub settings: ScanSettings,
    /// Flat board images of the same single line. They show where the laser
    /// shines, so reflections can be removed.
    pub board: Option<PathBuf>,
    /// A turn in HD that gives the points their colours. The object must not have
    /// moved on the plate between the two.
    pub photos: Option<PathBuf>,
    /// The file for the points. An older one is replaced.
    pub save: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TurntableCommand {
    /// Takes a few seconds in the background, and moves nothing.
    Connect,
    CancelConnecting,
    Disconnect,
    /// Whether scans turn the table.
    Use(bool),
    /// By hand and in scans.
    SetTurnSpeed(TurnSpeed),
    Turn(TurnAngle),
    /// The shorter way to where the table was when switched on.
    TurnBack,
    Tilt(TiltAngle, TiltSpeed),
    Level(TiltSpeed),
    /// Stops all movement. Always works.
    Stop,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartCommand {
    /// Opens a part, or starts an empty one that is written with its first scan.
    Open(PathBuf),
    Close,
    /// Finds the place of the scan by its markers and its shape. Without a certain
    /// place it waits in the part, and the other commands can place it.
    AddScan(NewScan),
    /// Reads a scan to click on. The part stays as it is.
    ReadToClick(NewScan),
    AddByPoints(NewScan, [Match; 3]),
    /// Looks for every place where the scan fits. The part stays as it is.
    FindPlaces(NewScan),
    /// Adds the scan where this movement puts it on the shown part, one of those from
    /// [`Self::FindPlaces`].
    AddAt(NewScan, Isometry3<f64>),
    /// Takes out all these scans or none, and undoes the merge too if `and_merge`.
    RemoveScans {
        names: Vec<String>,
        and_merge: bool,
    },
    /// Joins all scans into one body, or changes how.
    Merge(Merge),
    DeleteMerge,
    /// Puts the part on zero along its own axes (story A-10).
    AlignOrigin,
    /// Puts chosen faces on the coordinate planes (story A-13). The places are on
    /// the part as it is shown.
    OriginFromFaces(FaceOrigin),
    /// Puts the planes that the part is symmetric about on the coordinate planes
    /// (story A-13).
    OriginFromSymmetry(SymmetryOrigin),
    /// Back to the axes of the first scan.
    ResetOrigin,
}

impl From<ScanCommand> for Command {
    fn from(command: ScanCommand) -> Self {
        Self::Scan(command)
    }
}

/// New versions of the app. Except for cancelling, none of them is possible
/// during a scan, while the scanner is chosen or while the table moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCommand {
    /// Asks GitHub for the newest version.
    Check,
    /// Loads it and checks that it is the published one. The program stays as it is.
    Download,
    /// Also forgets a version that is already loaded.
    Cancel,
    /// The new version takes the place of the program **when the window is closed**,
    /// which is up to the program. `discards` as in [`ScanCommand`].
    Install { discards: bool },
}

impl From<UpdateCommand> for Command {
    fn from(command: UpdateCommand) -> Self {
        Self::Update(command)
    }
}

impl From<TurntableCommand> for Command {
    fn from(command: TurntableCommand) -> Self {
        Self::Turntable(command)
    }
}

impl From<PartCommand> for Command {
    fn from(command: PartCommand) -> Self {
        Self::Part(command)
    }
}

impl Command {
    /// Stays the same, for the log.
    pub fn id(&self) -> &'static str {
        match self {
            Self::Scan(command) => match command {
                ScanCommand::New { .. } => "scan.new",
                ScanCommand::Start { .. } => "scan.start",
                ScanCommand::Pause => "scan.pause",
                ScanCommand::Resume => "scan.resume",
                ScanCommand::Stop => "scan.stop",
                ScanCommand::Save { .. } => "scan.save",
                ScanCommand::Open { .. } => "scan.open",
                ScanCommand::HdTurn(_) => "scan.hd_turn",
                ScanCommand::JoinShots { .. } => "scan.join_shots",
                ScanCommand::JoinRecording(_) => "scan.join_recording",
                ScanCommand::SetMethod(_) => "scan.set_method",
                ScanCommand::SetSurface(_) => "scan.set_surface",
                ScanCommand::SetBrightness(_) => "scan.set_brightness",
                ScanCommand::SetRange(_) => "scan.set_range",
                ScanCommand::Restore(_) => "scan.restore",
            },
            Self::Turntable(command) => match command {
                TurntableCommand::Connect => "turntable.connect",
                TurntableCommand::CancelConnecting => "turntable.cancel_connecting",
                TurntableCommand::Disconnect => "turntable.disconnect",
                TurntableCommand::Use(_) => "turntable.use",
                TurntableCommand::SetTurnSpeed(_) => "turntable.set_turn_speed",
                TurntableCommand::Turn(_) => "turntable.turn",
                TurntableCommand::TurnBack => "turntable.turn_back",
                TurntableCommand::Tilt(..) => "turntable.tilt",
                TurntableCommand::Level(_) => "turntable.level",
                TurntableCommand::Stop => "turntable.stop",
            },
            Self::Part(command) => match command {
                PartCommand::Open(_) => "part.open",
                PartCommand::Close => "part.close",
                PartCommand::AddScan(_) => "part.add_scan",
                PartCommand::ReadToClick(_) => "part.read_to_click",
                PartCommand::AddByPoints(..) => "part.add_by_points",
                PartCommand::FindPlaces(_) => "part.find_places",
                PartCommand::AddAt(..) => "part.add_at",
                PartCommand::RemoveScans { .. } => "part.remove_scan",
                PartCommand::Merge(_) => "part.merge",
                PartCommand::DeleteMerge => "part.delete_merge",
                PartCommand::AlignOrigin => "part.align_origin",
                PartCommand::OriginFromFaces(_) => "part.origin_from_faces",
                PartCommand::OriginFromSymmetry(_) => "part.origin_from_symmetry",
                PartCommand::ResetOrigin => "part.reset_origin",
            },
            Self::Update(command) => match command {
                UpdateCommand::Check => "update.check",
                UpdateCommand::Download => "update.download",
                UpdateCommand::Cancel => "update.cancel",
                UpdateCommand::Install { .. } => "update.install",
            },
        }
    }

    /// A slider sends many of these, so they would fill the log.
    pub(crate) fn is_adjustment(&self) -> bool {
        matches!(
            self,
            Self::Scan(ScanCommand::SetBrightness(_) | ScanCommand::SetRange(_))
                | Self::Turntable(TurntableCommand::SetTurnSpeed(_))
        )
    }
}

/// What a command does outside the computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Effect {
    pub lights_laser: bool,
    pub moves_table: bool,
}

/// Why a command is not possible now. Nothing has changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Refusal {
    /// Send it again with `discards` to lose the scan.
    #[error("the last scan is not saved")]
    UnsavedScan,
    #[error("a scan is running; stop it first")]
    ScanRunning,
    #[error("the laser of a recording can't be changed any more")]
    Recorded,
    #[error("press New Scan or choose a recording first")]
    NothingChosen,
    #[error("the method is a turn in HD, which starts in another way")]
    HdChosen,
    #[error("no scan is running")]
    NotScanning,
    #[error("the scan is not paused")]
    NotPaused,
    #[error("there is nothing to save")]
    NothingToSave,
    #[error("the turntable is not connected")]
    TableNotConnected,
    #[error("the turntable is moving; stop it or wait")]
    TableMoving,
    #[error("the turntable turns for a scan; stop the scan first")]
    TableScanning,
    #[error("no part is open")]
    NoPart,
    #[error("the part is still being worked on; wait a moment")]
    PartBusy,
    #[error("the part has no scans yet")]
    NoScans,
    #[error("the scans of the part are not merged")]
    NotMerged,
    #[error("the part already has the origin of its first scan")]
    NoOwnAxes,
    #[error("this copy of the app was not made by a release, so it can't update itself")]
    NoUpdates,
    #[error("the scanner is in use; open a saved scan, or close the app and start it again")]
    ScannerInUse,
    #[error("an update is being worked on; wait or cancel it")]
    UpdateBusy,
    #[error("there is no newer version")]
    NoNewVersion,
    #[error("the new version is not loaded yet")]
    UpdateNotLoaded,
}
