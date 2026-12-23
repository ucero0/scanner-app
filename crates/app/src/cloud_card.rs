//! The Edit Point Cloud card, with SolidCraft's choices (story U-10).

use eframe::egui::{self, Color32, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as ui_kit, Slider};

use crate::cloud_look::{Axis, CloudLook, Coloring, DOT_SIZES, Filter, Histogram, ramp_color};
use crate::scene::Shown;
use crate::status_bar::with_spaces;

const TRACK_HEIGHT: f32 = 46.0;
/// How close to a handle the mouse must be, in points of the screen.
const REACH: f32 = 8.0;

/// The rows of the card.
pub fn rows(ui: &mut Ui, name: &str, shown: &mut Shown) {
    ui_kit::value_row(ui, "Cloud", name);
    ui_kit::row(ui, "Points", |ui| ui.label(with_spaces(shown.cloud.len())));
    let look = &mut shown.look;
    let size = Slider {
        format: |pixels| format!("{pixels:.1} px"),
        ..Slider::default()
    };
    ui_kit::row(ui, "Size", |ui| {
        ui_kit::slider(ui, &mut look.dot_pixels, DOT_SIZES, size)
    });
    let names = Coloring::ALL.map(Coloring::name);
    let current = Coloring::ALL.iter().position(|c| *c == look.coloring);
    let mut chosen = current.unwrap_or_default();
    ui_kit::row(ui, "Color By", |ui| {
        ui_kit::dropdown_with_keyboard_close(ui, "color by", &mut chosen, &names)
    });
    if Some(chosen) != current {
        look.coloring = Coloring::ALL[chosen];
        // A range on another axis means something else.
        look.range = None;
    }
    match look.coloring {
        Coloring::File if !shown.drawing.has_colors => {
            ui_kit::row(ui, "", |ui| ui.weak("This scan has no colors"));
        }
        Coloring::File => {}
        Coloring::Single => {
            ui_kit::row(ui, "Color", |ui| ui_kit::color_field(ui, &mut look.single));
        }
        Coloring::Along(axis) => {
            let mut range = look.shown_range(axis, &shown.spread);
            let is_automatic = look.range.is_none();
            if ui_kit::checkbox_row(ui, "automatic range", "Automatic Range", is_automatic) {
                look.range = is_automatic.then_some(range);
            }
            if range_track(ui, "color range", shown.spread.on(axis), &mut range, true) {
                look.range = Some(range);
            }
        }
    }
    let is_shaded = look.is_shaded;
    if ui_kit::checkbox_row(ui, "shade", "Shade the Surface", is_shaded) {
        look.is_shaded = !is_shaded;
    }
    filters(ui, shown);
}

fn filters(ui: &mut Ui, shown: &mut Shown) {
    let look: &mut CloudLook = &mut shown.look;
    let mut removed = None;
    for (i, filter) in look.filters.iter_mut().enumerate() {
        let title = format!("Filter: {}", filter.axis.name());
        let heading = ui_kit::removable_heading(ui, &title, "Remove", "Show everything again");
        if heading.clicked() {
            removed = Some(i);
        }
        let histogram = shown.spread.on(filter.axis);
        range_track(ui, filter.axis.name(), histogram, &mut filter.range, false);
    }
    if let Some(i) = removed {
        look.filters.remove(i);
    }
    let is_used = |axis: &Axis| look.filters.iter().any(|f| f.axis == *axis);
    let free: Vec<_> = Axis::ALL.into_iter().filter(|a| !is_used(a)).collect();
    if free.is_empty() {
        return;
    }
    let names: Vec<_> = std::iter::once("Choose")
        .chain(free.iter().map(|a| a.name()))
        .collect();
    let mut chosen = 0;
    ui_kit::row(ui, "Filter By", |ui| {
        ui_kit::dropdown_with_keyboard_close(ui, "filter by", &mut chosen, &names)
    });
    if let Some(axis) = chosen.checked_sub(1).and_then(|i| free.get(i)) {
        look.filters.push(Filter {
            axis: *axis,
            range: shown.spread.on(*axis).ends,
        });
    }
}

/// How many points are at each position, with a range to drag. Returns whether
/// the range changed.
fn range_track(
    ui: &mut Ui,
    id: &str,
    histogram: &Histogram,
    range: &mut [f32; 2],
    is_colored: bool,
) -> bool {
    let before = *range;
    let size = vec2(ui.available_width(), TRACK_HEIGHT);
    let (area, mouse) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = Track {
        area,
        ends: histogram.ends,
    };
    track.drag(ui, &mouse, range);
    track.draw(ui, histogram, *range, is_colored);
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            let speed = (track.ends[1] - track.ends[0]) / 500.0;
            let [low, high] = range;
            for (value, limits) in [
                (&mut *low, track.ends[0]..=before[1]),
                (&mut *high, before[0]..=track.ends[1]),
            ] {
                let field = egui::DragValue::new(value).speed(speed).range(limits);
                ui.add(
                    field
                        .clamp_existing_to_range(false)
                        .max_decimals(2)
                        .suffix(" mm"),
                );
            }
        });
    });
    *range != before
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Low,
    High,
    Both,
}

struct Track {
    area: Rect,
    ends: [f32; 2],
}

impl Track {
    fn length(&self) -> f32 {
        (self.ends[1] - self.ends[0]).max(f32::MIN_POSITIVE)
    }

    fn x(&self, position: f32) -> f32 {
        let share = ((position - self.ends[0]) / self.length()).clamp(0.0, 1.0);
        self.area.left() + share * self.area.width()
    }

