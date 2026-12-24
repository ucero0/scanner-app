//! Tells whether the object is being scanned, and whether the scanner is too
//! close to it or too far away (story U-04).

use std::ops::RangeInclusive;

use device_api::WorkingDistance;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2,
};
use scanning::{DistanceRange, Progress, Target};

/// How far the bar goes on beyond the working distance, in millimetres.
const MARGIN: f64 = 50.0;

const WIDTH: f32 = 96.0;
const BAR_WIDTH: f32 = 10.0;
/// The bar gets shorter in a low view.
const LENGTHS: RangeInclusive<f32> = 60.0..=130.0;
/// Above the bar.
const NUMBER_ROOM: f32 = 34.0;
/// Below the bar, for three lines.
const MESSAGE_ROOM: f32 = 58.0;
const RED: Color32 = Color32::from_rgb(225, 75, 65);
const GREEN: Color32 = Color32::from_rgb(60, 200, 85);
const YELLOW: Color32 = Color32::from_rgb(230, 190, 60);
const BACKGROUND: Color32 = Color32::from_black_alpha(170);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zone {
    TooClose,
    Good,
    LessPrecise,
    TooFar,
}

impl Zone {
    fn of(millimetres: f64, working: &WorkingDistance) -> Self {
        if millimetres < *working.range.start() {
            Self::TooClose
        } else if millimetres <= working.precise_to {
            Self::Good
        } else if millimetres <= *working.range.end() {
            Self::LessPrecise
        } else {
            Self::TooFar
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::TooClose | Self::TooFar => RED,
            Self::Good => GREEN,
            Self::LessPrecise => YELLOW,
        }
    }
}

/// Draws the gauge at the upper left of the free area, with near below and far
/// above. `range` is what the filter keeps.
pub fn draw(
    painter: &Painter,
    free: Rect,
    progress: &Progress,
    range: &DistanceRange,
    working: &WorkingDistance,
) {
    let around = NUMBER_ROOM + MESSAGE_ROOM;
    let length = (free.height() - around).clamp(*LENGTHS.start(), *LENGTHS.end());
    let panel = Rect::from_min_size(free.min, vec2(WIDTH, around + length));
    painter.rect_filled(panel, 8.0, BACKGROUND);
    let rect = Rect::from_center_size(
        // The numbers of the limits are on its right.
        pos2(
            panel.center().x - 12.0,
            panel.top() + NUMBER_ROOM + length / 2.0,
        ),
        vec2(BAR_WIDTH, length),
    );
    let (nearest, farthest) = (*working.range.start(), *working.range.end());
    let bar = Bar {
        rect,
        ends: [nearest - MARGIN, farthest + MARGIN],
    };

    let limits = [bar.ends[0], nearest, working.precise_to, farthest];
    let ends = limits.iter().skip(1).chain([&bar.ends[1]]);
    for (&start, &end) in limits.iter().zip(ends) {
        let zone = Zone::of((start + end) / 2.0, working);
        let part = Rect::from_x_y_ranges(rect.x_range(), bar.y(end)..=bar.y(start));
        painter.rect_filled(part, 0.0, zone.color().gamma_multiply(0.55));
    }
    for limit in &limits[1..] {
        painter.text(
            pos2(rect.right() + 8.0, bar.y(*limit)),
            Align2::LEFT_CENTER,
            format!("{limit:.0}"),
            FontId::proportional(11.0),
            Color32::LIGHT_GRAY,
        );
    }
    let kept = Rect::from_x_y_ranges(
        rect.x_range().expand(2.0),
        bar.y(range.far())..=bar.y(range.near()),
    );
    let frame = Stroke::new(1.5, Color32::WHITE);
    painter.rect_stroke(kept, 2.0, frame, StrokeKind::Middle);

    let (message, color) = verdict(progress, working);
    if let Some(distance) = progress.distance {
        painter.text(
            pos2(panel.center().x, panel.top() + 7.0),
            Align2::CENTER_TOP,
            format!("{:.0} mm", distance.millimetres),
            FontId::proportional(16.0),
            color,
        );
        needle(painter, pos2(rect.center().x, bar.y(distance.millimetres)));
    }
    let mut text = LayoutJob::simple(
        message.to_owned(),
        FontId::proportional(12.0),
        color,
        WIDTH - 12.0,
    );
    text.halign = Align::Center;
    let place = pos2(panel.center().x, rect.bottom() + 8.0);
    painter.galley(place, painter.layout_job(text), color);
}

