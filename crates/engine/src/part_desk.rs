//! Works on a part on another thread, so that the window never freezes
//! (story A-08).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use fusion::{Cloud, CloudPoint, Extent};
use nalgebra::Isometry3;
use part::{
    AlignError, Base, Evidence, FaceOrigin, Match, Merge, OnFaces, OnMirrors, OwnAxes, Part,
    PartError, Placed, PossiblePlace, Scan, SymmetryOrigin, Zero,
};

use crate::{EngineError, Notice, PartCommand, Refusal, Wake};

type Result<T, E = EngineError> = std::result::Result<T, E>;

/// A scan to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewScan {
    pub file: PathBuf,
    pub name: String,
}

/// A change to the part.
#[derive(Debug)]
enum Task {
    Add(NewScan),
    AddByPoints(NewScan, [Match; 3]),
    AddAt(NewScan, Isometry3<f64>),
    Remove { names: Vec<String>, and_merge: bool },
    Merge(Merge),
    DeleteMerge,
    AlignOrigin,
    OriginFromFaces(FaceOrigin),
    OriginFromSymmetry(SymmetryOrigin),
    ResetOrigin,
}

/// Where the part has its axes from now.
#[derive(Debug, Clone, PartialEq)]
pub enum Turned {
    ToOwnAxes(OwnAxes),
    OntoFaces(OnFaces),
    OntoMirrors(OnMirrors),
    BackToFirstScan,
}

/// The merged body.
pub struct Body {
    pub cloud: Cloud,
    /// About how far apart the points are, in millimetres.
    pub spacing: f32,
}

pub enum News {
    /// Every scan by name, in its place.
    Scans(Vec<(String, Cloud)>),
    /// `None` when the scans are separate bodies.
    Merged(Option<Body>),
    /// A scan that is not in the part yet, to click on.
    ToClick(NewScan, Cloud),
    /// Where a scan fits that has no place yet. At least one, the likeliest first.
    Places(NewScan, Cloud, Vec<PossiblePlace>),
    /// The scan has its place in the part now.
    Added(Placed),
    /// The scan is in the part and waits for a place. This is the part's own copy.
    Waits(NewScan),
    /// The part has other axes, so all clouds that follow are in new places.
    Turned(Turned),
    /// The last news of a command, with what was done or why not.
    Done(Option<Notice>),
}

enum Message {
    News(News),
    /// The last one. The text says what was done.
    Done(Option<Part>, Result<String>),
}

pub struct Desk {
    wake: Wake,
    folder: Option<PathBuf>,
    /// Away while a thread works on it.
    part: Option<Part>,
    /// As they were before the running work.
    scans: Vec<Scan>,
    waiting: Vec<NewScan>,
    own_axes: Option<Isometry3<f64>>,
    merge: Option<Merge>,
    work: Option<Receiver<Message>>,
}

