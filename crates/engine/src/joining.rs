//! Makes one cloud from saved pictures, and takes them first for a turn in HD
//! (stories L-06 and H-03). Unlike a scan that is played, nothing is left out
//! when the computer is slow.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::{self, JoinHandle};

use device_api::{RawFrame, Scanners};
use fusion::{Cloud, read_ply, write_colored_ply, write_ply};
use recording::{Pace, SessionReader, ShotReader, Stop};
use scanning::{
    DepthCalibration, Finished, JoinedShots, Lines, Scan, ScanError, ScanSettings, ShotNews,
    ShotUpdate, View, Watcher, color_with_photos, join_shots, join_with_laser, laser_sheet,
    process_all, recorded_rectifier,
};

use crate::hd_turn::{self, Devices};
use crate::{EngineError, HdTurn, RecordingToJoin, Wake};

/// What happens while pictures are taken and joined.
pub enum JoinNews {
    LookingForTable,
    TableConnected {
        version: String,
    },
    Shot(ShotNews),
    /// A stop of the turntable, counted from 1.
    StopTaken {
        number: u32,
        of: u32,
    },
    /// The cloud, markers and camera images with the newest stop. It comes a
    /// little later than [`Self::StopTaken`].
    StopSeen(Box<ShotUpdate>),
    ShotsJoined {
        /// How well each stop fits, in millimetres. `None` with too few known
        /// markers.
        marker_errors: Vec<Option<f64>>,
        markers: usize,
    },
    RecordingJoined {
        frames: usize,
        finished: Arc<Finished>,
    },
    Colored {
        shared_markers: usize,
        marker_error: f64,
        /// Points without others around them, which are left out.
        strays: usize,
        /// Points that no photo shows, which are left out.
        unseen: usize,
    },
    Saved {
        path: PathBuf,
        points: usize,
    },
    /// All parts of the scan are in one cloud.
    Complete {
        cloud: Arc<Cloud>,
        /// The file that already has it.
        file: Option<PathBuf>,
        /// Why something is missing.
        problem: Option<String>,
    },
    /// The last news. The light is off and the table stands still.
    Done(Result<(), EngineError>),
}

pub(crate) enum Work {
    HdTurn(HdTurn, Devices),
    Shots { folder: PathBuf, above: f64 },
    Recording(Box<RecordingToJoin>),
    Parts(Parts),
}

/// A scan that ended and has at least one turn in HD.
pub(crate) struct Parts {
    pub laser: Option<Arc<Cloud>>,
    /// Their folders.
    pub turns: Vec<PathBuf>,
    /// As in [`HdTurn::above`].
    pub above: f64,
}

/// Work on another thread. Dropping it cancels the work, and waits until the
/// light is off and the table stands still.
pub(crate) struct Joining {
    news: Receiver<JoinNews>,
    is_cancelled: Arc<AtomicBool>,
    uses_table: bool,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Joining {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            // A panic there has already been reported as a failure.
            _ = thread.join();
        }
    }
}

impl Joining {
    pub fn start(work: Work, scanners: Arc<dyn Scanners>, wake: Wake) -> Self {
        let (sender, news) = channel();
        let is_cancelled = Arc::new(AtomicBool::new(false));
        let uses_table = matches!(work, Work::HdTurn(..));
        let thread = thread::spawn({
            let is_cancelled = is_cancelled.clone();
            move || {
                let report = |news| {
                    // Nobody listens any more when the program ends.
                    _ = sender.send(news);
                    wake();
                };
                let is_wanted = || !is_cancelled.load(Ordering::Relaxed);
                let result = perform(&work, &*scanners, &is_wanted, &report);
                if let Err(error) = &result {
                    tracing::warn!("not joined: {}", error.whole_text());
                }
                report(JoinNews::Done(result));
            }
        });
        Self {
            news,
            is_cancelled,
            uses_table,
            thread: Some(thread),
        }
    }

    pub fn uses_table(&self) -> bool {
        self.uses_table
    }

    /// The last news still comes.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn next_news(&self) -> Option<JoinNews> {
        match self.news.try_recv() {
            Ok(news) => Some(news),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(JoinNews::Done(Err(EngineError::StoppedEarly))),
        }
    }
}

type Report<'a> = &'a (dyn Fn(JoinNews) + Sync);

fn perform(
    work: &Work,
    scanners: &dyn Scanners,
    is_wanted: &dyn Fn() -> bool,
    report: Report,
) -> Result<(), EngineError> {
    match work {
        Work::HdTurn(turn, devices) => {
            let watcher = Watcher {
                is_wanted,
                report: &|news| report(JoinNews::Shot(news)),
            };
            hd_turn::take(turn, devices, watcher, report)
        }
        Work::Shots { folder, above } => join_turn(folder, *above, scanners, report).map(drop),
        Work::Parts(parts) => join_parts(parts, scanners, report),
        Work::Recording(work) => join_recording(work, scanners, is_wanted, report),
    }
}

fn read_turn(
    folder: &Path,
    scanners: &dyn Scanners,
) -> Result<(ShotReader, DepthCalibration, Vec<Stop>), EngineError> {
    let reader = ShotReader::open(folder, |id| scanners.recorded_model(id))?;
    let files = reader.calibration(&DepthCalibration::PARTS)?;
    let calibration = DepthCalibration::new(reader.model(), &files)?;
    let stops = reader.stops()?;
    Ok((reader, calibration, stops))
}

