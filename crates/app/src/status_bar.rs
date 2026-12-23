//! One line below the 3D view with the numbers of the scan. Warnings come
//! first, so that a narrow window can't cut them off.

use eframe::egui::{Color32, RichText, Ui};
use scanning::{FrameRate, Progress};
use solidcraft_theme::Tokens;

use crate::controller::Phase;
use crate::scan_scene::{IN_VIEW, OUT_OF_VIEW};

pub const HEIGHT: f32 = 24.0;
/// A few points outside the filter are normal.
const MANY_LEFT_OUT: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Warning,
    MarkersInView,
    Markers,
}

impl Kind {
    fn color(self, tokens: &Tokens) -> Color32 {
        match self {
            Self::Plain => tokens.text_dim,
            Self::Warning => tokens.warning,
            Self::MarkersInView => IN_VIEW,
            Self::Markers => OUT_OF_VIEW,
        }
    }
}

pub type Part = (String, Kind);

pub fn show(ui: &mut Ui, mut parts: Vec<Part>) {
    let tokens = Tokens::get();
    parts.sort_by_key(|(_, kind)| *kind != Kind::Warning);
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        for (text, kind) in parts {
            let text = RichText::new(text).size(tokens.font_small);
            ui.label(text.color(kind.color(&tokens)));
        }
    });
}

/// `found` counts all markers of the scan.
pub fn scan_parts(progress: &Progress, found: usize, phase: Phase) -> Vec<Part> {
    let mut parts = Vec::new();
    if phase == Phase::Scanning {
        let in_view = progress.markers_in_view;
        parts.push((format!("Markers in view: {in_view}"), Kind::MarkersInView));
    }
    parts.push((format!("Markers found: {found}"), Kind::Markers));
    let (tracked, frames) = (with_spaces(progress.tracked), with_spaces(progress.frames));
    let text = format!("Position known in {tracked} of {frames} frames");
    parts.push((text, Kind::Plain));
    if let (Phase::Scanning, Some(rate)) = (phase, progress.rate) {
        let FrameRate { received, used } = rate;
        let text = format!("Frames per second: {received:.0} received, {used:.0} used");
        parts.push((text, Kind::Plain));
    }
    if phase == Phase::Scanning && progress.left_out >= MANY_LEFT_OUT {
        let share = progress.left_out * 100.0;
        let text = format!("Distance filter: {share:.0}% of the object's points left out now");
        parts.push((text, Kind::Warning));
    }
    if progress.lost > 0 {
        let lost = with_spaces(progress.lost);
        parts.push((format!("{lost} frames lost during capture"), Kind::Warning));
    }
    if progress.dropped > 0 {
        let dropped = with_spaces(progress.dropped);
        parts.push((format!("{dropped} frames skipped: too slow"), Kind::Warning));
    }
    parts
}

/// Writes 1234567 as "1 234 567".
pub fn with_spaces(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(' ');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_rate_shows_only_during_a_scan_but_losses_stay() {
        let progress = Progress {
            lost: 1234,
            rate: Some(FrameRate {
                received: 88.4,
                used: 80.6,
            }),
            ..Default::default()
        };
        let has = |phase, text: &str| {
            let parts = scan_parts(&progress, 0, phase);
            parts.iter().any(|(part, _)| part == text)
        };
        let rate = "Frames per second: 88 received, 81 used";
        assert!(has(Phase::Scanning, rate) && !has(Phase::Paused, rate));
        assert!(has(Phase::Ready, "1 234 frames lost during capture"));
    }

    #[test]
    fn left_out_points_are_reported_during_a_scan() {
        let warns = |left_out, phase| {
            let progress = Progress {
                left_out,
                ..Default::default()
            };
            let parts = scan_parts(&progress, 0, phase);
            let is_about_it = |text: &str| text.contains("35% of the object");
            parts
                .iter()
                .any(|(text, kind)| is_about_it(text) && *kind == Kind::Warning)
        };
        assert!(warns(0.35, Phase::Scanning));
        assert!(!warns(0.35, Phase::Paused) && !warns(0.02, Phase::Scanning));
    }

    #[test]
    fn long_numbers_are_grouped() {
        assert_eq!(with_spaces(0), "0");
        assert_eq!(with_spaces(999), "999");
        assert_eq!(with_spaces(203_848), "203 848");
        assert_eq!(with_spaces(1_234_567), "1 234 567");
    }
}