impl Desk {
    pub(crate) fn new(wake: Wake) -> Self {
        Self {
            wake,
            folder: None,
            part: None,
            scans: Vec::new(),
            waiting: Vec::new(),
            own_axes: None,
            merge: None,
            work: None,
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn is_working(&self) -> bool {
        self.work.is_some()
    }

    /// In the order in which they were added.
    pub fn scans(&self) -> &[Scan] {
        &self.scans
    }

    /// Scans of the part that have no place yet.
    pub fn waiting(&self) -> &[NewScan] {
        &self.waiting
    }

    /// Moves the part from the axes of its first scan to its own.
    pub fn own_axes(&self) -> Option<Isometry3<f64>> {
        self.own_axes
    }

    pub fn merge(&self) -> Option<Merge> {
        self.merge
    }

    pub(crate) fn check(&self, command: &PartCommand) -> Result<(), Refusal> {
        if self.is_working() {
            return Err(Refusal::PartBusy);
        }
        if !matches!(command, PartCommand::Open(_)) && self.folder.is_none() {
            return Err(Refusal::NoPart);
        }
        let is_missing = match command {
            PartCommand::Merge(_)
            | PartCommand::AlignOrigin
            | PartCommand::OriginFromFaces(_)
            | PartCommand::OriginFromSymmetry(_)
            | PartCommand::AddByPoints(..)
            | PartCommand::FindPlaces(_)
            | PartCommand::AddAt(..) => self.scans.is_empty().then_some(Refusal::NoScans),
            PartCommand::DeleteMerge => self.merge.is_none().then_some(Refusal::NotMerged),
            PartCommand::ResetOrigin => self.own_axes.is_none().then_some(Refusal::NoOwnAxes),
            PartCommand::Open(_)
            | PartCommand::Close
            | PartCommand::AddScan(_)
            | PartCommand::ReadToClick(_)
            | PartCommand::RemoveScans { .. } => None,
        };
        is_missing.map_or(Ok(()), Err)
    }

    /// Only after [`Self::check`].
    pub(crate) fn execute(&mut self, command: PartCommand) {
        match command {
            PartCommand::Open(folder) => self.open(folder),
            PartCommand::Close => self.close(),
            PartCommand::ReadToClick(scan) => self.read_to_click(scan),
            PartCommand::FindPlaces(scan) => self.find_places(scan),
            PartCommand::AddAt(scan, place) => self.start(Task::AddAt(scan, place)),
            PartCommand::AddScan(scan) => self.start(Task::Add(scan)),
            PartCommand::AddByPoints(scan, matches) => self.start(Task::AddByPoints(scan, matches)),
            PartCommand::RemoveScans { names, and_merge } => {
                self.start(Task::Remove { names, and_merge });
            }
            PartCommand::Merge(merge) => self.start(Task::Merge(merge)),
            PartCommand::DeleteMerge => self.start(Task::DeleteMerge),
            PartCommand::AlignOrigin => self.start(Task::AlignOrigin),
            PartCommand::OriginFromFaces(origin) => self.start(Task::OriginFromFaces(origin)),
            PartCommand::OriginFromSymmetry(origin) => {
                self.start(Task::OriginFromSymmetry(origin));
            }
            PartCommand::ResetOrigin => self.start(Task::ResetOrigin),
        }
    }

    fn open(&mut self, folder: PathBuf) {
        self.open_and(folder, |part, report| {
            show(part, report).map(|()| String::new())
        });
    }

    /// Starts a new part with its first scan. Not while it is working.
    pub(crate) fn create(&mut self, folder: PathBuf, scan: NewScan) {
        self.open_and(folder, |part, report| {
            perform(part, Task::Add(scan), report)
        });
    }

    fn open_and(
        &mut self,
        folder: PathBuf,
        work: impl FnOnce(&mut Part, Report) -> Result<String> + Send + 'static,
    ) {
        self.part = None;
        self.scans.clear();
        self.waiting.clear();
        self.own_axes = None;
        self.merge = None;
        self.folder = Some(folder.clone());
        self.run(move |report| {
            let mut part = match Part::open(&folder) {
                Err(PartError::NoPart(_)) => Part::new(&folder),
                Err(error) => return (None, Err(error.into())),
                Ok(part) => part,
            };
            let result = work(&mut part, report);
            (Some(part), result)
        });
    }

    fn close(&mut self) {
        self.part = None;
        self.scans.clear();
        self.waiting.clear();
        self.own_axes = None;
        self.merge = None;
        self.folder = None;
    }

    fn start(&mut self, task: Task) {
        let Some(mut part) = self.part.take() else {
            return;
        };
        self.run(move |report| {
            let result = perform(&mut part, task, report);
            (Some(part), result)
        });
    }

    fn read_to_click(&mut self, scan: NewScan) {
        let part = self.part.take();
        self.run(move |report| {
            let result = match fusion::read_ply(&scan.file) {
                Ok(cloud) => {
                    report(News::ToClick(scan, cloud));
                    Ok(String::new())
                }
                Err(source) => Err(EngineError::Cloud {
                    path: scan.file,
                    source,
                }),
            };
            (part, result)
        });
    }

    fn find_places(&mut self, scan: NewScan) {
        let Some(part) = self.part.take() else {
            return;
        };
        self.run(move |report| {
            let find = || {
                let cloud = fusion::read_ply(&scan.file).map_err(|source| EngineError::Cloud {
                    path: scan.file.clone(),
                    source,
                })?;
                let places = part.places(&cloud)?;
                report(News::Places(scan, cloud, places));
                Ok(String::new())
            };
            let result = find();
            (Some(part), result)
        });
    }

    /// The next news from the running work.
    pub(crate) fn next_news(&mut self) -> Option<News> {
        let notice = match self.work.as_ref()?.try_recv() {
            Ok(Message::News(news)) => return Some(news),
            Ok(Message::Done(part, result)) => {
                let scans = part.as_ref().map(|p| p.scans().to_vec());
                self.scans = scans.unwrap_or_default();
                let waiting = part.as_ref().map(waiting);
                self.waiting = waiting.unwrap_or_default();
                self.own_axes = part.as_ref().and_then(Part::own_axes);
                self.merge = part.as_ref().and_then(Part::merge);
                if part.is_none() {
                    // It could not be opened, so another one can be chosen.
                    self.folder = None;
                }
                self.part = part;
                match result {
                    Ok(text) => (!text.is_empty()).then_some(Notice::Done(text)),
                    Err(error) => Some(Notice::Problem(error.sentence())),
                }
            }
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.part = None;
                self.scans.clear();
                self.waiting.clear();
                self.folder = None;
                let problem = "The calculations stopped early. Open the part again.";
                Some(Notice::Problem(problem.to_owned()))
            }
        };
        self.work = None;
        Some(News::Done(notice))
    }

    fn run(
        &mut self,
        work: impl FnOnce(Report) -> (Option<Part>, Result<String>) + Send + 'static,
    ) {
        let (sender, messages): (Sender<Message>, _) = channel();
        let wake = self.wake.clone();
        thread::spawn(move || {
            // Nobody listens any more when the window has closed.
            let (part, result) = work(&|news| {
                _ = sender.send(Message::News(news));
                wake();
            });
            if let Err(error) = &result {
                tracing::warn!("part: {}", error.whole_text());
            }
            _ = sender.send(Message::Done(part, result));
            drop(sender);
            wake();
        });
        self.work = Some(messages);
    }
}

type Report<'a> = &'a dyn Fn(News);

fn perform(part: &mut Part, task: Task, report: Report) -> Result<String> {
    let done = match task {
        Task::Add(NewScan { file, name }) => {
            let placed = part.add(&file, &name)?;
            tell_added(part, name, placed, report)
        }
        Task::AddByPoints(NewScan { file, name }, matches) => {
            let placed = part.add_by_points(&file, &name, &matches)?;
            tell_added(part, name, placed, report)
        }
        Task::AddAt(NewScan { file, name }, place) => {
            let placed = part.add_at(&file, &name, &place)?;
            tell_added(part, name, placed, report)
        }
        Task::Remove { names, and_merge } => {
            let kept = part.remove(&names, and_merge)?;
            removed(&names, &kept, and_merge)
        }
        Task::AlignOrigin => {
            let found = part.align_axes()?;
            let text = describe_origin(&found);
            report(News::Turned(Turned::ToOwnAxes(found)));
            text
        }
        Task::OriginFromFaces(origin) => {
            let found = part.origin_from_faces(&origin)?;
            let text = describe_faces(&origin, &found);
            report(News::Turned(Turned::OntoFaces(found)));
            text
        }
        Task::OriginFromSymmetry(origin) => {
            let found = part.origin_from_symmetry(&origin)?;
            let text = describe_mirrors(&found);
            report(News::Turned(Turned::OntoMirrors(found)));
            text
        }
        Task::ResetOrigin => {
            part.reset_axes()?;
            report(News::Turned(Turned::BackToFirstScan));
            "The part has the origin of its first scan again.".to_owned()
        }
        Task::Merge(merge) => {
            part.set_merge(merge)?;
            rebuild(part, report)?;
            return Ok(match part.scans().len() {
                1 => "Made one clean body from the scan.".to_owned(),
                count => format!("Merged {count} scans into one body."),
            });
        }
        Task::DeleteMerge => {
            part.delete_merge()?;
            report(News::Merged(None));
            return Ok("The scans are separate bodies again.".to_owned());
        }
    };
    // The change is saved, so its text must not get lost with an error.
    show_scans(part, report)
        .and_then(|()| rebuild(part, report))
        .map_err(|error| EngineError::NotShown {
            done: done.clone(),
            source: Box::new(error),
        })?;
    Ok(done)
}

fn waiting(part: &Part) -> Vec<NewScan> {
    let waiting = part.waiting().into_iter();
    waiting.map(|(name, file)| NewScan { file, name }).collect()
}

/// Returns the text about it.
fn tell_added(part: &Part, name: String, placed: Placed, report: Report) -> String {
    let text = added(&name, &placed);
    let waiting = waiting(part).into_iter().find(|scan| scan.name == name);
    report(match waiting {
        Some(scan) => News::Waits(scan),
        None => News::Added(placed),
    });
    text
}

fn waits(name: &str, why: &AlignError) -> String {
    let next = match why {
        AlignError::TooLittleShared(_) => "Click 3 points on both, or scan it from more sides.",
        _ => "Choose one of its possible places, or click 3 points on both.",
    };
    format!("{name} is saved in the part, but it has no place yet: {why}. {next}")
}

fn removed(names: &[String], kept: &[PathBuf], and_merge: bool) -> String {
    let scans = match (names, kept) {
        ([name], [file]) => format!("Removed {name}. Its file is kept: {}", file.display()),
        (_, files) => {
            let folder = files.first().and_then(|file| file.parent());
            let folder = folder.map(|f| f.display().to_string()).unwrap_or_default();
            format!(
                "Removed {} scans. Their files are kept: {folder}",
                names.len()
            )
        }
    };
    if and_merge {
        format!("{scans}\nThe merged body is deleted too.")
    } else {
        scans
    }
}

fn describe_origin(found: &OwnAxes) -> String {
    let level = if found.is_round {
        "on the axis of the round part"
    } else {
        "under the middle of the part"
    };
    let height = match found.base {
        Base::Face => "on the flat face it stands on",
        Base::LowestPoints => "at its lowest points, because no flat underside was found",
    };
    let place = format!("Zero is now {level}, {height}.");
    match found.evidence {
        Evidence::FacesAndWalls | Evidence::RoundShape => place,
        Evidence::Spread => format!(
            "{place} The directions are only a guess, because the part has no clear flat faces \
             or straight walls."
        ),
    }
}

/// The coordinate plane that is square to this axis.
fn plane(axis: usize) -> &'static str {
    ["YZ", "XZ", "XY"][axis]
}

