//! The strip at the top of the 3D view with what must never be hidden: whether
//! the laser is on, how to stop, and messages.

use std::time::Duration;

use eframe::egui::{self, Align2, Id, Margin, Order, Rect, RichText, vec2};
use engine::{Notice, Phase, ScanCommand, TurntableCommand};
use scanning::Light;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::frame::Side;
use solidcraft_ui_kit::{self as ui_kit, Button, Container, SHELL_GAP, Surface, type_face};

use crate::commands::Command;

/// The room that it takes from the top with one line.
pub const ROOM: f32 = 52.0;
const UNCONFIRMED_CHECK: Duration = Duration::from_millis(200);
const MARGIN: Margin = Margin::symmetric(10, 6);

pub struct HdProgress {
    pub text: String,
    /// The light can be on, and the table can move.
    pub is_active: bool,
}

pub struct Strip<'a> {
    pub phase: Phase,
    pub laser: Light,
    pub is_table_moving: bool,
    /// A turn in HD, which has its own light and moves the table itself.
    pub hd: Option<HdProgress>,
    pub notices: Vec<&'a Notice>,
}

impl Strip<'_> {
    fn has_controls(&self) -> bool {
        self.phase != Phase::Ready
            || self.laser != Light::Off
            || self.is_table_moving
            || self.hd.is_some()
    }

    pub fn show(&self, context: &egui::Context, view: Rect) -> Option<Command> {
        if !self.has_controls() && self.notices.is_empty() {
            return None;
        }
        let tokens = Tokens::get();
        let frame =
            Container::new(context, Surface::Panel).frame(context, tokens.panel, Side::Left);
        let frame = frame.inner_margin(MARGIN);
        // Above cards, so that nothing can cover the way to stop.
        let area = egui::Area::new(Id::unique("scan strip"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .constrain(false)
            .fixed_pos(view.center_top() + vec2(0.0, SHELL_GAP));
        let shown = area.show(context, |ui| {
            frame.show(ui, |ui| {
                ui.set_max_width((view.width() * 0.5).max(320.0));
                let clicked = if self.has_controls() {
                    ui.horizontal(|ui| self.controls(ui, &tokens)).inner
                } else {
                    None
                };
                for notice in &self.notices {
                    let color = match notice {
                        Notice::Done(_) => tokens.text,
                        Notice::Problem(_) => tokens.warning,
                    };
                    let text = RichText::new(notice.text()).color(color);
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
        if let Some(hd) = &self.hd {
            let font = type_face::semibold(tokens.font_body);
            ui.label(RichText::new(&hd.text).font(font));
            if hd.is_active {
                let font = type_face::bold(tokens.font_body);
                let text = RichText::new("LIGHT ON").font(font).color(tokens.warning);
                ui.label(text);
                button(ui, "Stop", Button::Primary, ScanCommand::Stop.into());
            }
        }
        let laser = match self.laser {
            Light::On => Some("LASER ON"),
            Light::Unconfirmed => Some("LASER OFF, NOT CONFIRMED"),
            Light::Off => None,
        };
        if let Some(laser) = laser {
            let font = type_face::bold(tokens.font_body);
            let text = RichText::new(laser).font(font).color(tokens.warning);
            ui.label(text);
            // Nothing else announces the moment it goes off. Between scans it
            // can stay unconfirmed for long, so that is checked less often.
            let next = match self.laser {
                Light::On => Duration::ZERO,
                Light::Unconfirmed | Light::Off => UNCONFIRMED_CHECK,
            };
            ui.ctx().request_repaint_after(next);
        }
        match self.phase {
            Phase::Scanning => {
                button(ui, "Pause", Button::Normal, ScanCommand::Pause.into());
                button(ui, "Stop", Button::Primary, ScanCommand::Stop.into());
            }
            Phase::Paused => {
                button(ui, "Resume", Button::Normal, Command::Start);
                button(ui, "Stop", Button::Primary, ScanCommand::Stop.into());
            }
            Phase::Ready | Phase::Finishing => {}
        }
        if self.is_table_moving {
            let stop = TurntableCommand::Stop.into();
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
