//! The strip at the top of the 3D view with what must never be hidden: whether
//! the laser is on, how to stop, and messages.

use eframe::egui::{self, Align2, Id, Order, Rect, RichText, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::frame::Side;
use solidcraft_ui_kit::{self as ui_kit, Button, Container, SHELL_GAP, Surface, type_face};

use crate::commands::Command;
use crate::controller::Phase;

/// The room that it takes from the top with one line.
pub const ROOM: f32 = 52.0;

pub struct Strip<'a> {
    pub phase: Phase,
    pub is_laser_on: bool,
    pub is_table_moving: bool,
    pub notices: Vec<Notice<'a>>,
}

pub struct Notice<'a> {
    pub text: &'a str,
    pub is_problem: bool,
}

impl Strip<'_> {
    fn is_empty(&self) -> bool {
        self.phase == Phase::Ready
            && !self.is_laser_on
            && !self.is_table_moving
            && self.notices.is_empty()
    }

    pub fn show(&self, context: &egui::Context, view: Rect) -> Option<Command> {
        if self.is_empty() {
            return None;
        }
        let tokens = Tokens::get();
        let frame =
            Container::new(context, Surface::Panel).frame(context, tokens.panel, Side::Left);
        // Above cards, so that nothing can cover the way to stop.
        let area = egui::Area::new(Id::unique("scan strip"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .constrain(false)
            .fixed_pos(view.center_top() + vec2(0.0, SHELL_GAP));
        let shown = area.show(context, |ui| {
            frame.show(ui, |ui| {
                ui.set_max_width((view.width() * 0.5).max(320.0));
                let clicked = ui.horizontal(|ui| self.controls(ui, &tokens)).inner;
                for notice in &self.notices {
                    let color = if notice.is_problem {
                        tokens.warning
                    } else {
                        tokens.text
                    };
                    let text = RichText::new(notice.text).color(color);
                    ui.add(egui::Label::new(text).wrap());
                }
                clicked
            })
        });
        shown.inner.inner
    }

    fn controls(&self, ui: &mut egui::Ui, tokens: &Tokens) -> Option<Command> {
        let mut clicked = None;
        let mut button = |ui: &mut egui::Ui, name, kind, command| {
            if ui_kit::button(ui, name, kind).clicked() {
                clicked = Some(command);
            }
        };
        if self.phase != Phase::Ready {
            let font = type_face::semibold(tokens.font_body);
            ui.label(RichText::new(phase_name(self.phase)).font(font));
        }
        if self.is_laser_on {
            let font = type_face::bold(tokens.font_body);
            let text = RichText::new("LASER ON").font(font).color(tokens.warning);
            ui.label(text);
            // Nothing else announces the moment it goes off.
            ui.ctx().request_repaint();
        }
        match self.phase {
            Phase::Scanning => {
                button(ui, "Pause", Button::Normal, Command::Pause);
                button(ui, "Stop", Button::Primary, Command::Stop);
            }
            Phase::Paused => {
                button(ui, "Resume", Button::Normal, Command::Start);
                button(ui, "Stop", Button::Primary, Command::Stop);
            }
            Phase::Ready | Phase::Finishing => {}
        }
        if self.is_table_moving {
            let stop = Command::StopTurntable;
            button(ui, "Stop Turntable", Button::DangerOutlined, stop);
        }
        clicked
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Ready => "Ready",
        Phase::Scanning => "Scanning",
        Phase::Paused => "Paused",
        Phase::Finishing => "Finishing",
    }
}
