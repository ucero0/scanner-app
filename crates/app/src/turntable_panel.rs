//! Controls for the turntable, and its part in a scan (story T-10).

use eframe::egui::{self, Ui};
use solidcraft_ui_kit::{self as ui_kit, Button, Slider};
use turntable::{Connect, Remote, State, Status, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};

use crate::controller::{Controller, Phase};
use crate::forms;
use crate::loading::Source;
use crate::table_scan::{FULL_TURN, Step, TableScan};

/// Slow enough for many laser lines per degree, and in Revo Scan's range.
const TURN_SECONDS: f64 = 60.0;

pub struct TurntablePanel {
    context: egui::Context,
    connect: Connect,
    remote: Option<Remote>,
    scan: Option<TableScan>,
    /// Start, Pause, Resume and Stop of a scan count for the table too.
    is_used: bool,
    turn_seconds: f64,
    tilt_seconds: f64,
    /// For the turn buttons, in degrees.
    angle: f64,
    tilt: f64,
}

impl TurntablePanel {
    pub fn new(context: egui::Context, connect: Connect) -> Self {
        Self {
            context,
            connect,
            remote: None,
            scan: None,
            is_used: false,
            turn_seconds: TURN_SECONDS,
            // Gentle, because objects can slide.
            tilt_seconds: *TiltSpeed::LIMITS.end(),
            angle: 90.0,
            tilt: 0.0,
        }
    }

    /// Call it for every new scan. Playing a recording needs no turntable.
    pub fn scan_started(&mut self, source: Option<&Source>) {
        let is_wanted = self.is_used && source == Some(&Source::Scanner);
        self.scan = is_wanted.then(|| TableScan::new(self.turn_seconds));
        if is_wanted {
            self.connect_if_needed();
        }
    }

    pub fn is_used(&self) -> bool {
        self.is_used
    }

    pub fn use_or_not(&mut self) {
        self.is_used = !self.is_used;
        if self.is_used {
            self.connect_if_needed();
        }
    }

    /// For the status bar, while a scan would use the table.
    pub fn connection(&self) -> Option<(&'static str, bool)> {
        self.is_used
            .then(|| match self.remote.as_ref().map(Remote::status) {
                Some(Status::Connecting) => ("Turntable: connecting...", true),
                Some(Status::Connected(_)) => ("Turntable connected", true),
                Some(Status::Ended(_)) | None => ("Turntable not connected", false),
            })
    }

    /// Keeps the table and the scan together. `tracked` counts the frames of
    /// this scan with a known position.
    pub fn follow_scan(&mut self, controller: &mut Controller, tracked: usize) {
        let (Some(scan), Some(remote)) = (&mut self.scan, &mut self.remote) else {
            return;
        };
        let phase = controller.phase();
        let state = match remote.status() {
            Status::Connected(state) => state,
            Status::Connecting => {
                scan.wait_for_table(phase, tracked);
                if matches!(phase, Phase::Finishing | Phase::Ready) {
                    self.scan = None;
                }
                return;
            }
            Status::Ended(problem) => {
                self.scan = None;
                if matches!(phase, Phase::Scanning | Phase::Paused) {
                    controller.warn(format!(
                        "The scan goes on without the turntable ({problem}). Press Stop when \
                         you have everything."
                    ));
                }
                return;
            }
        };
        match scan.step(phase, tracked, state.last_turn) {
            Step::None => {}
            Step::Turn(degrees) => match turn_values(degrees, self.turn_seconds) {
                Ok((angle, speed)) => scan.turn_started(remote.turn(angle, speed)),
                Err(error) => {
                    self.scan = None;
                    controller.warn(error.to_string());
                }
            },
            Step::StopTable => remote.stop(),
            Step::PauseScan => {
                controller.pause();
                let reason = state
                    .problem
                    .unwrap_or("the turntable was stopped".to_owned());
                controller.warn(format!(
                    "Scan paused ({reason}). Press Resume to scan the rest of the turn."
                ));
            }
            Step::FinishScan => {
                controller.stop();
                self.scan = None;
            }
        }
        if matches!(phase, Phase::Finishing | Phase::Ready) {
            self.scan = None;
        }
    }

    pub fn is_moving(&self) -> bool {
        self.state().is_some_and(|s| s.is_turning || s.is_tilting)
    }

    pub fn stop(&self) {
        if let Some(remote) = &self.remote {
            remote.stop();
        }
    }

    /// The rows of the card.
    pub fn rows(&mut self, ui: &mut Ui) {
        let status = self.remote.as_ref().map(Remote::status);
        match status {
            None => self.connect_button(ui),
            Some(Status::Connecting) => {
                forms::note(ui, "Looking for the turntable...");
                if ui_kit::button(ui, "Cancel", Button::Normal).clicked() {
                    self.remote = None;
                }
            }
            Some(Status::Ended(problem)) => {
                forms::warning(ui, &problem);
                self.connect_button(ui);
            }
            Some(Status::Connected(state)) => self.controls(ui, &state),
        }
    }

    /// Takes a few seconds in the background, and moves nothing.
    fn connect_if_needed(&mut self) {
        let status = self.remote.as_ref().map(Remote::status);
        if matches!(status, None | Some(Status::Ended(_))) {
            // The old connection must be gone first.
            self.remote = None;
            let context = self.context.clone();
            self.remote = Some(Remote::connect(self.connect, move || {
                context.request_repaint()
            }));
        }
    }

