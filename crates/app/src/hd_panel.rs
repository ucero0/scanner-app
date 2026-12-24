//! Scans a turn of the table in Full-field HD with colour (story H-03): the
//! settings that only it has, and what is known about the running one.

use device_api::FullFieldBrightness;
use eframe::egui::Ui;
use engine::library;
use engine::{EngineError, HdTurn, JoinNews, Notice};
use scanning::{ScanError, ScanSettings, ShotNews, ShotUpdate};
use solidcraft_ui_kit::{self as ui_kit, Slider};
use turntable::OutOfRange;

use crate::forms;
use crate::status_bar::{self, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    LookingForTable,
    WaitingForVideo,
    Taking { done: u32 },
}

struct Running {
    turn: HdTurn,
    stage: Stage,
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
    /// It was the method at the last start, and is chosen again as soon as the
    /// turntable is connected.
    pub waits_for_table: bool,
    running: Option<Running>,
    /// How well the shots of the last scan fit.
    notice: Option<Notice>,
}

impl HdPanel {
    pub fn new() -> Self {
        Self {
            stops: HdTurn::USUAL_STOPS,
            waits_for_table: false,
            running: None,
            notice: None,
        }
    }

    pub fn stops(&self) -> u32 {
        self.stops
    }

    /// Too few or too many become what is possible.
    pub fn set_stops(&mut self, stops: u32) {
        self.stops = stops.clamp(*HdTurn::STOPS.start(), *HdTurn::STOPS.end());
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
            seen: None,
        });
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

    pub fn receive(&mut self, news: &JoinNews) {
        if let JoinNews::ShotsJoined { marker_errors, .. } = news {
            self.notice = Some(summary(marker_errors));
        }
        let Some(running) = &mut self.running else {
            return;
        };
        match news {
            JoinNews::LookingForTable => running.stage = Stage::LookingForTable,
            // The camera opens next, and with it the light.
            JoinNews::TableConnected { .. } | JoinNews::Shot(ShotNews::WaitingForVideo) => {
                running.stage = Stage::WaitingForVideo;
            }
            JoinNews::StopTaken { number, .. } => running.stage = Stage::Taking { done: *number },
            _ => {}
        }
    }

    /// The turn is over. Returns what the user should know if it is not complete.
    pub fn ended(&mut self, result: &Result<(), EngineError>) -> Option<String> {
        let running = self.running.take()?;
        let error = result.as_ref().err()?;
        let why = if matches!(error, EngineError::Scan(ScanError::Cancelled)) {
            "The HD turn was stopped".to_owned()
        } else {
            format!("The HD turn ended early: {}", error.whole_text())
        };
        let of = running.turn.stops;
        Some(match running.stage {
            Stage::Taking { done } => format!("{why}. It has {done} of {of} stops."),
            Stage::LookingForTable | Stage::WaitingForVideo => format!("{why}."),
        })
    }
}

fn summary(marker_errors: &[Option<f64>]) -> Notice {
    let (placed, stops) = (marker_errors.iter().flatten().count(), marker_errors.len());
    if placed < stops {
        let missing = stops - placed;
        return Notice::Problem(format!(
            "Scan done, but {missing} of {stops} HD stops are left out because they show too few \
             known markers. Press Save to keep it."
        ));
    }
    let worst = marker_errors.iter().flatten().copied().fold(0.0, f64::max);
    Notice::Done(format!(
        "Scan done: the markers of all {stops} HD stops fit within {worst:.3} mm. Press Save to \
         keep it."
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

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

    #[test]
    fn a_full_turn_ends_without_a_problem_and_the_scan_tells_how_it_fits() {
        let mut panel = started();
        panel.receive(&JoinNews::LookingForTable);
        panel.receive(&stop(1));
        assert_eq!(panel.progress().unwrap(), "HD: 1 of 24 stops taken");
        assert_eq!(panel.ended(&Ok(())), None);
        assert!(panel.progress().is_none() && panel.notice().is_none());
        // It is joined when the whole scan ends.
        panel.receive(&JoinNews::ShotsJoined {
            marker_errors: vec![Some(0.02), Some(0.03)],
            markers: 17,
        });
        assert!(matches!(panel.notice(), Some(Notice::Done(text)) if text.contains("0.030 mm")));
    }

    #[test]
    fn an_unfinished_turn_tells_why_and_what_it_has() {
        let mut panel = started();
        panel.receive(&stop(5));
        let text = panel.ended(&Err(ScanError::Cancelled.into())).unwrap();
        assert!(
            text.contains("stopped") && text.contains("5 of 24"),
            "{text}"
        );
        let mut panel = started();
        let text = panel.ended(&Err(EngineError::TableTurning)).unwrap();
        assert!(
            text.contains("turning") && !text.contains("stops."),
            "{text}"
        );
        assert!(panel.progress().is_none());
    }

    #[test]
    fn stops_without_a_place_are_told() {
        let notice = summary(&[Some(0.01), None, Some(0.02)]);
        assert!(matches!(notice, Notice::Problem(text) if text.contains("1 of 3 HD stops")));
    }
}
