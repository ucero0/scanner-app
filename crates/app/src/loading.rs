//! Opens scans and runs new ones on another thread, so that the window never
//! freezes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use anyhow::Result;
use device::{LaserSetup, ReadableFile, Scanner};
use eframe::egui;
use fusion::CloudPoint;
use nalgebra::Point3;
use recording::{Pace, SessionReader};
use scanning::{
    CameraImages, Choice, Control, DistanceRange, Finished, Lines, LiveScanner, LiveSource, News,
    Outcome, ScanSettings, Update, laser_sheet, let_scanner_rest, load_rectifier, run_live,
};

use crate::library::{Kind, find_folder, laser_images};

/// Where a new scan comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Scanner,
    Recording(PathBuf),
}

/// The same scan with both choices of points, to compare them.
#[derive(Debug, Clone)]
pub struct Clouds {
    pub all: Arc<Vec<CloudPoint>>,
    pub closest: Arc<Vec<CloudPoint>>,
}

impl Clouds {
    pub fn get(&self, choice: Choice) -> &Arc<Vec<CloudPoint>> {
        match choice {
            Choice::All => &self.all,
            Choice::Closest => &self.closest,
        }
    }
}

pub enum Message {
    /// A scan in progress. Its images are in `Job::take_images`.
    Growing(Box<Update>),
    /// The scanner is gone or its video stopped. The scan waits, paused.
    Lost(String),
    /// A saved scan.
    Opened(Vec<CloudPoint>),
    /// The complete cloud of a new scan.
    Complete {
        clouds: Clouds,
        markers: Vec<Point3<f32>>,
        /// Why it ended earlier than planned.
        problem: Option<String>,
    },
    Failed(String),
}

/// Only the newest images are kept. Otherwise they would fill the memory while
/// the window is minimised and shows nothing.
type LatestImages = Arc<Mutex<Option<CameraImages>>>;

/// Work on another thread. Dropping it cancels the work and, for a scan, waits
/// until the laser is off.
pub struct Job {
    pub messages: Receiver<Message>,
    scan: Option<RunningScan>,
}

struct RunningScan {
    control: Arc<Control>,
    images: LatestImages,
    thread: Option<JoinHandle<()>>,
}

impl Drop for RunningScan {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(thread) = self.thread.take() {
            // A panic there has already been reported as a failure.
            _ = thread.join();
        }
    }
}

impl Job {
    pub fn open(path: PathBuf, context: egui::Context) -> Self {
        let (messages, _) = run(context, move |_| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match fusion::read_ply(&path) {
                Ok(points) => Message::Opened(points),
                Err(error) => Message::Failed(format!("Could not open {name}: {error}")),
            }
        });
        Self {
            messages,
            scan: None,
        }
    }

    /// **Turns the laser on** when the source is the scanner.
    pub fn scan(
        source: Source,
        laser: LaserSetup,
        range: DistanceRange,
        context: egui::Context,
    ) -> Self {
        let control = Control::new(laser.brightness, range);
        Self::run_scan(control, context, move |control, report| {
            tracing::info!(?source, ?laser, ?range, "scan started");
            scan(&source, laser, ScanSettings::default(), control, report)
        })
    }

    /// Scans with a stand-in for the scanner.
    #[cfg(test)]
    pub fn scan_with(
        source: impl LiveSource + 'static,
        calibration: &'static [u8],
        range: DistanceRange,
        context: egui::Context,
    ) -> Self {
        Self::run_scan(Control::new(255, range), context, move |control, report| {
            let settings = ScanSettings::default();
            calculate(|| Ok(source), calibration, None, settings, control, report)
        })
    }

    fn run_scan(
        control: Control,
        context: egui::Context,
        work: impl FnOnce(&Control, Report) -> Result<Scanned> + Send + 'static,
    ) -> Self {
        let control = Arc::new(control);
        let images = LatestImages::default();
        let (messages, thread) = run(context, {
            let (control, images) = (control.clone(), images.clone());
            move |report| {
                let report = &mut |mut news: News| {
                    if let News::Update(update) = &mut news
                        && let Some(newest) = update.images.take()
                    {
                        *images.lock().unwrap_or_else(PoisonError::into_inner) = Some(newest);
                    }
                    report(news)
                };
                match work(&control, report) {
                    Ok(scanned) => {
                        let Scanned {
                            clouds,
                            markers,
                            problem,
                        } = scanned;
                        let (points, closest) = (clouds.all.len(), clouds.closest.len());
                        let range = control.range();
                        tracing::info!(points, closest, ?range, ?problem, "scan finished");
                        Message::Complete {
                            clouds,
                            markers,
                            problem,
                        }
                    }
                    Err(error) => {
                        tracing::warn!("no scan: {error:#}");
                        Message::Failed(format!("The scan failed: {error:#}"))
                    }
                }
            }
        });
        Self {
            messages,
            scan: Some(RunningScan {
                control,
                images,
                thread: Some(thread),
            }),
        }
    }

    /// What the cameras saw last, unless it was taken already.
    pub fn take_images(&self) -> Option<CameraImages> {
        let images = &self.scan.as_ref()?.images;
        images.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// `None` when this only opens a file.
    pub fn control(&self) -> Option<&Control> {
        self.scan.as_ref().map(|s| &*s.control)
    }
}