    fn connect_button(&mut self, ui: &mut Ui) {
        if ui_kit::button(ui, "Connect", Button::Primary).clicked() {
            self.connect_if_needed();
        }
        forms::note(
            ui,
            "For Revopoint's dual-axis turntable, over Bluetooth. Close Revo Scan first. \
             Connecting doesn't move it.",
        );
    }

    fn controls(&mut self, ui: &mut Ui, state: &State) {
        let turn = if state.is_turning {
            "turning".to_owned()
        } else {
            degrees(state.turn_angle)
        };
        ui_kit::value_row(ui, "Turned To", &turn);
        ui_kit::value_row(ui, "Tilted To", &degrees(state.tilt_angle));
        if let Some(problem) = &state.problem {
            forms::warning(ui, problem);
        }
        // During such a scan, only Stop makes sense.
        ui.add_enabled_ui(self.scan.is_none(), |ui| {
            ui.add_enabled_ui(!state.is_turning, |ui| self.turn_rows(ui));
            ui.add_enabled_ui(!state.is_tilting, |ui| self.tilt_rows(ui));
        });
        if ui_kit::button(ui, "Disconnect", Button::Normal).clicked() {
            self.remote = None;
            // A new connection knows nothing about the old turn.
            self.scan = None;
        }
    }

    fn turn_rows(&mut self, ui: &mut Ui) {
        ui_kit::section_heading(ui, "Turn");
        let seconds = Slider {
            format: |seconds| format!("{seconds:.0} s"),
            logarithmic: true,
            ..Slider::default()
        };
        ui_kit::row(ui, "Time per Turn", |ui| {
            ui_kit::slider(ui, &mut self.turn_seconds, TurnSpeed::LIMITS, seconds)
        });
        ui_kit::row(ui, "Angle", |ui| {
            let limits = 0.1..=*TurnAngle::LIMITS.end();
            let field = egui::DragValue::new(&mut self.angle);
            ui.add(field.range(limits).suffix("°"))
        });
        let (mut turn, mut goes_back) = (None, false);
        ui.horizontal_wrapped(|ui| {
            let (clockwise, back) = (
                "Clockwise, seen from above",
                "Counter-clockwise, seen from above",
            );
            for (name, degrees, help) in [
                ("Turn +", self.angle, clockwise),
                ("Turn −", -self.angle, back),
                ("Full Turn", FULL_TURN, clockwise),
            ] {
                let button = ui_kit::button(ui, name, Button::Normal);
                if button.on_hover_text(help).clicked() {
                    turn = Some(degrees);
                }
            }
            let help = "The shorter way to where the table was when switched on";
            let button = ui_kit::button(ui, "Back to 0°", Button::Normal);
            goes_back = button.on_hover_text(help).clicked();
        });
        let Some(remote) = &mut self.remote else {
            return;
        };
        // The sliders only offer valid values.
        if let Some(Ok((angle, speed))) = turn.map(|t| turn_values(t, self.turn_seconds)) {
            remote.turn(angle, speed);
        } else if let (true, Ok(speed)) = (goes_back, TurnSpeed::new(self.turn_seconds)) {
            remote.turn_back(speed);
        }
    }

    fn tilt_rows(&mut self, ui: &mut Ui) {
        ui_kit::section_heading(ui, "Tilt");
        forms::note(ui, "Objects can slide off a tilted plate.");
        let angle = Slider {
            format: degrees,
            ..Slider::default()
        };
        ui_kit::row(ui, "Tilt", |ui| {
            ui_kit::slider(ui, &mut self.tilt, TiltAngle::LIMITS, angle)
        });
        ui_kit::row(ui, "Slowness", |ui| {
            let slowness = Slider {
                format: |slowness| format!("{slowness:.0}"),
                ..Slider::default()
            };
            ui_kit::slider(ui, &mut self.tilt_seconds, TiltSpeed::LIMITS, slowness)
        });
        ui.horizontal(|ui| {
            let tilt = ui_kit::button(ui, "Tilt to This", Button::Normal).clicked();
            let level = ui_kit::button(ui, "Level", Button::Normal).clicked();
            // The sliders only offer valid values.
            if let (Some(remote), Ok(angle), Ok(speed)) = (
                &self.remote,
                TiltAngle::new(self.tilt),
                TiltSpeed::new(self.tilt_seconds),
            ) {
                if tilt {
                    remote.tilt(angle, speed);
                } else if level {
                    remote.level(speed);
                }
            }
        });
    }

    /// `None` unless it is connected.
    fn state(&self) -> Option<State> {
        match self.remote.as_ref()?.status() {
            Status::Connected(state) => Some(state),
            Status::Connecting | Status::Ended(_) => None,
        }
    }
}

fn turn_values(
    degrees: f64,
    seconds: f64,
) -> Result<(TurnAngle, TurnSpeed), turntable::OutOfRange> {
    Ok((TurnAngle::new(degrees)?, TurnSpeed::new(seconds)?))
}

fn degrees(angle: f64) -> String {
    format!("{angle:.1}°")
}
