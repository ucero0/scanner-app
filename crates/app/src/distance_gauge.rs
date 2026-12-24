//! Shows how far away the object is, and by the colour of the number whether it
//! is being scanned well (story U-04).

use std::ops::RangeInclusive;

use device_api::WorkingDistance;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use scanning::{Distance, DistanceRange, Progress, Target};
use solidcraft_theme::Tokens;

/// How far the bar goes on beyond the working distance, in millimetres.
const MARGIN: f64 = 50.0;

/// From the edge to the middle of the bar.
const MIDDLE: f32 = 24.0;
const BAR_WIDTH: f32 = 10.0;
/// The bar gets shorter in a low view.
const LENGTHS: RangeInclusive<f32> = 60.0..=130.0;
/// Above the bar.
const NUMBER_ROOM: f32 = 26.0;
const RED: Color32 = Color32::from_rgb(225, 75, 65);
const GREEN: Color32 = Color32::from_rgb(60, 200, 85);
const YELLOW: Color32 = Color32::from_rgb(230, 190, 60);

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
    let length = (free.height() - NUMBER_ROOM).clamp(*LENGTHS.start(), *LENGTHS.end());
    let rect = Rect::from_min_size(
        free.min + vec2(MIDDLE - BAR_WIDTH / 2.0, NUMBER_ROOM),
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
    let text_color = Tokens::get().text;
    for limit in &limits[1..] {
        painter.text(
            pos2(rect.right() + 8.0, bar.y(*limit)),
            Align2::LEFT_CENTER,
            format!("{limit:.0}"),
            FontId::proportional(11.0),
            text_color,
        );
    }
    let kept = Rect::from_x_y_ranges(
        rect.x_range().expand(2.0),
        bar.y(range.far())..=bar.y(range.near()),
    );
    let frame = Stroke::new(1.5, text_color);
    painter.rect_stroke(kept, 2.0, frame, StrokeKind::Middle);

    if let Some(distance) = progress.distance {
        painter.text(
            pos2(rect.center().x, free.top()),
            Align2::CENTER_TOP,
            format!("{:.0}", distance.millimetres),
            FontId::proportional(16.0),
            verdict(&distance, progress.left_out, working),
        );
        needle(painter, pos2(rect.center().x, bar.y(distance.millimetres)));
    }
}

/// Green only if points of the object are added, red if nothing useful is.
fn verdict(distance: &Distance, left_out: f64, working: &WorkingDistance) -> Color32 {
    match distance.target {
        Target::UnlitObject => YELLOW,
        Target::Unknown => RED,
        Target::Object if left_out > 0.5 => RED,
        Target::Object => Zone::of(distance.millimetres, working).color(),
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
    use super::*;

    fn color(millimetres: f64, target: Target, left_out: f64) -> Color32 {
        let distance = Distance {
            millimetres,
            target,
        };
        verdict(
            &distance,
            left_out,
            &device::default_model().working_distance(),
        )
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
    fn the_number_is_green_only_while_the_object_is_scanned_well() {
        let object = |millimetres, left_out| color(millimetres, Target::Object, left_out);
        assert_eq!(object(180.0, 1.0), RED);
        assert_eq!(object(200.0, 0.0), GREEN);
        assert_eq!(object(350.2, 0.0), YELLOW);
        assert_eq!(object(250.0, 0.9), RED, "left out by the filter");
        assert_eq!(object(480.0, 0.0), RED);
        assert_eq!(color(250.0, Target::UnlitObject, 0.0), YELLOW);
        assert_eq!(color(250.0, Target::Unknown, 0.0), RED);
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
