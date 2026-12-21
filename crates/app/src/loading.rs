//! Opens scans and plays recordings on another thread, so that the window never
//! freezes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use anyhow::{Context, Result};
use device::ReadableFile;
use eframe::egui;
use fusion::{CloudPoint, Extent};
use recording::{Pace, SessionReader};
use scanning::{ScanError, ScanSettings, Update, laser_sheet, load_rectifier, run_live};

use crate::library::{Kind, laser_images};

pub enum Message {
    /// A scan in progress.
    Growing(Update),
    /// The complete cloud.
    Complete {
        points: Vec<CloudPoint>,
        extent: Extent,
    },
    Failed(String),
}

/// Starts opening a scan or playing a recording. Dropping the receiver cancels
/// it.
pub fn start(path: PathBuf, context: egui::Context) -> Receiver<Message> {
    let (sender, messages) = channel();
    thread::spawn(move || {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let last = match load(&path, &sender, &context) {
            Ok(points) => Message::Complete {
                extent: Extent::new(points.iter()),
                points,
            },
            Err(error) => Message::Failed(format!("{name}: {error:#}")),
        };
        // Nobody listens any more if another file was opened meanwhile.
        _ = sender.send(last);
        context.request_repaint();
    });
    messages
}

fn load(path: &Path, sender: &Sender<Message>, context: &egui::Context) -> Result<Vec<CloudPoint>> {
    let kind = Kind::of(path).context("this is neither a PLY file nor a recording")?;
    match kind {
        Kind::Scan => Ok(fusion::read_ply(path)?),
        Kind::Recording => Ok(play(path, |update| {
            let is_wanted = sender.send(Message::Growing(update)).is_ok();
            context.request_repaint();
            is_wanted
        })?),
    }
}

/// Scans from a recording at its original speed.
fn play(folder: &Path, report: impl FnMut(Update) -> bool) -> Result<Vec<CloudPoint>, ScanError> {
    let mut reader = SessionReader::open(folder, Pace::RealTime)?;
    let file = reader.calibration_file(ReadableFile::StereoCalibration.file_name())?;
    let rectifier = load_rectifier(&file)?;
    let mut settings = ScanSettings::default();
    if let Some(images) = laser_images(folder) {
        settings.laser.sheet = Some(laser_sheet(&images, &rectifier)?);
    }
    let finished = run_live(&mut reader, &rectifier, &settings, report)?;
    Ok(finished.object(&settings))
}
