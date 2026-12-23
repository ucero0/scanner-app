//! Works on a project on another thread, so that the window never freezes
//! (story A-08). It draws nothing.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use anyhow::{Context, Result};
use eframe::egui;
use fusion::{Cloud, CloudPoint, Extent, normals};
use project::{Match, Placed, Position, Project, ProjectError, Spacing};
use rayon::prelude::*;

use crate::cloud_view::Dot;

/// For points without a colour of their own.
const NO_COLOR: [u8; 3] = [200; 3];

/// A scan to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewScan {
    pub file: PathBuf,
    pub name: String,
    pub position: String,
}

#[derive(Debug)]
pub enum Task {
    Add(NewScan),
    AddByPoints(NewScan, [Match; 3]),
    Remove(String),
    Merge(Spacing),
}

/// Points ready for the graphics card.
pub struct Drawing {
    pub dots: Vec<Dot>,
    pub extent: Extent,
}

pub enum News {
    /// Every scan by name, in its place.
    Scans(Vec<(String, Drawing)>),
    /// The merged cloud and about how far apart its points are, in millimetres.
    Clean(Drawing, f32),
    /// A scan that is not in the project yet, to click on.
    ToClick(NewScan, Drawing),
    /// The scan is in the project now.
    Added,
}

enum Message {
    News(News),
    /// The last one. The text says what was done.
    Done(Option<Project>, Result<String>),
}

/// Text for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Done(String),
    Problem(String),
}

pub struct Desk {
    context: egui::Context,
    folder: Option<PathBuf>,
    /// Away while a thread works on it.
    project: Option<Project>,
    /// As they were before the running work.
    positions: Vec<Position>,
    work: Option<Receiver<Message>>,
    notice: Option<Notice>,
}

