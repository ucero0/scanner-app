//! Controls for the turntable, and its part in a scan (story T-10).

use eframe::egui::{self, RichText, Ui};
use turntable::{Remote, State, Status, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};

use crate::controller::{Controller, Phase};
use crate::loading::Source;
use crate::table_scan::{FULL_TURN, Step, TableScan};

/// Slow enough for many laser lines per degree, and in Revo Scan's range.
const TURN_SECONDS: f64 = 60.0;

pub struct TurntablePanel {
    context: egui::Context,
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
    pub fn new(context: egui::Context) -> Self {
        Self {
            context,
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

    /// Belongs next to the scan buttons, because it changes what they do.
    pub fn use_choice(&mut self, ui: &mut Ui, phase: Phase) {
        let choice = egui::Checkbox::new(&mut self.is_used, "Use turntable");
        let choice = ui.add_enabled(phase == Phase::Ready, choice).on_hover_text(
            "Start also turns the table, once around, as soon as the scanner sees the \
                 markers. Pause and Stop also stop it, and the scan ends after the full turn.",
        );
        if choice.changed() && self.is_used {
            self.connect_if_needed();
        }
        if self.is_used {
            match self.remote.as_ref().map(Remote::status) {
                Some(Status::Connecting) => ui.weak("connecting..."),
                Some(Status::Connected(_)) => ui.weak("connected"),
                Some(Status::Ended(_)) | None => {
                    ui.colored_label(ui.visuals().warn_fg_color, "not connected")
                }
            };
        }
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
                    controller.notify(format!(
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
                    controller.notify(error.to_string());
                }
            },
            Step::StopTable => remote.stop(),
            Step::PauseScan => {
                controller.pause();
                let reason = state
                    .problem
                    .unwrap_or("the turntable was stopped".to_owned());
                controller.notify(format!(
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

    /// Always in the same place while the table moves, whichever tab is open.
    pub fn stop_button(&self, ui: &mut Ui) {
        let is_moving = self.state().is_some_and(|s| s.is_turning || s.is_tilting);
        if let (true, Some(remote)) = (is_moving, &self.remote) {
            let text = RichText::new("Stop turntable").size(16.0);
            if ui
                .add(egui::Button::new(text).min_size(egui::vec2(96.0, 34.0)))
                .clicked()
            {
                remote.stop();
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        ui.heading("Turntable");
        let status = self.remote.as_ref().map(Remote::status);
        match status {
            None => self.connect_button(ui),
            Some(Status::Connecting) => {
                ui.label("Looking for the turntable...");
                if ui.button("Cancel").clicked() {
                    self.remote = None;
                }
            }
            Some(Status::Ended(problem)) => {
                ui.label(RichText::new(problem).color(ui.visuals().warn_fg_color));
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
            self.remote = Some(Remote::connect(move || context.request_repaint()));
        }
    }

    fn connect_button(&mut self, ui: &mut Ui) {
        if ui.button("Connect").clicked() {
            self.connect_if_needed();
        }
        let help = "For Revopoint's dual-axis turntable, over Bluetooth. Close Revo Scan first. \
                    Connecting doesn't move it.";
        ui.label(RichText::new(help).weak());
    }

    fn controls(&mut self, ui: &mut Ui, state: &State) {
        ui.label(position(state));
        if let Some(problem) = &state.problem {
            ui.label(RichText::new(problem).color(ui.visuals().warn_fg_color));
        }
        ui.add_space(6.0);
        // During such a scan, only Stop makes sense.
        ui.add_enabled_ui(self.scan.is_none(), |ui| {
            ui.label("Seconds for one full turn");
            ui.add(egui::Slider::new(&mut self.turn_seconds, TurnSpeed::LIMITS).logarithmic(true));
            ui.add_enabled_ui(!state.is_turning, |ui| self.turn_buttons(ui));
            ui.add_enabled_ui(!state.is_tilting, |ui| self.tilt_buttons(ui));
        });
        ui.separator();
        if ui.button("Disconnect").clicked() {
            self.remote = None;
            // A new connection knows nothing about the old turn.
            self.scan = None;
        }
    }

    fn turn_buttons(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.strong("Turn");
        ui.horizontal(|ui| {
            let limits = 0.1..=*TurnAngle::LIMITS.end();
            ui.add(
                egui::DragValue::new(&mut self.angle)
                    .range(limits)
                    .suffix("°"),
            );
            if ui
                .button("Turn +")
                .on_hover_text("Clockwise, seen from above")
                .clicked()
            {
                self.turn(self.angle);
            }
            if ui
                .button("Turn −")
                .on_hover_text("Counter-clockwise, seen from above")
                .clicked()
            {
                self.turn(-self.angle);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Full turn").clicked() {
                self.turn(FULL_TURN);
            }
            let help = "The shorter way to where the table was when switched on";
            let button = ui.button("Back to 0°").on_hover_text(help);
            if let (true, Some(remote), Ok(speed)) = (
                button.clicked(),
                &mut self.remote,
                TurnSpeed::new(self.turn_seconds),
            ) {
                remote.turn_back(speed);
            }
        });
    }

    fn turn(&mut self, degrees: f64) {
        // The sliders only offer valid values.
        if let (Some(remote), Ok((angle, speed))) =
            (&mut self.remote, turn_values(degrees, self.turn_seconds))
        {
            remote.turn(angle, speed);
        }
    }

    fn tilt_buttons(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.strong("Tilt");
        ui.label(RichText::new("Objects can slide off a tilted plate.").weak());
        ui.add(egui::Slider::new(&mut self.tilt, TiltAngle::LIMITS).suffix("°"));
        ui.label("Tilt speed (smaller is faster)");
        ui.add(egui::Slider::new(&mut self.tilt_seconds, TiltSpeed::LIMITS));
        ui.horizontal(|ui| {
            let (tilt, level) = (
                ui.button("Tilt to this").clicked(),
                ui.button("Level").clicked(),
            );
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

fn position(state: &State) -> String {
    let turn = if state.is_turning {
        "turning".to_owned()
    } else {
        format!("{:.1}°", state.turn_angle)
    };
    format!("Connected. Turn: {turn}, tilt: {:.1}°", state.tilt_angle)
}