fn describe_mirrors(found: &OnMirrors) -> String {
    let planes: Vec<_> = found.mirrors.iter().map(|m| plane(m.axis)).collect();
    let planes = match &planes[..] {
        [one] => format!("the {one} plane"),
        [first @ .., last] => format!("the {} and {last} planes", first.join(", ")),
        [] => String::new(),
    };
    let error = found.mirrors.iter().map(|m| m.error).fold(0.0, f64::max);
    format!(
        "The part is symmetric about {planes}: its mirror image is typically {error:.3} mm away."
    )
}

fn describe_faces(origin: &FaceOrigin, found: &OnFaces) -> String {
    /// More than what scans of a square part usually show, in degrees.
    const SQUARE: f64 = 0.3;
    let first = plane(origin.first.side.axis());
    let zero = match (origin.zero, found.faces.len()) {
        (Zero::Middle, _) | (Zero::Faces(_), 1) => "in the middle of the part",
        (Zero::Faces(_), 2) => "on both faces, and in the middle along them",
        (Zero::Faces(_), _) => "where the three faces meet",
        (Zero::At(_), _) => "level with the chosen point",
    };
    let turn = match (origin.second, found.angle) {
        (Some(second), Some(angle)) => {
            format!(
                " The second one is parallel to the {} plane; the angle between them is \
             {angle:.2} degrees.",
                plane(second.side.axis())
            ) + if (angle - 90.0).abs() > SQUARE {
                " They are not quite square, so click the larger one first: it decides how the \
             part leans."
            } else {
                ""
            }
        }
        _ => " Without a second face, the part was turned as little as possible.".to_owned(),
    };
    format!("The first face is on the {first} plane, and zero is {zero}.{turn}")
}