impl Desk {
    pub fn new(context: egui::Context) -> Self {
        Self {
            context,
            folder: None,
            project: None,
            positions: Vec::new(),
            work: None,
            notice: None,
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn is_working(&self) -> bool {
        self.work.is_some()
    }

    pub fn positions(&self) -> &[Position] {
        &self.positions
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub fn warn(&mut self, problem: String) {
        self.notice = Some(Notice::Problem(problem));
    }

    /// Opens a project, or starts an empty one that is written with its first
    /// scan. Returns whether it began.
    pub fn open(&mut self, folder: PathBuf) -> bool {
        if self.is_working() {
            return false;
        }
        self.project = None;
        self.positions.clear();
        self.folder = Some(folder.clone());
        self.run(move |report| {
            let project = match Project::open(&folder) {
                Err(ProjectError::NoProject(_)) => Project::new(&folder),
                Err(error) => return (None, Err(error.into())),
                Ok(project) => project,
            };
            let result = show(&project, report).map(|()| String::new());
            (Some(project), result)
        });
        true
    }

    pub fn close(&mut self) {
        if !self.is_working() {
            self.project = None;
            self.positions.clear();
            self.folder = None;
            self.notice = None;
        }
    }

    pub fn start(&mut self, task: Task) {
        if self.is_working() {
            return;
        }
        let Some(mut project) = self.project.take() else {
            return;
        };
        self.run(move |report| {
            let result = perform(&mut project, task, report);
            (Some(project), result)
        });
    }

    /// Reads a scan to click on. The project stays as it is.
    pub fn prepare_clicks(&mut self, scan: NewScan) {
        if self.is_working() {
            return;
        }
        let project = self.project.take();
        self.run(move |report| {
            let cloud = fusion::read_ply(&scan.file)
                .with_context(|| format!("could not open {}", scan.file.display()));
            let result = cloud.map(|cloud| {
                report(News::ToClick(scan, drawing(&cloud, 0.0)));
                String::new()
            });
            (project, result)
        });
    }

    /// The next news from the running work.
    pub fn next_news(&mut self) -> Option<News> {
        match self.work.as_ref()?.try_recv() {
            Ok(Message::News(news)) => return Some(news),
            Ok(Message::Done(project, result)) => {
                let positions = project.as_ref().map(|p| p.positions().to_vec());
                self.positions = positions.unwrap_or_default();
                if project.is_none() {
                    // It could not be opened, so another one can be chosen.
                    self.folder = None;
                }
                self.project = project;
                self.notice = match result {
                    Ok(text) => (!text.is_empty()).then_some(Notice::Done(text)),
                    Err(error) => Some(Notice::Problem(sentence(&error))),
                };
            }
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.project = None;
                self.positions.clear();
                self.folder = None;
                self.warn("The calculations stopped early. Open the project again.".to_owned());
            }
        }
        self.work = None;
        None
    }

    fn run(
        &mut self,
        work: impl FnOnce(Report) -> (Option<Project>, Result<String>) + Send + 'static,
    ) {
        let (sender, messages): (Sender<Message>, _) = channel();
        let context = self.context.clone();
        thread::spawn(move || {
            // Nobody listens any more when the window has closed.
            let (project, result) = work(&|news| {
                _ = sender.send(Message::News(news));
                context.request_repaint();
            });
            if let Err(error) = &result {
                tracing::warn!("project: {error:#}");
            }
            _ = sender.send(Message::Done(project, result));
            drop(sender);
            context.request_repaint();
        });
        self.work = Some(messages);
        self.notice = None;
    }
}

type Report<'a> = &'a dyn Fn(News);

fn perform(project: &mut Project, task: Task, report: Report) -> Result<String> {
    let (done, spacing) = match task {
        Task::Add(NewScan {
            file,
            name,
            position,
        }) => {
            let placed = project.add(&file, &name, &position)?;
            report(News::Added);
            (added(&name, &placed), Spacing::default())
        }
        Task::AddByPoints(scan, matches) => {
            let NewScan {
                file,
                name,
                position,
            } = scan;
            let placed = project.add_by_points(&file, &name, &position, &matches)?;
            report(News::Added);
            (added(&name, &placed), Spacing::default())
        }
        Task::Remove(name) => {
            let kept = project.remove(&name)?;
            let done = format!("Removed {name}. Its file is kept: {}", kept.display());
            (done, Spacing::default())
        }
        Task::Merge(spacing) => {
            merge(project, spacing, report)?;
            return Ok(String::new());
        }
    };
    // The change is saved, so its text must not get lost with an error.
    show_scans(project, report)
        .and_then(|()| merge(project, spacing, report))
        .with_context(|| format!("{done} But the view is not up to date"))?;
    Ok(done)
}

fn added(name: &str, placed: &Placed) -> String {
    let (how, fit) = match placed {
        Placed::First => return format!("Added {name}. The next scans are placed on it."),
        Placed::ByMarkers(count, fit) => (format!("{count} markers on the plate"), fit),
        Placed::ByShape(fit) => ("its shape".to_owned(), fit),
        Placed::ByPoints(fit) => ("your points and its shape".to_owned(), fit),
    };
    let (shared, error) = (fit.overlap * 100.0, fit.error);
    format!(
        "Added {name}, placed by {how}: {shared:.0}% of the surface is shared, typically \
         {error:.3} mm apart."
    )
}

fn show(project: &Project, report: Report) -> Result<()> {
    show_scans(project, report)?;
    match project.combined() {
        Ok(Some(cloud)) => {
            let spacing = spacing_of(&cloud);
            report(News::Clean(drawing(&cloud, spacing), spacing));
        }
        // It can be made again at any time.
        Ok(None) | Err(_) => merge(project, Spacing::default(), report)?,
    }
    Ok(())
}

fn show_scans(project: &Project, report: Report) -> Result<()> {
    let scans = project.placed_scans()?;
    let drawings = scans.into_par_iter();
    let drawings = drawings.map(|scan| (scan.name, drawing(&scan.cloud, 0.0)));
    report(News::Scans(drawings.collect()));
    Ok(())
}

fn merge(project: &Project, spacing: Spacing, report: Report) -> Result<()> {
    let (_, points) = project.combine(spacing)?;
    let (points, colors) = points
        .into_iter()
        .map(|p| {
            let point = CloudPoint {
                position: p.position,
                frame: 0,
                distance: 0.0,
                to_scanner: p.to_scanner,
            };
            (point, p.color)
        })
        .unzip();
    let cloud = Cloud {
        points,
        colors: Some(colors),
        markers: Vec::new(),
    };
    let spacing = spacing.millimetres();
    report(News::Clean(drawing(&cloud, spacing), spacing));
    Ok(())
}

/// Roughly the distance between the points, from how thinly they cover an object
/// of this size. It only decides the shade and the size of the dots.
fn spacing_of(cloud: &Cloud) -> f32 {
    let extent = Extent::new(cloud.points.iter().map(|p| &p.position));
    let area = 4.0 * std::f32::consts::PI * extent.radius.powi(2);
    (area / cloud.points.len().max(1) as f32).sqrt()
}

fn drawing(cloud: &Cloud, spacing: f32) -> Drawing {
    let normals = normals(cloud, spacing);
    let dots = cloud.points.par_iter().zip(normals).enumerate();
    let dots = dots.map(|(i, (point, normal))| {
        let color = cloud.colors.as_ref().map_or(NO_COLOR, |colors| colors[i]);
        Dot::new(point.position.into(), color, normal)
    });
    Drawing {
        dots: dots.collect(),
        extent: Extent::new(cloud.points.iter().map(|p| &p.position)),
    }
}

/// An error with its causes, to be read by the user.
fn sentence(error: &anyhow::Error) -> String {
    let text = format!("{error:#}.");
    let mut letters = text.chars();
    let first = letters.next().map(|l| l.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use nalgebra::{Isometry3, Point3, Vector3};

    use super::*;

    /// Half of an uneven lump, seen from outside.
    fn save_lump(path: &Path, at: Isometry3<f32>, is_kept: impl Fn(f32) -> bool) {
        let mut points = Vec::new();
        for i in 0..40_000 {
            let z = 1.0 - (i as f32 + 0.5) / 20_000.0;
            let around = i as f32 * 2.399_963;
            let level = (1.0 - z * z).sqrt();
            let d = Vector3::new(level * around.cos(), level * around.sin(), z);
            let bumps = 2.5 * (3.0 * d.x + 1.0).sin() * (2.0 * d.y).cos()
                + 2.0 * (4.0 * d.z + 2.0 * d.x).sin()
                + 1.5 * (5.0 * d.y + 0.5).sin();
            if is_kept(d.z) {
                points.push(CloudPoint {
                    position: at * Point3::from(d * (18.0 + bumps)),
                    frame: 0,
                    distance: 0.0,
                    to_scanner: at * d,
                });
            }
        }
        fusion::write_ply(path, &points, &[]).unwrap();
    }

    /// All news until the work is done.
    fn finish(desk: &mut Desk) -> Vec<News> {
        let start = Instant::now();
        let mut all = Vec::new();
        while desk.is_working() {
            all.extend(desk.next_news());
            assert!(start.elapsed() < Duration::from_secs(60), "takes too long");
            thread::sleep(Duration::from_millis(2));
        }
        all
    }

    fn scan_names(news: &[News]) -> Vec<&str> {
        let scans = news.iter().find_map(|n| match n {
            News::Scans(scans) => Some(scans),
            _ => None,
        });
        scans.unwrap().iter().map(|(n, _)| n.as_str()).collect()
    }

    #[test]
    fn a_project_is_made_changed_and_opened_again() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str| folder.path().join(name);
        let lying = Isometry3::new(Vector3::new(5.0, 8.0, 30.0), Vector3::new(1.5, 0.3, 0.0));
        save_lump(&file("a.ply"), Isometry3::identity(), |z| z > -0.8);
        save_lump(&file("b.ply"), lying, |z| z < 0.8);
        let new = |name: &str, position: &str| NewScan {
            file: file(&format!("{name}.ply")),
            name: name.to_owned(),
            position: position.to_owned(),
        };
        let mut desk = Desk::new(egui::Context::default());
        assert!(desk.open(file("part")));
        assert!(scan_names(&finish(&mut desk)).is_empty());
        assert!(!file("part").join("project.toml").exists());

        desk.start(Task::Add(new("a", "standing")));
        assert!(!desk.open(file("other")), "busy");
        assert_eq!(scan_names(&finish(&mut desk)), ["a"]);
        desk.start(Task::Add(new("b", "lying")));
        assert_eq!(desk.positions().len(), 1, "still shown while it works");
        let news = finish(&mut desk);
        assert_eq!(scan_names(&news), ["a", "b"]);
        assert!(matches!(news.first(), Some(News::Added)));
        assert!(matches!(news.last(), Some(News::Clean(d, _)) if d.dots.len() > 1000));
        assert!(matches!(
            desk.notice(),
            Some(Notice::Done(text)) if text.starts_with("Added b, placed by its shape")
        ));
        assert_eq!(desk.positions().len(), 2);

        // A failure changes nothing and says why.
        desk.start(Task::Add(new("b", "lying")));
        assert!(finish(&mut desk).is_empty());
        let problem = Notice::Problem("There is already a scan called b.".to_owned());
        assert_eq!(desk.notice(), Some(&problem));
        assert_eq!(desk.positions().len(), 2);

        desk.prepare_clicks(new("b", "side"));
        assert!(matches!(finish(&mut desk)[..], [News::ToClick(..)]));
        desk.start(Task::Remove("a".to_owned()));
        assert_eq!(scan_names(&finish(&mut desk)), ["b"]);
        desk.close();
        assert!(desk.folder().is_none());
        assert!(desk.open(file("part")));
        assert_eq!(scan_names(&finish(&mut desk)), ["b"]);
        assert_eq!(desk.notice(), None);

        desk.close();
        std::fs::write(file("part").join("project.toml"), "damaged").unwrap();
        assert!(desk.open(file("part")));
        finish(&mut desk);
        assert!(desk.folder().is_none(), "another one can be chosen");
        assert!(matches!(desk.notice(), Some(Notice::Problem(_))));
    }
}
