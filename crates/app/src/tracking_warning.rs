//! Warns when the scanner's position is unknown, because nothing is added to the
//! scan then (story U-05). Large, so that it can be read from a distance.

use eframe::egui::{Color32, FontId, Painter, Rect, Stroke, StrokeKind, pos2, vec2};
use scanning::{MIN_MARKERS, MIN_MARKERS_WHEN_LOST, Progress};

const RED: Color32 = Color32::from_rgb(190, 35, 30);
const FRAME_WIDTH: f32 = 6.0;
/// Room for the distance gauge below.
const ABOVE_BOTTOM: f32 = 96.0;
const MARGIN: f32 = 14.0;

#[derive(Debug, PartialEq, Eq)]
struct Warning {
    title: &'static str,
    advice: &'static str,
    reason: String,
}

/// `None` while the position is known.
fn warning(progress: &Progress) -> Option<Warning> {
    if !progress.is_lost() {
        return None;
    }
    let is_new = progress.tracked == 0;
    let (title, advice, needed) = if is_new {
        let advice = "Nothing is added yet. Point the scanner at the markers.";
        ("POSITION UNKNOWN", advice, MIN_MARKERS)
    } else {
        let advice = "Nothing is added. Go back to a part you already scanned.";
        ("TRACKING LOST", advice, MIN_MARKERS_WHEN_LOST)
    };
    let in_view = progress.markers_in_view;
    let reason = if in_view < needed {
        format!("Markers in view: {in_view}. At least {needed} are needed.")
    } else if is_new {
        "The markers can't be told apart. Don't place them in even rows.".to_owned()
    } else {
        "Too few of the markers in view match the ones found before.".to_owned()
    };
    Some(Warning {
        title,
        advice,
        reason,
    })
}

/// Draws a red frame around the view and the warning above the distance gauge.
pub fn draw(painter: &Painter, view: Rect, progress: &Progress) {
    let Some(warning) = warning(progress) else {
        return;
    };
    let frame = Stroke::new(FRAME_WIDTH, RED);
    painter.rect_stroke(view, 0.0, frame, StrokeKind::Inside);

    let width = view.width() - 4.0 * MARGIN;
    let lines = [
        (warning.title.to_owned(), 32.0),
        (warning.advice.to_owned(), 18.0),
        (warning.reason, 18.0),
    ]
    .map(|(text, size)| painter.layout(text, FontId::proportional(size), Color32::WHITE, width));
    let widest = lines.iter().map(|l| l.size().x).fold(0.0, f32::max);
    let height: f32 = lines.iter().map(|l| l.size().y).sum();
    let bottom = view.bottom() - ABOVE_BOTTOM;
    let panel = Rect::from_min_max(
        pos2(view.center().x - widest / 2.0, bottom - height),
        pos2(view.center().x + widest / 2.0, bottom),
    );
    painter.rect_filled(panel.expand(MARGIN), 8.0, RED);
    let mut top = panel.top();
    for line in lines {
        let size = line.size();
        let place = panel.center_top() - vec2(size.x / 2.0, 0.0);
        painter.galley(pos2(place.x, top), line, Color32::WHITE);
        top += size.y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lost(tracked: usize, markers_in_view: usize) -> Warning {
        let progress = Progress {
            unplaced: usize::MAX,
            tracked,
            markers_in_view,
            ..Default::default()
        };
        warning(&progress).unwrap()
    }

    #[test]
    fn it_only_warns_when_tracking_is_lost() {
        let progress = Progress {
            tracked: 100,
            unplaced: 1,
            ..Default::default()
        };
        assert_eq!(warning(&progress), None);
        assert_eq!(lost(100, 0).title, "TRACKING LOST");
        assert_eq!(lost(0, 0).title, "POSITION UNKNOWN");
    }

    #[test]
    fn it_says_how_many_markers_are_needed() {
        // More are needed to find the position again than to start.
        assert!(lost(0, 3).reason.contains("At least 4"));
        assert!(lost(100, 4).reason.contains("At least 5"));
        assert!(lost(0, 4).reason.contains("even rows"));
        assert!(lost(100, 5).reason.contains("match"));
    }
}