fn added(name: &str, placed: &Placed) -> String {
    let (how, fit) = match placed {
        Placed::First => return format!("Added {name}. The next scans are placed on it."),
        Placed::Waiting(why) => return waits(name, why),
        Placed::Chosen(fit) => ("your choice".to_owned(), fit),
        Placed::ByMarkers(count, fit) => (format!("{count} markers on the plate"), fit),
        Placed::ByShape(fit) => ("its shape".to_owned(), fit),
        Placed::ByPoints(fit) => ("your points and its shape".to_owned(), fit),
    };
    let (shared, error) = (fit.overlap * 100.0, fit.error);
    let place = format!(
        "Added {name}, placed by {how}: {shared:.0}% of the surface is shared, typically \
         {error:.3} mm apart."
    );
    if matches!(placed, Placed::ByMarkers(..)) && fit.can_slide() {
        return format!(
            "{place} This is only right if the part was not moved on the plate: its shape can't \
             confirm it."
        );
    }
    place
}

fn show(part: &Part, report: Report) -> Result<()> {
    show_scans(part, report)?;
    if part.merge().is_none() {
        report(News::Merged(None));
        return Ok(());
    }
    match part.merged_body() {
        Ok(Some(cloud)) => {
            let spacing = spacing_of(&cloud);
            report(News::Merged(Some(Body { cloud, spacing })));
        }
        // It can be made again at any time.
        Ok(None) | Err(_) => rebuild(part, report)?,
    }
    Ok(())
}

