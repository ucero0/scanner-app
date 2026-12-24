//! The compass in the corner of the 3D view and the bar of view tools below.

use eframe::egui::{Pos2, Rect, Sense, Ui, pos2, vec2};
use nalgebra::{Vector2, Vector3};
use solidcraft_ui_kit::view_compass::{self, Compass, ViewAction, ViewAxes};
use solidcraft_ui_kit::{
    NAV_BORDER, NAV_BOTTOM, NAV_GAP, NAV_IDLE_OPACITY, NAV_PADDING, NAV_SEPARATOR,
    NavigationButton, NavigationKind, NavigationMetrics, NavigationSize, navigation_button,
    navigation_separator, navigation_surface,
};

use crate::camera::{Camera, Side};
use crate::commands::Command;
use crate::mouse::Motion;

/// From the corner of the view to the middle of the compass.
const COMPASS: f32 = 62.0;
const COMPASS_SIZE: f32 = 110.0;
/// The room that the compass takes from the top.
pub const COMPASS_ROOM: f32 = COMPASS + COMPASS_SIZE / 2.0 + 6.0;
const SIZE: NavigationSize = NavigationSize::Regular;

/// The room that the bar takes from the bottom.
pub fn bar_room() -> f32 {
    NavigationMetrics::for_size(SIZE).height() + NAV_BOTTOM
}

/// Turns the camera with the mouse and the ends of the axes.
pub fn show_compass(ui: &mut Ui, view: Rect, camera: &mut Camera) {
    let center = pos2(view.right() - COMPASS, view.top() + COMPASS);
    let area = Rect::from_center_size(center, vec2(COMPASS_SIZE, COMPASS_SIZE));
    let id = ui.scope_id().with("compass");
    let mouse = ui.interact(area, id, Sense::click_and_drag());
    let moved = mouse.drag_delta();
    if mouse.dragged() {
        camera.turn(Vector2::new(moved.x, moved.y));
    }
    let [right, up] = camera.right_and_up();
    let numbers = |v: Vector3<f32>| v.cast::<f64>().into();
    let compass = Compass {
        clip: view,
        centre: center,
        axes: ViewAxes {
            right: numbers(right),
            up: numbers(up),
            back: numbers(camera.direction()),
        },
        hover: pointer_over(ui, &mouse),
        orbiting: mouse.dragged(),
        snap_hint: false,
        home_label: "Home".to_owned(),
        turn_around_label: None,
    };
    match view_compass::show(ui, &compass) {
        Some(ViewAction::Snap { direction, .. }) => {
            camera.look_along(Vector3::from(direction).cast());
        }
        Some(ViewAction::Home) => camera.look_from(Side::Corner),
        Some(ViewAction::TurnAround) | None => {}
    }
}

/// `None` while a card or menu is over it.
fn pointer_over(ui: &Ui, mouse: &eframe::egui::Response) -> Option<Pos2> {
    let pointer = ui.input(|i| i.pointer.interact_pos())?;
    let layer = ui.ctx().layer_id_at(pointer);
    let is_free = layer.is_none_or(|layer| layer == ui.layer_id());
    (is_free && mouse.rect.contains(pointer)).then_some(pointer)
}

enum Slot {
    /// Stays chosen, for the left mouse button.
    Tool(Motion, &'static str, &'static str),
    Command(Command, &'static str, &'static str),
    /// Is on or off.
    Switch(bool, Command, &'static str, &'static str),
    Separator,
}

/// Draws the bar at the bottom. `follows_scanner` is `None` where no scan is shown.
/// Returns a clicked command.
pub fn show_bar(
    ui: &mut Ui,
    view: Rect,
    tool: &mut Option<Motion>,
    follows_scanner: Option<bool>,
) -> Option<Command> {
    let mut slots = vec![
        Slot::Tool(Motion::Orbit, "orbit", "Orbit"),
        Slot::Tool(Motion::Pan, "pan", "Pan"),
        Slot::Tool(Motion::Zoom, "zoom", "Zoom"),
        Slot::Separator,
        Slot::Command(Command::Fit, "fit", "Fit"),
        Slot::Command(Command::LookFrom(Side::Corner), "home", "Home"),
    ];
    if let Some(is_on) = follows_scanner {
        let command = Command::ToggleScannerView;
        slots.push(Slot::Switch(is_on, command, "scanner", "Follow Scanner"));
    }
    let metrics = NavigationMetrics::for_size(SIZE);
    let inset = NAV_PADDING + NAV_BORDER;
    let width = |slot: &Slot| match slot {
        Slot::Separator => NAV_SEPARATOR,
        Slot::Tool(..) | Slot::Command(..) | Slot::Switch(..) => metrics.button,
    };
    let gaps = (slots.len() - 1) as f32 * NAV_GAP;
    let length = slots.iter().map(width).sum::<f32>() + gaps + 2.0 * inset;
    let bottom = view.bottom() - NAV_BOTTOM;
    let bar = Rect::from_min_size(
        pos2(view.center().x - length / 2.0, bottom - metrics.height()),
        vec2(length, metrics.height()),
    );
    let mouse = ui.interact(bar, ui.scope_id().with("navigation bar"), Sense::click());
    let is_active = pointer_over(ui, &mouse).is_some() || tool.is_some();
    let mut clicked = None;
    ui.scope(|ui| {
        ui.set_opacity(if is_active { 1.0 } else { NAV_IDLE_OPACITY });
        navigation_surface(ui, bar, SIZE, false);
        let mut left = bar.left() + inset;
        for slot in slots {
            let size = vec2(width(&slot), metrics.button);
            let area = Rect::from_min_size(pos2(left, bar.top() + inset), size);
            left = area.right() + NAV_GAP;
            let (icon, label, kind, selected) = match &slot {
                Slot::Separator => {
                    navigation_separator(ui, area);
                    continue;
                }
                Slot::Tool(motion, icon, label) => {
                    let is_chosen = *tool == Some(*motion);
                    (icon, label, NavigationKind::Tool, is_chosen)
                }
                Slot::Switch(is_on, _, icon, label) => (icon, label, NavigationKind::Tool, *is_on),
                Slot::Command(_, icon, label) => (icon, label, NavigationKind::Action, false),
            };
            let button = NavigationButton {
                id: icon,
                label,
                icon,
                selected,
                kind,
                labels: false,
                menu: false,
            };
            let response = navigation_button(ui, area, button).on_hover_text(*label);
            if response.clicked() {
                match slot {
                    // A second click puts it away.
                    Slot::Tool(motion, ..) => *tool = (!selected).then_some(motion),
                    Slot::Command(command, ..) | Slot::Switch(_, command, ..) => {
                        clicked = Some(command)
                    }
                    Slot::Separator => {}
                }
            }
        }
    });
    clicked
}