fn join_stops(
    stops: &[Stop],
    calibration: &DepthCalibration,
    above: f64,
    report: Report,
) -> Result<JoinedShots, EngineError> {
    let markers = ScanSettings::default().markers;
    let joined = join_shots(stops, calibration, &markers, above)?;
    report(JoinNews::ShotsJoined {
        marker_errors: joined.placement.marker_errors.clone(),
        markers: joined.markers.len(),
    });
    Ok(joined)
}

/// Returns the new file in the folder of the turn.
fn join_turn(
    folder: &Path,
    above: f64,
    scanners: &dyn Scanners,
    report: Report,
) -> Result<PathBuf, EngineError> {
    let (reader, calibration, stops) = read_turn(folder, scanners)?;
    let joined = join_stops(&stops, &calibration, above, report)?;
    let path = reader.result_path();
    let markers: Vec<_> = joined.markers.iter().map(|m| m.cast()).collect();
    write_colored_ply(&path, &joined.points, &markers).map_err(EngineError::Save)?;
    report(JoinNews::Saved {
        path: path.clone(),
        points: joined.points.len(),
    });
    Ok(path)
}

/// A single turn is joined in its folder, as ever. Several parts make a new cloud
/// that is not saved yet.
fn join_parts(parts: &Parts, scanners: &dyn Scanners, report: Report) -> Result<(), EngineError> {
    if let (None, [turn]) = (&parts.laser, &*parts.turns) {
        let path = join_turn(turn, parts.above, scanners, report)?;
        let cloud = read_ply(&path).map_err(|source| EngineError::Cloud {
            path: path.clone(),
            source,
        })?;
        report(JoinNews::Complete {
            cloud: Arc::new(cloud),
            file: Some(path),
            problem: None,
        });
        return Ok(());
    }
    let (cloud, problem) = match (join_all_turns(parts, scanners, report), &parts.laser) {
        (Ok(cloud), _) => (Arc::new(cloud), None),
        (Err(error), Some(laser)) => {
            tracing::warn!("only the laser scan is left: {}", error.whole_text());
            let problem = format!(
                "The turns in HD are missing here: {}. Their shots are still in the recordings \
                 folder.",
                error.whole_text()
            );
            (laser.clone(), Some(problem))
        }
        (Err(error), None) => return Err(error),
    };
    report(JoinNews::Complete {
        cloud,
        file: None,
        problem,
    });
    Ok(())
}

fn join_all_turns(
    parts: &Parts,
    scanners: &dyn Scanners,
    report: Report,
) -> Result<Cloud, EngineError> {
    let mut calibration = None;
    let mut stops = Vec::new();
    for turn in &parts.turns {
        // They all come from the scanner of this scan.
        let (_, same, more) = read_turn(turn, scanners)?;
        calibration.get_or_insert(same);
        stops.extend(more);
    }
    let calibration = calibration.ok_or(EngineError::StoppedEarly)?;
    let joined = join_stops(&stops, &calibration, parts.above, report)?;
    if let Some(laser) = &parts.laser {
        return Ok(join_with_laser(laser, &joined, &stops, &calibration)?);
    }
    let markers = joined.markers.iter().map(|m| m.cast()).collect();
    Ok(Cloud::colored(&joined.points, markers))
}

fn join_recording(
    work: &RecordingToJoin,
    scanners: &dyn Scanners,
    is_wanted: &dyn Fn() -> bool,
    report: Report,
) -> Result<(), EngineError> {
    // Read first, so that a wrong folder shows at once.
    let photos = work.photos.as_deref();
    let photos = photos.map(|folder| read_turn(folder, scanners));
    let photos = photos.transpose()?;
    let find_model = |id: Option<&str>| scanners.recorded_model(id);
    let mut reader = SessionReader::open(&work.recording, Pace::OnRequest, find_model)?;
    let model = reader.model();
    let rectifier = recorded_rectifier(&reader)?;
    let mut settings = work.settings.clone();
    settings.lines = Lines::of_recording(&reader)?;
    if let Some(board) = &work.board {
        settings.laser.sheet = Some(laser_sheet(board, model, &rectifier)?);
    }

    let mut scan = Scan::default();
    let look = |raw: &RawFrame| View::new(&model.stereo_frame(raw)?, &rectifier, &settings);
    process_all(&mut reader, look, |view| {
        scan.add(view);
        if is_wanted() {
            Ok(())
        } else {
            Err(ScanError::Cancelled)
        }
    })?;
    let finished = Arc::new(scan.finish(&rectifier)?);
    report(JoinNews::RecordingJoined {
        frames: scan.views().len(),
        finished: finished.clone(),
    });
    let object = finished.object(&settings);
    if object.is_empty() {
        return Err(EngineError::NothingOnPlate);
    }
    let path = work.save.clone();
    let markers: Vec<_> = finished.markers.iter().map(|m| m.cast()).collect();
    let points = if let Some((_, calibration, stops)) = photos {
        let known = &finished.markers;
        let colored = color_with_photos(&object, known, &stops, &calibration, &settings.markers)?;
        report(JoinNews::Colored {
            shared_markers: colored.shared_markers,
            marker_error: colored.marker_error,
            strays: colored.strays,
            unseen: colored.unseen,
        });
        write_colored_ply(&path, &colored.points, &markers).map_err(EngineError::Save)?;
        colored.points.len()
    } else {
        write_ply(&path, &object, &markers).map_err(EngineError::Save)?;
        object.len()
    };
    report(JoinNews::Saved { path, points });
    Ok(())
}