fn show_scans(part: &Part, report: Report) -> Result<()> {
    let scans = part.placed_scans()?;
    let scans = scans.into_iter().map(|scan| (scan.name, scan.cloud));
    report(News::Scans(scans.collect()));
    Ok(())
}

fn rebuild(part: &Part, report: Report) -> Result<()> {
    let (Some((_, points)), Some(feature)) = (part.rebuild()?, part.merge()) else {
        report(News::Merged(None));
        return Ok(());
    };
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
    let spacing = feature.spacing.millimetres();
    report(News::Merged(Some(Body { cloud, spacing })));
    Ok(())
}

/// Roughly the distance between the points, from how thinly they cover an object
/// of this size. It only decides the shade.
fn spacing_of(cloud: &Cloud) -> f32 {
    let extent = Extent::new(cloud.points.iter().map(|p| &p.position));
    let area = 4.0 * std::f32::consts::PI * extent.radius.powi(2);
    (area / cloud.points.len().max(1) as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use nalgebra::{Point3, Vector3};
    use part::{Alignment, ChosenFace, FaceSide, HeightZero, Pose, Spacing};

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
    fn finish(desk: &mut Desk, notice: &mut Option<Notice>) -> Vec<News> {
        let start = Instant::now();
        let mut all = Vec::new();
        while desk.is_working() {
            match desk.next_news() {
                Some(News::Done(said)) => *notice = said,
                news => all.extend(news),
            }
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
    fn a_weak_origin_is_not_shown_as_a_sure_one() {
        let mut found = OwnAxes {
            motion: Isometry3::identity(),
            evidence: Evidence::FacesAndWalls,
            faces: 0.8,
            walls: 0.1,
            base: Base::Face,
            is_round: false,
        };
        let sure = "Zero is now under the middle of the part, on the flat face it stands on.";
        assert_eq!(describe_origin(&found), sure);
        found.evidence = Evidence::Spread;
        found.base = Base::LowestPoints;
        let text = describe_origin(&found);
        assert!(text.contains("no flat underside was found"), "{text}");
        assert!(text.contains("only a guess"), "{text}");
    }

    #[test]
    fn a_place_that_only_the_markers_show_is_not_shown_as_sure() {
        let fit = |support| Alignment {
            motion: Isometry3::identity(),
            overlap: 0.9,
            error: 0.02,
            support,
        };
        let text = |support| added("a", &Placed::ByMarkers(9, fit(support)));
        assert!(text(0.001).contains("only right if the part was not moved"));
        assert!(!text(0.2).contains("only right"));
        assert!(!added("a", &Placed::ByShape(fit(0.2))).contains("only right"));
    }

    /// Looks the same after a half turn around z.
    fn save_twofold(path: &Path, at: Isometry3<f32>) {
        let half = path.with_extension("half");
        save_lump(&half, Isometry3::identity(), |_| true);
        let half = fusion::read_ply(&half).unwrap().points;
        let half = half.into_iter().filter(|p| p.position.x > 0.0);
        let turned = at * Isometry3::rotation(Vector3::z() * std::f32::consts::PI);
        let points = half.flat_map(|point| {
            [at, turned].map(|at| CloudPoint {
                position: at * point.position,
                to_scanner: at * point.to_scanner,
                ..point
            })
        });
        fusion::write_ply(path, &points.collect::<Vec<_>>(), &[]).unwrap();
    }

    #[test]
    fn a_scan_without_a_certain_place_waits_until_one_is_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str| folder.path().join(name);
        let lying = Isometry3::new(Vector3::new(5.0, 8.0, 30.0), Vector3::new(1.5, 0.3, 0.0));
        save_twofold(&file("a.ply"), Isometry3::identity());
        save_twofold(&file("b.ply"), lying);
        let new = |name: &str| NewScan {
            file: file(&format!("{name}.ply")),
            name: name.to_owned(),
        };
        let mut desk = Desk::new(Arc::new(|| {}));
        let mut notice = None;
        desk.create(file("part"), new("a"));
        finish(&mut desk, &mut notice);
        desk.start(Task::Add(new("b")));
        let news = finish(&mut desk, &mut notice);
        assert_eq!(scan_names(&news), ["a"]);
        let Some(News::Waits(waiting)) = news.first() else {
            panic!("it should wait");
        };
        assert_eq!(desk.waiting(), std::slice::from_ref(waiting));
        assert!(matches!(
            notice.as_ref(),
            Some(Notice::Done(text)) if text.starts_with("b is saved in the part")
        ));

        desk.find_places(waiting.clone());
        let news = finish(&mut desk, &mut notice);
        let [News::Places(_, _, places)] = &news[..] else {
            panic!("no places");
        };
        assert_eq!(places.len(), 2);
        assert_eq!(desk.scans().len(), 1, "nothing has changed");
        desk.start(Task::AddAt(waiting.clone(), places[1].fit.motion));
        let news = finish(&mut desk, &mut notice);
        assert!(matches!(news[0], News::Added(Placed::Chosen(_))));
        assert_eq!(scan_names(&news), ["a", "b"]);
        assert!(desk.waiting().is_empty());
    }

    #[test]
    fn a_part_is_made_changed_and_opened_again() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str| folder.path().join(name);
        let lying = Isometry3::new(Vector3::new(5.0, 8.0, 30.0), Vector3::new(1.5, 0.3, 0.0));
        save_lump(&file("a.ply"), Isometry3::identity(), |z| z > -0.8);
        save_lump(&file("b.ply"), lying, |z| z < 0.8);
        let new = |name: &str| NewScan {
            file: file(&format!("{name}.ply")),
            name: name.to_owned(),
        };
        let mut desk = Desk::new(Arc::new(|| {}));
        let mut notice = None;
        desk.open(file("part"));
        assert!(scan_names(&finish(&mut desk, &mut notice)).is_empty());
        assert!(!file("part").join("project.toml").exists());
        desk.start(Task::AlignOrigin);
        assert!(finish(&mut desk, &mut notice).is_empty());
        let problem = Notice::Problem("The part has no scans yet.".to_owned());
        assert_eq!(notice.as_ref(), Some(&problem));

        desk.start(Task::Add(new("a")));
        let other = PartCommand::Open(file("other"));
        assert_eq!(desk.check(&other), Err(Refusal::PartBusy));
        assert_eq!(scan_names(&finish(&mut desk, &mut notice)), ["a"]);
        desk.start(Task::Add(new("b")));
        assert_eq!(desk.scans().len(), 1, "still shown while it works");
        let news = finish(&mut desk, &mut notice);
        assert_eq!(scan_names(&news), ["a", "b"]);
        assert!(matches!(news.first(), Some(News::Added(_))));
        assert!(matches!(news.last(), Some(News::Merged(None))), "separate");
        assert!(matches!(
            notice.as_ref(),
            Some(Notice::Done(text)) if text.starts_with("Added b, placed by its shape")
        ));
        assert_eq!(desk.scans().len(), 2);

        let merge = Merge {
            spacing: Spacing::new(0.5).unwrap(),
        };
        desk.start(Task::Merge(merge));
        let news = finish(&mut desk, &mut notice);
        assert!(matches!(&news[..], [News::Merged(Some(d))] if d.cloud.points.len() > 1000));
        assert_eq!(desk.merge(), Some(merge));
        let done = Notice::Done("Merged 2 scans into one body.".to_owned());
        assert_eq!(notice.as_ref(), Some(&done));

        // A failure changes nothing and says why.
        desk.start(Task::Add(new("b")));
        assert!(finish(&mut desk, &mut notice).is_empty());
        let problem = Notice::Problem("There is already a scan called b.".to_owned());
        assert_eq!(notice.as_ref(), Some(&problem));
        assert_eq!(desk.scans().len(), 2);

        desk.start(Task::OriginFromFaces(FaceOrigin {
            first: ChosenFace {
                place: Point3::new(500.0, 0.0, 0.0),
                side: FaceSide::Bottom,
            },
            second: None,
            zero: Zero::Middle,
        }));
        assert!(finish(&mut desk, &mut notice).is_empty());
        assert!(matches!(
            notice.as_ref(),
            Some(Notice::Problem(text)) if text.contains("face 1 was not found")
        ));
        desk.start(Task::OriginFromSymmetry(SymmetryOrigin {
            pose: Pose::Lying,
            height: HeightZero::Bottom,
        }));
        assert!(finish(&mut desk, &mut notice).is_empty());
        assert!(matches!(
            notice.as_ref(),
            Some(Notice::Problem(text)) if text.contains("not symmetric")
        ));
        assert_eq!(desk.own_axes(), None);

        for (task, has_own_axes) in [(Task::AlignOrigin, true), (Task::ResetOrigin, false)] {
            desk.start(task);
            let news = finish(&mut desk, &mut notice);
            assert!(matches!(
                news[..],
                [News::Turned(_), News::Scans(_), News::Merged(Some(_))]
            ));
            assert_eq!(desk.own_axes().is_some(), has_own_axes);
            assert!(matches!(notice.as_ref(), Some(Notice::Done(_))));
        }

        desk.read_to_click(new("b"));
        assert!(matches!(
            finish(&mut desk, &mut notice)[..],
            [News::ToClick(..)]
        ));
        let remove = |names: &[&str]| Task::Remove {
            names: names.iter().map(|&name| name.to_owned()).collect(),
            and_merge: false,
        };
        desk.start(remove(&["a"]));
        assert_eq!(scan_names(&finish(&mut desk, &mut notice)), ["b"]);
        for name in ["c", "d"] {
            desk.start(Task::Add(NewScan {
                name: name.to_owned(),
                ..new("a")
            }));
            finish(&mut desk, &mut notice);
        }
        desk.start(remove(&["c", "d"]));
        let news = finish(&mut desk, &mut notice);
        assert_eq!(scan_names(&news), ["b"]);
        let merged = news.iter().filter(|n| matches!(n, News::Merged(_)));
        assert_eq!(merged.count(), 1, "calculated once for both");
        let Some(Notice::Done(text)) = notice.take() else {
            panic!("no text about it");
        };
        assert!(text.starts_with("Removed 2 scans. Their files are kept: "));
        desk.close();
        assert!(desk.folder().is_none());
        desk.open(file("part"));
        assert_eq!(scan_names(&finish(&mut desk, &mut notice)), ["b"]);
        assert_eq!(notice.as_ref(), None);
        assert_eq!(desk.merge(), Some(merge), "keeps its spacing");
        desk.start(Task::DeleteMerge);
        assert!(matches!(
            finish(&mut desk, &mut notice)[..],
            [News::Merged(None)]
        ));
        assert_eq!(desk.merge(), None);

        desk.close();
        desk.create(file("made"), new("a"));
        let news = finish(&mut desk, &mut notice);
        assert!(matches!(news.first(), Some(News::Added(_))));
        assert_eq!(scan_names(&news), ["a"]);
        assert!(file("made").join("project.toml").exists());

        desk.close();
        std::fs::write(file("part").join("project.toml"), "damaged").unwrap();
        desk.open(file("part"));
        finish(&mut desk, &mut notice);
        assert!(desk.folder().is_none(), "another one can be chosen");
        assert!(matches!(notice.as_ref(), Some(Notice::Problem(_))));
    }
}