/// A few words that say whether the object is being scanned well.
fn verdict(progress: &Progress, working: &WorkingDistance) -> (&'static str, Color32) {
    let Some(distance) = progress.distance else {
        let text = if progress.is_lost() {
            "Not scanning: position unknown"
        } else {
            "Point the laser at the object"
        };
        return (text, YELLOW);
    };
    let zone = Zone::of(distance.millimetres, working);
    match (distance.target, zone) {
        (Target::UnlitObject, _) => ("The laser is not on the object", YELLOW),
        (Target::Unknown, Zone::TooClose) => ("Too close, position unknown", RED),
        (Target::Unknown, Zone::TooFar) => ("Too far, position unknown", RED),
        (Target::Unknown, _) => ("Not scanning: position unknown", RED),
        (Target::Object, Zone::TooClose) => ("Too close", RED),
        (Target::Object, Zone::TooFar) => ("Too far", RED),
        (Target::Object, _) if progress.left_out > 0.5 => ("Left out by your filter", RED),
        (Target::Object, Zone::Good) => ("Good distance", GREEN),
        (Target::Object, Zone::LessPrecise) => ("Less precise", YELLOW),
    }
}

struct Bar {
    rect: Rect,
    /// The distances at its ends, in millimetres.
    ends: [f64; 2],
}

impl Bar {
    /// Distances beyond the ends are shown at the ends.
    fn y(&self, millimetres: f64) -> f32 {
        let [first, last] = self.ends;
        let share = (millimetres.clamp(first, last) - first) / (last - first);
        self.rect.bottom() - self.rect.height() * share as f32
    }
}

fn needle(painter: &Painter, center: Pos2) {
    let shape = Rect::from_center_size(center, vec2(BAR_WIDTH + 10.0, 4.0));
    painter.rect_filled(shape, 2.0, Color32::WHITE);
    let edge = Stroke::new(1.0, Color32::BLACK);
    painter.rect_stroke(shape, 2.0, edge, StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use scanning::{Distance, DistanceRange};

    use super::*;

    fn text(distance: Option<(f64, Target)>, left_out: f64, is_lost: bool) -> &'static str {
        let distance = distance.map(|(millimetres, target)| Distance {
            millimetres,
            target,
        });
        let progress = Progress {
            distance,
            left_out,
            unplaced: if is_lost { usize::MAX } else { 0 },
            ..Default::default()
        };
        verdict(&progress, &device::default_model().working_distance()).0
    }

    #[test]
    fn every_scanner_can_use_its_whole_working_distance() {
        for model in device::MODELS {
            let range = DistanceRange::working(*model);
            let working = model.working_distance().range;
            assert_eq!(range.near()..=range.far(), working, "{}", model.name());
        }
    }

    #[test]
    fn the_object_decides_what_the_user_reads() {
        let object = |millimetres, left_out| {
            let distance = Some((millimetres, Target::Object));
            text(distance, left_out, false)
        };
        assert_eq!(object(180.0, 1.0), "Too close");
        assert_eq!(object(200.0, 0.0), "Good distance");
        assert_eq!(object(350.2, 0.0), "Less precise");
        assert_eq!(object(350.0, 0.9), "Left out by your filter");
        assert_eq!(object(480.0, 1.0), "Too far");
    }

    #[test]
    fn it_says_what_is_wrong_when_the_object_is_not_scanned() {
        assert_eq!(text(None, 0.0, false), "Point the laser at the object");
        assert!(text(None, 0.0, true).starts_with("Not scanning"));
        let unlit = text(Some((250.0, Target::UnlitObject)), 0.0, false);
        assert_eq!(unlit, "The laser is not on the object");
        let unknown = |mm| text(Some((mm, Target::Unknown)), 0.0, true);
        assert_eq!(unknown(170.0), "Too close, position unknown");
        assert_eq!(unknown(470.0), "Too far, position unknown");
        assert!(unknown(250.0).starts_with("Not scanning"));
    }

    #[test]
    fn the_needle_stays_on_the_bar_with_far_above() {
        let bar = Bar {
            rect: Rect::from_min_size(pos2(0.0, 100.0), vec2(10.0, 300.0)),
            ends: [150.0, 450.0],
        };
        assert_eq!(bar.y(300.0), 250.0);
        assert_eq!((bar.y(0.0), bar.y(9999.0)), (400.0, 100.0));
    }
}
