//! Small signs that the kit asks its host to draw. The ends of the compass
//! follow SolidCraft's `crates/look/src/compass.rs`, and the window buttons its
//! `glyphs.rs` (MIT or Apache 2.0, see vendor/README.md).

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::icons::glyphs::{self, Glyphs};
use solidcraft_ui_kit::type_face;
use solidcraft_ui_kit::window_chrome::Caption;

/// The clickable area around an end of the compass.
const AXIS_REACH: f32 = 15.0;

static GLYPHS: Glyphs = Glyphs {
    caption,
    cross,
    breadcrumb,
    axis_tip,
    axis_radius: AXIS_REACH,
    // Parts of the kit that this app doesn't show.
    transport: |_, _, _, _| {},
    badge: |_, _, _, _| {},
    pin: |_, _, _, _| {},
    pointer: |_, _| {},
    brand_mark: |_, _, _, _| {},
};

pub fn install() {
    glyphs::install(&GLYPHS);
}

fn caption(ui: &Ui, button: Caption, is_maximized: bool, center: Pos2, stroke: Stroke) {
    let painter = ui.painter();
    let area = Rect::from_center_size(center, vec2(10.0, 10.0));
    match button {
        Caption::Minimize => {
            painter.line_segment([area.left_center(), area.right_center()], stroke);
        }
        Caption::Maximize if is_maximized => {
            let front = Rect::from_min_max(area.min + vec2(0.0, 2.0), area.max - vec2(2.0, 0.0));
            painter.rect_stroke(front, 0.0, stroke, StrokeKind::Middle);
            let behind = vec![
                area.min + vec2(2.0, 2.0),
                area.min + vec2(2.0, 0.0),
                area.right_top(),
                area.max - vec2(0.0, 2.0),
                area.max - vec2(2.0, 2.0),
            ];
            painter.line(behind, stroke);
        }
        Caption::Maximize => {
            painter.rect_stroke(area, 0.0, stroke, StrokeKind::Middle);
        }
        Caption::Close => cross(painter, area, stroke),
    }
}

fn cross(painter: &Painter, area: Rect, stroke: Stroke) {
    painter.line_segment([area.left_top(), area.right_bottom()], stroke);
    painter.line_segment([area.right_top(), area.left_bottom()], stroke);
}

fn breadcrumb(painter: &Painter, center: Pos2, color: Color32) {
    let corner = |x, y| center + vec2(x, y);
    let points = vec![corner(-1.5, -3.0), corner(1.5, 0.0), corner(-1.5, 3.0)];
    painter.add(Shape::line(points, Stroke::new(1.0, color)));
}

/// One end of an axis: a disc with its letter, or a ring for the negative end.
#[expect(clippy::too_many_arguments, reason = "given by the kit")]
fn axis_tip(
    painter: &Painter,
    center: Pos2,
    name: &str,
    direction: [f64; 3],
    tip: Pos2,
    depth: f64,
    is_hovered: bool,
    tokens: Tokens,
    scale: f32,
) {
    let color = match direction {
        [x, _, _] if x != 0.0 => tokens.axis_x,
        [_, y, _] if y != 0.0 => tokens.axis_y,
        _ => tokens.axis_z,
    };
    let is_positive = !name.starts_with('-');
    let is_dim = !is_positive || depth < -0.01;
    let ink = if is_dim {
        color.gamma_multiply(0.55)
    } else {
        color
    };
    let width = 3.6 * scale;
    let radius = if is_positive { 11.0 } else { 4.8 } * scale;
    let ring = 1.2 * scale;
    let outer = if is_positive { radius } else { radius + ring };
    let end = tip - (tip - center).normalized() * outer;
    painter.line_segment([center, end], Stroke::new(width, ink));
    painter.circle_filled(center, width / 2.0, ink);
    if is_hovered {
        painter.circle_filled(tip, outer, tokens.on_accent);
    }
    if !is_positive {
        let color = if is_hovered { color } else { ink };
        painter.circle_stroke(tip, radius, Stroke::new(2.0 * ring, color));
        return;
    }
    if !is_hovered {
        painter.circle_filled(tip, radius, color);
    }
    let letter = if is_hovered { color } else { tokens.on_accent };
    let font = type_face::bold(tokens.font_compass * scale);
    let text = painter.layout_no_wrap(name.to_uppercase(), font, letter);
    let corner = tip - text.size() / 2.0;
    painter.galley(pos2(corner.x, corner.y), text, letter);
}
