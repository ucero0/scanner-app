//! Controls for the turntable (story T-10).

use eframe::egui::{self, Ui};
use engine::{FULL_TURN, Table};
use solidcraft_ui_kit::{self as ui_kit, Button, Slider};
use turntable::{OutOfRange, State, Status, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};

use crate::forms;

pub struct TurntablePanel {
    tilt_seconds: f64,
    /// For the turn buttons, in degrees.
    angle: f64,
    tilt: f64,
}

impl TurntablePanel {
    pub fn new() -> Self {
        Self {
            // Gentle, because objects can slide.
            tilt_seconds: *TiltSpeed::LIMITS.end(),
            angle: 90.0,
            tilt: 0.0,
        }
    }

    /// The rows of the card.
    pub fn rows(&mut self, ui: &mut Ui, table: &mut Table) {
        match table.status() {
            None => connect_button(ui, table),
            Some(Status::Connecting) => {
                forms::note(ui, "Looking for the turntable...");
                if ui_kit::button(ui, "Cancel", Button::Normal).clicked() {
                    table.cancel_connecting();
                }
            }
            Some(Status::Ended(problem)) => {
                forms::warning(ui, &problem);
                connect_button(ui, table);
            }
            Some(Status::Connected(state)) => self.controls(ui, table, &state),
        }
    }

    fn controls(&mut self, ui: &mut Ui, table: &mut Table, state: &State) {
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
        ui.add_enabled_ui(!table.is_scanning(), |ui| {
            ui.add_enabled_ui(!state.is_turning, |ui| self.turn_rows(ui, table));
            ui.add_enabled_ui(!state.is_tilting, |ui| self.tilt_rows(ui, table));
        });
        if ui_kit::button(ui, "Disconnect", Button::Normal).clicked() {
            table.disconnect();
        }
    }

    fn turn_rows(&mut self, ui: &mut Ui, table: &mut Table) {
        ui_kit::section_heading(ui, "Turn");
        let seconds = Slider {
            format: |seconds| format!("{seconds:.0} s"),
            logarithmic: true,
            ..Slider::default()
        };
        let mut turn_seconds = table.turn_seconds();
        ui_kit::row(ui, "Time per Turn", |ui| {
            ui_kit::slider(ui, &mut turn_seconds, TurnSpeed::LIMITS, seconds)
        });
        table.set_turn_seconds(turn_seconds);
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
        let result = match turn {
            Some(degrees) => table.turn(degrees),
            None if goes_back => table.turn_back(),
            None => Ok(()),
        };
        show_problem(ui, result);
    }

    fn tilt_rows(&mut self, ui: &mut Ui, table: &Table) {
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
            let result = if tilt {
                table.tilt(self.tilt, self.tilt_seconds)
            } else if level {
                table.level(self.tilt_seconds)
            } else {
                Ok(())
            };
            show_problem(ui, result);
        });
    }
}

fn connect_button(ui: &mut Ui, table: &mut Table) {
    if ui_kit::button(ui, "Connect", Button::Primary).clicked() {
        table.connect_if_needed();
    }
    forms::note(
        ui,
        "For Revopoint's dual-axis turntable, over Bluetooth. Close Revo Scan first. \
         Connecting doesn't move it.",
    );
}

/// The sliders only offer valid values, so it should never have to.
fn show_problem(ui: &mut Ui, result: Result<(), OutOfRange>) {
    if let Err(error) = result {
        forms::warning(ui, &error.to_string());
    }
}

fn degrees(angle: f64) -> String {
    format!("{angle:.1}°")
}