/// Passes on updates; `false` when nobody listens any more.
type Report<'a> = &'a mut dyn FnMut(News) -> bool;

fn run(
    context: egui::Context,
    work: impl FnOnce(Report) -> Message + Send + 'static,
) -> (Receiver<Message>, JoinHandle<()>) {
    let (sender, messages): (Sender<Message>, _) = channel();
    let thread = thread::spawn(move || {
        let last = work(&mut |news| {
            let message = match news {
                News::Update(update) => Message::Growing(update),
                News::Lost(error) => Message::Lost(error.to_string()),
            };
            let is_wanted = sender.send(message).is_ok();
            context.request_repaint();
            is_wanted
        });
        // Nobody listens any more if something else was opened meanwhile.
        _ = sender.send(last);
        context.request_repaint();
    });
    (messages, thread)
}

struct Scanned {
    clouds: Clouds,
    markers: Vec<Point3<f32>>,
    problem: Option<String>,
}

fn scan(
    source: &Source,
    laser: LaserSetup,
    mut settings: ScanSettings,
    control: &Control,
    report: Report,
) -> Result<Scanned> {
    let calibration = ReadableFile::StereoCalibration;
    match source {
        Source::Recording(folder) => {
            let reader = SessionReader::open(folder, Pace::RealTime)?;
            let file = reader.calibration_file(calibration.file_name())?;
            settings.lines = Lines::of_recording(&reader)?;
            let neighbours = folder.parent();
            calculate(|| Ok(reader), &file, neighbours, settings, control, report)
        }
        Source::Scanner => {
            let_scanner_rest();
            // The laser commands need this connection again, so it closes here.
            let scanner = Scanner::connect()?;
            let file = scanner.read_file(calibration)?;
            settings.lines = Lines::new(laser.pattern, || {
                Ok(scanner.read_file(ReadableFile::LaserCalibration)?)
            })?;
            drop(scanner);
            let recordings = find_folder(Kind::Recording);
            let start = || Ok(LiveScanner::start(laser)?);
            calculate(
                start,
                &file,
                recordings.as_deref(),
                settings,
                control,
                report,
            )
        }
    }
}

/// Starts the source last, so that the laser is not on while preparing.
fn calculate<S: LiveSource>(
    start: impl FnOnce() -> Result<S>,
    calibration: &[u8],
    recordings: Option<&Path>,
    mut settings: ScanSettings,
    control: &Control,
    report: Report,
) -> Result<Scanned> {
    let rectifier = load_rectifier(calibration)?;
    if let Some(images) = recordings.and_then(laser_images) {
        settings.laser.sheet = Some(laser_sheet(&images, &rectifier)?);
    }
    let mut source = start()?;
    let Outcome {
        finished,
        interrupted,
    } = run_live(&mut source, &rectifier, &settings, control, report)?;
    Ok(Scanned {
        clouds: choose_both(&finished, &settings),
        markers: finished.markers.iter().map(|m| m.cast()).collect(),
        problem: interrupted.map(|error| format!("The scan ended early: {error}")),
    })
}

/// At the same time, because a scan with many lines has millions of points.
fn choose_both(finished: &Finished, settings: &ScanSettings) -> Clouds {
    let choose = |choice| Arc::new(finished.object(settings, choice));
    let (all, closest) = rayon::join(|| choose(Choice::All), || choose(Choice::Closest));
    Clouds { all, closest }
}
