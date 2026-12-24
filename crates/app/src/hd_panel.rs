//! Scans a turn of the table in Full-field HD with colour (story H-03): the
//! settings that only it has, and what is known about the running one.

use std::path::PathBuf;

use device_api::FullFieldBrightness;
use eframe::egui::Ui;
use engine::library;
use engine::{EngineError, HdTurn, JoinNews, Notice, ScanCommand};
use scanning::{ScanError, ScanSettings, ShotNews, ShotUpdate};
use solidcraft_ui_kit::{self as ui_kit, Slider};
use turntable::OutOfRange;

use crate::forms;
use crate::status_bar::{self, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    LookingForTable,
    WaitingForVideo,
    Taking { done: u32 },
    Joining,
}

/// What the window has to do next.
#[derive(Debug, PartialEq)]
pub enum Next {
    Show(PathBuf),
    /// The turn ended early, but the stops it has can be joined.
    Join(ScanCommand),
    /// There is nothing to show.
    GiveUp,
}

struct Running {
    turn: HdTurn,
    stage: Stage,
    result: Option<PathBuf>,
    /// Why there is less than planned.
    problem: Option<String>,
    summary: Option<Notice>,
    seen: Option<Seen>,
}

/// What the preview knows after the newest stop.
struct Seen {
    markers_in_view: usize,
    markers: usize,
    stops: usize,
    placed: usize,
    is_newest_placed: bool,
}

pub struct HdPanel {
    stops: u32,
    running: Option<Running>,
    /// About the last turn.
    notice: Option<Notice>,
}

impl HdPanel {
    pub fn new() -> Self {
        Self {
            stops: HdTurn::USUAL_STOPS,
            running: None,
            notice: None,
        }
    }

    /// The rows for this method in the scan settings.
    pub fn rows(&mut self, ui: &mut Ui) {
        let whole = Slider {
            integer: true,
            format: |stops| format!("{stops:.0}"),
            ..Slider::default()
        };
        ui_kit::row(ui, "Stops per Turn", |ui| {
            ui_kit::slider(ui, &mut self.stops, HdTurn::STOPS, whole)
        });
        forms::note(
            ui,
            "The table turns a step and stops, then the scanner takes a shot and a photo, for one \
             full turn. Keep the scanner still and the markers on the plate in view.",
        );
        forms::warning(ui, "Start turns the light on and moves the table.");
    }

    pub fn turn(&self, brightness: FullFieldBrightness) -> Result<HdTurn, OutOfRange> {
        use library::Kind::Recording;
        Ok(HdTurn {
            folder: library::free_folder(&library::home(Recording), Recording),
            step: HdTurn::step_of(self.stops)?,
            stops: self.stops,
            brightness,
            above: ScanSettings::default().above,
        })
    }

    /// Follows a turn that the engine took.
    pub fn started(&mut self, turn: HdTurn) {
        self.notice = None;
        self.running = Some(Running {
            turn,
            stage: Stage::LookingForTable,
            result: None,
            problem: None,
            summary: None,
            seen: None,
        });
    }

