//! The bar at the top of the window. It replaces the one of Windows.

use eframe::egui::{Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::window_chrome::TitleBar;
use solidcraft_ui_kit::{app_bar, icons, type_face};

use crate::commands::{Card, Command};

pub const HEIGHT: f32 = 34.0;
const MARGIN: f32 = 10.0;
const ICON: f32 = 18.0;
const BUTTON: f32 = 26.0;
const GAP: f32 = 8.0;

/// `document` is what is open, and `update` the text of the button for a new version.
pub fn show(
    ui: &mut Ui,
    bar: Rect,
    document: &str,
    can_save: bool,
    update: Option<&str>,
) -> Option<Command> {
    let tokens = Tokens::get();
    ui.painter().rect_filled(bar, 0.0, tokens.app_bar);
    let window = TitleBar {
        traffic_lights: false,
        caption_buttons: true,
        hide_caption_buttons: false,
    };
    let mut command = None;
    let action = window.show(ui, bar, |ui, area| {
        let middle = area.center().y;
        let square = |left: f32, size: f32| {
            Rect::from_min_size(pos2(left, middle - size / 2.0), vec2(size, size))
        };
        let ink = tokens.app_bar_text;
        let painter = ui.painter().clone();
        let mut x = area.left() + MARGIN;
        icons::paint_ink(&painter, square(x, ICON), "scanner", ink);
        x += ICON + GAP;
        let name = painter.text(
            pos2(x, middle),
            Align2::LEFT_CENTER,
            "Scanner",
            type_face::semibold(tokens.font_body),
            ink,
        );
        x = name.right() + GAP;
        ui.add_enabled_ui(can_save, |ui| {
            if button(
                ui,
                square(x, BUTTON),
                "save",
                "Save the new scan and add it to the part",
            ) {
                command = Some(Command::Save);
            }
        });
        x += BUTTON + GAP;
        let settings = square(area.right() - BUTTON - GAP, BUTTON);
        if button(ui, settings, "settings", "Preferences") {
            command = Some(Command::Toggle(Card::Preferences));
        }
        let mut end = settings.left();
        if let Some(label) = update {
            let size = vec2(
                app_bar::chip_width(ui.ctx(), Some(label)),
                app_bar::PILL_HEIGHT,
            );
            let place = Rect::from_min_size(pos2(end - GAP - size.x, middle - size.y / 2.0), size);
            if update_button(ui, place, label) {
                command = Some(Command::Toggle(Card::Update));
            }
            end = place.left() - GAP;
        }
        let room = Rect::from_min_max(pos2(x, area.top()), pos2(end, area.bottom()));
        document_tab(ui, room, document, &tokens);
    });
    if let Some(action) = action {
        action.send(ui.ctx());
    }
    command
}

/// The bar is dark in both themes, so its icons can't have the usual colours.
fn button(ui: &mut Ui, area: Rect, icon: &str, label: &str) -> bool {
    let tokens = Tokens::get();
    let response = ui.interact(area, ui.scope_id().with(icon), Sense::click());
    if response.hovered() {
        let painter = ui.painter();
        painter.rect_filled(area, tokens.radius_sm, tokens.app_bar_hover_button);
    }
    let is_enabled = ui.is_enabled();
    let ink = tokens.app_bar_text;
    let ink = ink.gamma_multiply(if is_enabled { 1.0 } else { 0.4 });
    let place = Rect::from_center_size(area.center(), vec2(ICON, ICON));
    icons::paint_ink(ui.painter(), place, icon, ink);
    response.on_hover_text(label).clicked()
}

fn update_button(ui: &mut Ui, area: Rect, label: &str) -> bool {
    let tokens = Tokens::get();
    let response = ui.interact(area, ui.scope_id().with("update"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let lift = if response.hovered() { 1.0 } else { 0.0 };
    let (fill, ink) = (tokens.accent, tokens.on_accent);
    app_bar::paint_chip_with_ink(ui, area, fill, ink, "update", Some(label), lift, 0.0);
    response
        .on_hover_text("A new version of this app")
        .clicked()
}

fn document_tab(ui: &Ui, room: Rect, document: &str, tokens: &Tokens) {
    let painter = ui.painter().with_clip_rect(room);
    let font = FontId::proportional(tokens.font_body);
    let text = painter.layout_no_wrap(document.to_owned(), font, tokens.app_bar_text);
    let size = vec2(text.size().x + 24.0, BUTTON);
    let tab = Rect::from_min_size(pos2(room.left(), room.center().y - BUTTON / 2.0), size);
    painter.rect_filled(tab, 6.0, tokens.app_bar_tab_active);
    painter.galley(tab.center() - text.size() / 2.0, text, tokens.app_bar_text);
}
