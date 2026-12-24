//! Opens scans and runs new ones on another thread, so that the window never
//! freezes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use anyhow::Result;
use device::recorded_model;
use device_api::{LaserSetup, Model};
use eframe::egui;
use engine::library::{Kind, find_folder, laser_images};
use fusion::{Cloud, CloudPoint};
use nalgebra::Point3;
use recording::{Pace, SessionReader};
use scanning::{
    CameraImages, Control, DistanceRange, Lines, LiveSource, News, Outcome, Rectifier,
    ScanSettings, Standby, Update, laser_sheet, recorded_rectifier, run_live,
};

use crate::scene::Drawing;

/// Where a new scan comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Scanner,
    Recording(PathBuf),
}

pub enum Message {
    /// A scan in progress. Its images are in `Job::take_images`.
    Growing(Box<Update>),
    /// The scanner is gone or its video stopped. The scan waits, paused.
    Lost(String),
    /// The complete cloud.
    Complete {
        points: Arc<Vec<CloudPoint>>,
        drawing: Drawing,
        /// Empty for a saved scan whose file has only points.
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
                Ok(cloud) => complete(cloud, None),
                Err(error) => Message::Failed(format!("Could not open {name}: {error}")),
            }
        });
        Self {
            messages,
            scan: None,
        }
    }

    /// **Turns the laser on** when the source is the scanner, which is of this
    /// model. It comes from `standby` and goes back there.
    pub fn scan(
        source: Source,
        model: Model,
        laser: LaserSetup,
        range: DistanceRange,
        standby: Arc<Standby>,
        context: egui::Context,
    ) -> Self {
        let control = Control::new(laser.brightness, range);
        Self::run_scan(control, context, move |control, report| {
            tracing::info!(?source, ?laser, ?range, "scan started");
            scan(&source, model, laser, &standby, control, report)
        })
    }

    /// Scans with a stand-in for the scanner.
    #[cfg(test)]
    pub fn scan_with(
        mut source: impl LiveSource + 'static,
        rectifier: Rectifier,
        range: DistanceRange,
        context: egui::Context,
    ) -> Self {
        Self::run_scan(Control::new(255, range), context, move |control, report| {
            let settings = ScanSettings::default();
            let start = |_: &mut _| Ok(());
            calculate(
                &mut source,
                start,
                &rectifier,
                None,
                settings,
                control,
                report,
            )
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
                        let (points, problem) = (scanned.cloud.points.len(), &scanned.problem);
                        let range = control.range();
                        tracing::info!(points, ?range, ?problem, "scan finished");
                        complete(scanned.cloud, scanned.problem)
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

fn complete(cloud: Cloud, problem: Option<String>) -> Message {
    Message::Complete {
        drawing: Drawing::new(&cloud, 0.0),
        points: Arc::new(cloud.points),
        markers: cloud.markers,
        problem,
    }
}

struct Scanned {
    cloud: Cloud,
    problem: Option<String>,
}

fn scan(
    source: &Source,
    model: Model,
    laser: LaserSetup,
    standby: &Standby,
    control: &Control,
    report: Report,
) -> Result<Scanned> {
    let mut settings = ScanSettings::default();
    match source {
        Source::Recording(folder) => {
            let mut reader = SessionReader::open(folder, Pace::RealTime, recorded_model)?;
            let rectifier = recorded_rectifier(&reader)?;
            settings.lines = Lines::of_recording(&reader)?;
            let neighbours = folder.parent();
            let start = |_: &mut _| Ok(());
            calculate(
                &mut reader,
                start,
                &rectifier,
                neighbours,
                settings,
                control,
                report,
            )
        }
        Source::Scanner => {
            let mut scanner = standby.take(model)?;
            let rectifier = scanner.rectifier()?;
            settings.lines = scanner.lines(laser.pattern)?;
            let result = calculate(
                &mut scanner,
                |scanner| Ok(scanner.start(laser)?),
                &rectifier,
                find_folder(Kind::Recording).as_deref(),
                settings,
                control,
                report,
            );
            // Also after a scan without a result, but not after a lost scanner.
            standby.keep(scanner);
            result
        }
    }
}

/// Starts the source last, so that the laser is not on while preparing.
fn calculate<S: LiveSource>(
    source: &mut S,
    start: impl FnOnce(&mut S) -> Result<()>,
    rectifier: &Rectifier,
    recordings: Option<&Path>,
    mut settings: ScanSettings,
    control: &Control,
    report: Report,
) -> Result<Scanned> {
    let model = source.model();
    if let Some(images) = recordings.and_then(|folder| laser_images(folder, model)) {
        settings.laser.sheet = Some(laser_sheet(&images, model, rectifier)?);
    }
    start(source)?;
    let Outcome {
        finished,
        interrupted,
    } = run_live(source, rectifier, &settings, control, report)?;
    Ok(Scanned {
        cloud: Cloud {
            points: finished.object(&settings),
            colors: None,
            markers: finished.markers.iter().map(|m| m.cast()).collect(),
        },
        problem: interrupted.map(|error| format!("The scan ended early: {error}")),
    })
}