    pub fn stage(&self) -> Option<Stage> {
        self.running.as_ref().map(|running| running.stage)
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// For the strip and the empty view.
    pub fn progress(&self) -> Option<String> {
        let running = self.running.as_ref()?;
        Some(match running.stage {
            Stage::LookingForTable => "HD: looking for the turntable".to_owned(),
            Stage::WaitingForVideo => {
                "HD: waiting for the scanner, up to 15 seconds or so".to_owned()
            }
            Stage::Taking { done } => format!("HD: {done} of {} stops taken", running.turn.stops),
            Stage::Joining => "HD: joining the shots".to_owned(),
        })
    }

    /// For the status bar.
    pub fn status(&self) -> Vec<status_bar::Part> {
        let Some(seen) = self.running.as_ref().and_then(|r| r.seen.as_ref()) else {
            return Vec::new();
        };
        let in_view = format!("Markers in view: {}", seen.markers_in_view);
        let found = format!("Markers found: {}", seen.markers);
        let placed = format!("Position known at {} of {} stops", seen.placed, seen.stops);
        let mut parts = vec![
            (in_view, Kind::MarkersInView),
            (found, Kind::Markers),
            (placed, Kind::Plain),
        ];
        if !seen.is_newest_placed {
            let text = "The newest stop shows too few known markers";
            parts.push((text.to_owned(), Kind::Warning));
        }
        parts
    }

    pub fn saw(&mut self, update: &ShotUpdate) {
        if let Some(running) = &mut self.running {
            running.seen = Some(Seen {
                markers_in_view: update.markers_in_view,
                markers: update.markers.len(),
                stops: update.stops,
                placed: update.placed,
                is_newest_placed: update.is_newest_placed,
            });
        }
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    pub fn forget_notice(&mut self) {
        self.notice = None;
    }

    pub fn receive(&mut self, news: JoinNews) -> Option<Next> {
        let running = self.running.as_mut()?;
        match news {
            JoinNews::LookingForTable => running.stage = Stage::LookingForTable,
            // The camera opens next, and with it the light.
            JoinNews::TableConnected { .. } | JoinNews::Shot(ShotNews::WaitingForVideo) => {
                running.stage = Stage::WaitingForVideo;
            }
            JoinNews::StopTaken { number, .. } => running.stage = Stage::Taking { done: number },
            JoinNews::ShotsTaken => running.stage = Stage::Joining,
            JoinNews::ShotsJoined { marker_errors, .. } => {
                running.summary = Some(summary(&marker_errors));
            }
            JoinNews::Saved { path, .. } => running.result = Some(path),
            JoinNews::StopSeen(_)
            | JoinNews::Shot(ShotNews::NoAnswer)
            | JoinNews::RecordingJoined { .. }
            | JoinNews::Colored { .. } => {}
            JoinNews::Done(result) => return Some(self.finish(result)),
        }
        None
    }

    fn finish(&mut self, result: Result<(), EngineError>) -> Next {
        let Some(mut running) = self.running.take() else {
            return Next::GiveUp;
        };
        let error = match (result, running.result.take()) {
            (Ok(()), Some(path)) => {
                self.notice = match running.problem {
                    Some(problem) => Some(Notice::Problem(problem)),
                    None => running.summary,
                };
                return Next::Show(path);
            }
            (Ok(()), None) => EngineError::StoppedEarly,
            (Err(error), _) => error,
        };
        let why = if matches!(error, EngineError::Scan(ScanError::Cancelled)) {
            "HD scan stopped".to_owned()
        } else {
            format!("HD scan ended early: {}", error.whole_text())
        };
        if let Stage::Taking { done } = running.stage {
            let of = running.turn.stops;
            running.problem = Some(format!("{why}. This is from {done} of {of} stops."));
            running.stage = Stage::Joining;
            let join = ScanCommand::JoinShots {
                folder: running.turn.folder.clone(),
                above: running.turn.above,
            };
            self.running = Some(running);
            return Next::Join(join);
        }
        self.notice = Some(Notice::Problem(why + "."));
        Next::GiveUp
    }
}

fn summary(marker_errors: &[Option<f64>]) -> Notice {
    let (placed, stops) = (marker_errors.iter().flatten().count(), marker_errors.len());
    if placed < stops {
        let missing = stops - placed;
        return Notice::Problem(format!(
            "HD scan done, but {missing} of {stops} stops are left out because they show too few \
             known markers. Press Save to keep it."
        ));
    }
    let worst = marker_errors.iter().flatten().copied().fold(0.0, f64::max);
    Notice::Done(format!(
        "HD scan done: the markers of all {stops} stops fit within {worst:.3} mm. Press Save to \
         keep it."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started() -> HdPanel {
        let mut panel = HdPanel::new();
        let turn = HdTurn {
            folder: PathBuf::from("hd-1"),
            ..panel.turn(FullFieldBrightness::DARKEST).unwrap()
        };
        panel.started(turn);
        panel
    }

    fn stop(number: u32) -> JoinNews {
        JoinNews::StopTaken { number, of: 24 }
    }

    fn join(panel: &mut HdPanel) -> Option<Next> {
        let path = PathBuf::from("hd-1/scan.ply");
        let joined = JoinNews::ShotsJoined {
            marker_errors: vec![Some(0.02), Some(0.03)],
            markers: 17,
        };
        assert_eq!(panel.receive(joined), None);
        assert_eq!(panel.receive(JoinNews::Saved { path, points: 5 }), None);
        panel.receive(JoinNews::Done(Ok(())))
    }

    #[test]
    fn a_full_turn_is_shown_with_how_well_it_fits() {
        let mut panel = started();
        assert_eq!(panel.receive(JoinNews::LookingForTable), None);
        assert_eq!(panel.receive(stop(1)), None);
        assert_eq!(panel.progress().unwrap(), "HD: 1 of 24 stops taken");
        assert_eq!(panel.receive(JoinNews::ShotsTaken), None);
        assert_eq!(panel.stage(), Some(Stage::Joining));
        let shown = Next::Show(PathBuf::from("hd-1/scan.ply"));
        assert_eq!(join(&mut panel), Some(shown));
        assert!(!panel.is_running());
        assert!(matches!(panel.notice(), Some(Notice::Done(text)) if text.contains("0.030 mm")));
    }

    #[test]
    fn a_stopped_turn_joins_the_stops_it_has() {
        let mut panel = started();
        panel.receive(stop(5));
        let cancelled = || JoinNews::Done(Err(ScanError::Cancelled.into()));
        let next = panel.receive(cancelled());
        assert!(matches!(
            next,
            Some(Next::Join(ScanCommand::JoinShots { folder, .. })) if folder.as_os_str() == "hd-1"
        ));
        assert!(panel.is_running());
        assert!(matches!(join(&mut panel), Some(Next::Show(_))));
        assert!(matches!(panel.notice(), Some(Notice::Problem(text)) if text.contains("5 of 24")));
    }

    #[test]
    fn a_turn_without_stops_or_without_a_result_ends_with_a_reason() {
        let mut panel = started();
        let failed = || JoinNews::Done(Err(EngineError::TableTurning));
        assert_eq!(panel.receive(failed()), Some(Next::GiveUp));
        assert!(!panel.is_running());
        assert!(matches!(panel.notice(), Some(Notice::Problem(text)) if text.contains("turning")));

        // It must not try to join them again and again.
        let mut panel = started();
        panel.receive(stop(1));
        assert!(matches!(panel.receive(failed()), Some(Next::Join(_))));
        assert_eq!(panel.receive(failed()), Some(Next::GiveUp));
    }

    #[test]
    fn stops_without_a_place_are_told() {
        let notice = summary(&[Some(0.01), None, Some(0.02)]);
        assert!(matches!(notice, Notice::Problem(text) if text.contains("1 of 3 stops")));
    }
}
