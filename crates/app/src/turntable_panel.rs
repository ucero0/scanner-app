//! Controls for the turntable (story T-10).

use eframe::egui::{self, Ui};
use engine::{FULL_TURN, Table, TurntableCommand};
use solidcraft_ui_kit::{self as ui_kit, Button, Slider};
use turntable::{OutOfRange, State, Status, TiltAngle, TiltSpeed, TurnAngle, TurnSpeed};

use crate::commands::Command;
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
    pub fn rows(&mut self, ui: &mut Ui, table: &Table, commands: &mut Vec<Command>) {
        match table.status() {
            None => connect_button(ui, commands),
            Some(Status::Connecting) => {
                forms::note(ui, "Looking for the turntable...");
                if ui_kit::button(ui, "Cancel", Button::Normal).clicked() {
                    commands.push(TurntableCommand::CancelConnecting.into());
                }
            }
            Some(Status::Ended(problem)) => {
                forms::warning(ui, &problem);
                connect_button(ui, commands);
            }
            Some(Status::Connected(state)) => self.controls(ui, table, &state, commands),
        }
    }

    fn controls(&mut self, ui: &mut Ui, table: &Table, state: &State, commands: &mut Vec<Command>) {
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
            ui.add_enabled_ui(!state.is_turning, |ui| self.turn_rows(ui, table, commands));
            ui.add_enabled_ui(!state.is_tilting, |ui| self.tilt_rows(ui, commands));
        });
        if ui_kit::button(ui, "Disconnect", Button::Normal).clicked() {
            commands.push(TurntableCommand::Disconnect.into());
        }
    }

    fn turn_rows(&mut self, ui: &mut Ui, table: &Table, commands: &mut Vec<Command>) {
        ui_kit::section_heading(ui, "Turn");
        let seconds = Slider {
            format: |seconds| format!("{seconds:.0} s"),
            logarithmic: true,
            ..Slider::default()
        };
        let mut turn_seconds = table.turn_speed().seconds_per_turn();
        ui_kit::row(ui, "Time per Turn", |ui| {
            ui_kit::slider(ui, &mut turn_seconds, TurnSpeed::LIMITS, seconds)
        });
        match TurnSpeed::new(turn_seconds) {
            Ok(speed) if speed != table.turn_speed() => {
                commands.push(TurntableCommand::SetTurnSpeed(speed).into());
            }
            Ok(_) => {}
            Err(error) => forms::warning(ui, &error.to_string()),
        }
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
            Some(degrees) => TurnAngle::new(degrees).map(|a| Some(TurntableCommand::Turn(a))),
            None => Ok(goes_back.then_some(TurntableCommand::TurnBack)),
        };
        push(ui, result, commands);
    }

    fn tilt_rows(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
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
            let speed = TiltSpeed::new(self.tilt_seconds);
            let result = if tilt {
                let angle = TiltAngle::new(self.tilt);
                angle.and_then(|angle| Ok(Some(TurntableCommand::Tilt(angle, speed?))))
            } else if level {
                speed.map(|speed| Some(TurntableCommand::Level(speed)))
            } else {
                Ok(None)
            };
            push(ui, result, commands);
        });
    }
}

fn connect_button(ui: &mut Ui, commands: &mut Vec<Command>) {
    if ui_kit::button(ui, "Connect", Button::Primary).clicked() {
        commands.push(TurntableCommand::Connect.into());
    }
    forms::note(
        ui,
        "For Revopoint's dual-axis turntable, over Bluetooth. Close Revo Scan first. \
         Connecting doesn't move it.",
    );
}

/// The sliders only offer valid values, so it should never have to warn.
fn push(
    ui: &mut Ui,
    command: Result<Option<TurntableCommand>, OutOfRange>,
    commands: &mut Vec<Command>,
) {
    match command {
        Ok(command) => commands.extend(command.map(Command::from)),
        Err(error) => forms::warning(ui, &error.to_string()),
    }
}

fn degrees(angle: f64) -> String {
    format!("{angle:.1}°")
}
