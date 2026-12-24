//! Tells whether the object is being scanned, and whether the scanner is too
//! close to it or too far away (story U-04).

use device_api::WorkingDistance;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use scanning::{DistanceRange, Progress, Target};

/// How far the bar goes on beyond the working distance, in millimetres.
const MARGIN: f64 = 50.0;

const BAR: [f32; 2] = [400.0, 12.0];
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

/// Draws the gauge at the bottom of the view. `range` is what the filter keeps.
pub fn draw(
    painter: &Painter,
    view: Rect,
    progress: &Progress,
    range: &DistanceRange,
    working: &WorkingDistance,
) {
    let rect = Rect::from_center_size(
        pos2(view.center().x, view.bottom() - 34.0),
        vec2(BAR[0].min(view.width() - 60.0), BAR[1]),
    );
    let (nearest, farthest) = (*working.range.start(), *working.range.end());
    let bar = Bar {
        rect,
        ends: [nearest - MARGIN, farthest + MARGIN],
    };
    let panel = Rect::from_min_max(rect.min - vec2(18.0, 38.0), rect.max + vec2(18.0, 24.0));
    painter.rect_filled(panel, 8.0, BACKGROUND);

    let limits = [bar.ends[0], nearest, working.precise_to, farthest];
    let ends = limits.iter().skip(1).chain([&bar.ends[1]]);
    for (&start, &end) in limits.iter().zip(ends) {
        let zone = Zone::of((start + end) / 2.0, working);
        let part = Rect::from_x_y_ranges(bar.x(start)..=bar.x(end), rect.y_range());
        painter.rect_filled(part, 0.0, zone.color().gamma_multiply(0.55));
    }
    let small = FontId::proportional(12.0);
    for limit in &limits[1..] {
        let place = pos2(bar.x(*limit), rect.bottom() + 4.0);
        let text = format!("{limit:.0}");
        painter.text(
            place,
            Align2::CENTER_TOP,
            text,
            small.clone(),
            Color32::LIGHT_GRAY,
        );
    }
    let kept = Rect::from_x_y_ranges(
        bar.x(range.near())..=bar.x(range.far()),
        rect.y_range().expand(3.0),
    );
    let frame = Stroke::new(1.5, Color32::WHITE);
    painter.rect_stroke(kept, 2.0, frame, StrokeKind::Middle);

    let (text, color) = verdict(progress, working);
    let place = pos2(rect.center().x, rect.top() - 9.0);
    painter.text(
        place,
        Align2::CENTER_BOTTOM,
        text,
        FontId::proportional(18.0),
        color,
    );
    if let Some(distance) = progress.distance {
        let tip = pos2(bar.x(distance.millimetres), rect.center().y);
        needle(painter, tip);
    }
}

/// One line that says whether the object is being scanned well.
fn verdict(progress: &Progress, working: &WorkingDistance) -> (String, Color32) {
    let Some(distance) = progress.distance else {
        let text = if progress.is_lost() {
            "Not scanning: the position is unknown"
        } else {
            "Point the laser at the object"
        };
        return (text.to_owned(), YELLOW);
    };
    let zone = Zone::of(distance.millimetres, working);
    let far = format!("{:.0} mm", distance.millimetres);
    let warning = match zone {
        Zone::TooClose => Some("Too close"),
        Zone::TooFar => Some("Too far"),
        Zone::Good | Zone::LessPrecise => None,
    };
    match (distance.target, warning) {
        (Target::Object, Some(warning)) => (format!("{warning}: object at {far}"), RED),
        (Target::Object, None) if progress.left_out > 0.5 => {
            let text = format!("Object at {far}: left out by your filter");
            (text, RED)
        }
        (Target::Object, None) => {
            let quality = if zone == Zone::Good {
                "good distance"
            } else {
                "less precise"
            };
            let text = format!("Scanning the object: {far}, {quality}");
            (text, zone.color())
        }
        (Target::UnlitObject, _) => {
            let text = format!("The laser is not on the object (about {far} away)");
            (text, YELLOW)
        }
        (Target::Unknown, _) => {
            let warning = warning.unwrap_or("Not scanning");
            let text = format!("{warning}: laser at {far}, position unknown");
            (text, RED)
        }
    }
}

struct Bar {
    rect: Rect,
    /// The distances at its ends, in millimetres.
    ends: [f64; 2],
}

impl Bar {
    /// Distances beyond the ends are shown at the ends.
    fn x(&self, millimetres: f64) -> f32 {
        let [first, last] = self.ends;
        let share = (millimetres.clamp(first, last) - first) / (last - first);
        self.rect.left() + self.rect.width() * share as f32
    }
}

fn needle(painter: &Painter, center: Pos2) {
    let shape = Rect::from_center_size(center, vec2(5.0, BAR[1] + 12.0));
    painter.rect_filled(shape, 2.0, Color32::WHITE);
    let edge = Stroke::new(1.0, Color32::BLACK);
    painter.rect_stroke(shape, 2.0, edge, StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use scanning::{Distance, DistanceRange};

    use super::*;

    fn text(distance: Option<(f64, Target)>, left_out: f64, is_lost: bool) -> String {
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
        assert_eq!(object(180.0, 1.0), "Too close: object at 180 mm");
        assert_eq!(
            object(200.0, 0.0),
            "Scanning the object: 200 mm, good distance"
        );
        assert_eq!(
            object(350.2, 0.0),
            "Scanning the object: 350 mm, less precise"
        );
        assert_eq!(
            object(350.0, 0.9),
            "Object at 350 mm: left out by your filter"
        );
        assert_eq!(object(480.0, 1.0), "Too far: object at 480 mm");
    }

    #[test]
    fn it_says_what_is_wrong_when_the_object_is_not_scanned() {
        assert_eq!(text(None, 0.0, false), "Point the laser at the object");
        assert!(text(None, 0.0, true).starts_with("Not scanning"));
        let unlit = text(Some((250.0, Target::UnlitObject)), 0.0, false);
        assert_eq!(unlit, "The laser is not on the object (about 250 mm away)");
        let unknown = |mm| text(Some((mm, Target::Unknown)), 0.0, true);
        assert_eq!(
            unknown(170.0),
            "Too close: laser at 170 mm, position unknown"
        );
        assert!(unknown(250.0).starts_with("Not scanning"));
    }

    #[test]
    fn the_needle_stays_on_the_bar() {
        let bar = Bar {
            rect: Rect::from_min_size(pos2(100.0, 0.0), vec2(300.0, 10.0)),
            ends: [150.0, 450.0],
        };
        assert_eq!(bar.x(300.0), 250.0);
        assert_eq!((bar.x(0.0), bar.x(9999.0)), (100.0, 400.0));
    }
}