    /// The part of the range at this place on the screen.
    fn part_at(&self, x: f32, range: [f32; 2]) -> Part {
        let [low, high] = range.map(|p| self.x(p));
        let (to_low, to_high) = ((x - low).abs(), (x - high).abs());
        if to_low.min(to_high) > REACH && (low..high).contains(&x) {
            Part::Both
        } else if to_low < to_high || x < low {
            Part::Low
        } else {
            Part::High
        }
    }

    fn moved(&self, part: Part, range: [f32; 2], by: f32) -> [f32; 2] {
        let by = by / self.area.width().max(1.0) * self.length();
        let [low, high] = range;
        let [first, last] = self.ends;
        match part {
            Part::Low => [(low + by).clamp(first.min(high), high), high],
            Part::High => [low, (high + by).clamp(low, last.max(low))],
            Part::Both => {
                let by = by.max(first - low).min(last - high);
                [low + by, high + by]
            }
        }
    }

    fn drag(&self, ui: &Ui, mouse: &Response, range: &mut [f32; 2]) {
        let id = mouse.id.with("part");
        if let (true, Some(start)) = (mouse.drag_started(), ui.input(|i| i.pointer.press_origin()))
        {
            // The whole move is measured from here, so that rounding can't add up.
            let part = self.part_at(start.x, *range);
            ui.data_mut(|d| d.insert_temp(id, (part, *range, start.x)));
        }
        if !mouse.dragged() {
            return;
        }
        let start: Option<(Part, [f32; 2], f32)> = ui.data(|d| d.get_temp(id));
        if let (Some((part, first, x)), Some(now)) = (start, mouse.interact_pointer_pos()) {
            *range = self.moved(part, first, now.x - x);
        }
    }

    fn draw(&self, ui: &Ui, histogram: &Histogram, range: [f32; 2], is_colored: bool) {
        let tokens = Tokens::get();
        let painter = ui.painter_at(self.area.expand(2.0));
        painter.rect_filled(self.area, tokens.radius_sm, tokens.control_fill);
        let [low, high] = range.map(|p| self.x(p));
        let bars = columns(&histogram.counts, self.area.width() as usize);
        let most = bars.iter().copied().max().unwrap_or(0).max(1) as f32;
        for (i, count) in bars.iter().enumerate() {
            let x = self.area.left() + i as f32 + 0.5;
            // The square root keeps small groups of points visible.
            let height = (*count as f32 / most).sqrt() * (self.area.height() - 4.0);
            let color = if is_colored {
                let [r, g, b] = ramp_color((x - low) / (high - low).max(1.0));
                Color32::from_rgb(r, g, b)
            } else {
                tokens.accent
            };
            let is_kept = (low..=high).contains(&x);
            let color = color.gamma_multiply(if is_kept { 1.0 } else { 0.3 });
            let bottom = self.area.bottom() - 1.0;
            let ends = [pos2(x, bottom), pos2(x, bottom - height)];
            painter.line_segment(ends, Stroke::new(1.0, color));
        }
        for x in [low, high] {
            let handle = Rect::from_center_size(
                pos2(x, self.area.center().y),
                vec2(4.0, self.area.height()),
            );
            painter.rect_filled(handle, 2.0, tokens.form_ink);
        }
    }
}

/// Joins the counts to at most this many columns.
fn columns(counts: &[u32], wanted: usize) -> Vec<u64> {
    let wanted = wanted.max(1);
    let mut columns = vec![0; wanted];
    if counts.is_empty() {
        return columns;
    }
    for (i, column) in columns.iter_mut().enumerate() {
        let start = i * counts.len() / wanted;
        let end = ((i + 1) * counts.len() / wanted).max(start + 1);
        let part = &counts[start..end];
        *column = part.iter().map(|c| u64::from(*c)).max().unwrap_or(0);
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: Track = Track {
        area: Rect {
            min: pos2(100.0, 0.0),
            max: pos2(300.0, 40.0),
        },
        ends: [0.0, 20.0],
    };

    #[test]
    fn the_nearest_handle_moves_and_the_middle_moves_both() {
        let range = [5.0, 15.0];
        assert_eq!(TRACK.x(5.0), 150.0);
        for (x, part) in [
            (110.0, Part::Low),
            (153.0, Part::Low),
            (200.0, Part::Both),
            (245.0, Part::High),
            (290.0, Part::High),
        ] {
            assert_eq!(TRACK.part_at(x, range), part, "{x}");
        }
    }

    #[test]
    fn a_range_stays_in_order_and_on_the_track() {
        let range = [5.0, 15.0];
        assert_eq!(TRACK.moved(Part::Low, range, 20.0), [7.0, 15.0]);
        assert_eq!(TRACK.moved(Part::Low, range, 900.0), [15.0, 15.0]);
        assert_eq!(TRACK.moved(Part::Low, range, -900.0), [0.0, 15.0]);
        assert_eq!(TRACK.moved(Part::High, range, 900.0), [5.0, 20.0]);
        assert_eq!(TRACK.moved(Part::Both, range, 900.0), [10.0, 20.0]);
        assert_eq!(TRACK.moved(Part::Both, range, -900.0), [0.0, 10.0]);
    }

    #[test]
    fn columns_show_the_highest_count() {
        assert_eq!(columns(&[1, 5, 2, 3], 2), [5, 3]);
        assert_eq!(columns(&[4, 6], 4), [4, 4, 6, 6]);
        assert_eq!(columns(&[], 3), [0, 0, 0]);
    }
}
