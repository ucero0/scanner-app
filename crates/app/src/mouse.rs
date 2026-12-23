//! How the mouse moves the view, with SolidCraft's presets (story U-11).

use eframe::egui::{self, Modifiers, PointerButton, Ui};
use nalgebra::Vector2;
use serde::{Deserialize, Serialize};

use crate::camera::Camera;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Orbit,
    Pan,
    Zoom,
}

/// Named after the program that uses the mouse this way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Fusion,
    SolidWorks,
    Onshape,
    Blender,
}

impl Preset {
    pub const ALL: [Self; 4] = [Self::Fusion, Self::SolidWorks, Self::Onshape, Self::Blender];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fusion => "Fusion (Middle pan, Shift orbit)",
            Self::SolidWorks => "SolidWorks (Middle orbit, Shift zoom)",
            Self::Onshape => "Onshape (Right-drag orbit)",
            Self::Blender => "Blender (Middle orbit, Shift pan)",
        }
    }

    /// `tool` is the chosen button of the navigation bar, for the left button.
    fn motion(
        self,
        button: PointerButton,
        keys: Modifiers,
        tool: Option<Motion>,
    ) -> Option<Motion> {
        match (self, button) {
            (_, PointerButton::Primary) if keys.ctrl => Some(Motion::Orbit),
            (_, PointerButton::Primary) => tool,
            (Self::Fusion, PointerButton::Middle) if keys.shift => Some(Motion::Orbit),
            (Self::Fusion, PointerButton::Middle) => Some(Motion::Pan),
            (Self::Fusion, PointerButton::Secondary) => Some(Motion::Orbit),
            (Self::SolidWorks, PointerButton::Middle) if keys.shift => Some(Motion::Zoom),
            (Self::SolidWorks, PointerButton::Middle) if keys.ctrl => Some(Motion::Pan),
            (Self::SolidWorks, PointerButton::Middle) => Some(Motion::Orbit),
            (Self::Onshape, PointerButton::Secondary) if keys.ctrl => Some(Motion::Pan),
            (Self::Onshape, PointerButton::Secondary) => Some(Motion::Orbit),
            (Self::Onshape, PointerButton::Middle) => Some(Motion::Pan),
            (Self::Blender, PointerButton::Middle) if keys.shift => Some(Motion::Pan),
            (Self::Blender, PointerButton::Middle) if keys.ctrl => Some(Motion::Zoom),
            (Self::Blender, PointerButton::Middle) => Some(Motion::Orbit),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mouse {
    pub preset: Preset,
    pub tool: Option<Motion>,
}

impl Mouse {
    /// Turns, moves and zooms. The wheel zooms at the pointer.
    pub fn move_camera(self, camera: &mut Camera, ui: &Ui, view: &egui::Response) {
        let moved = view.drag_delta();
        let moved = Vector2::new(moved.x, moved.y);
        let keys = ui.input(|i| i.modifiers);
        let buttons = [
            PointerButton::Primary,
            PointerButton::Middle,
            PointerButton::Secondary,
        ];
        let button = buttons.into_iter().find(|b| view.dragged_by(*b));
        match button.and_then(|b| self.preset.motion(b, keys, self.tool)) {
            Some(Motion::Orbit) => camera.turn(moved),
            Some(Motion::Pan) => camera.shift(moved, view.rect.height()),
            Some(Motion::Zoom) => camera.zoom(-moved.y),
            None => {}
        }
        if let Some(pointer) = view.hover_pos() {
            let from_center = pointer - view.rect.center();
            let from_center = Vector2::new(from_center.x, from_center.y);
            let scroll = ui.input(|i| i.smooth_scroll_delta().y);
            camera.zoom_at(scroll, from_center, view.rect.height());
        }
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::Point3;

    use super::*;

    const CENTER: Point3<f32> = Point3::new(1.0, 2.0, 3.0);
    const MIDDLE: egui::Pos2 = egui::pos2(400.0, 300.0);

    /// Runs the mouse events, one per picture, on a view of 800 x 600.
    fn camera_after(mouse: Mouse, keys: Modifiers, events: Vec<egui::Event>) -> Camera {
        let context = egui::Context::default();
        let mut camera = Camera::around(CENTER, 30.0);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        // Later pictures without events let smooth scrolling finish.
        let keys = std::iter::once(egui::Event::ModifiersChanged(keys));
        let pictures = keys.chain(events).map(|e| vec![e]);
        for events in pictures.chain(std::iter::repeat_n(Vec::new(), 60)) {
            let input = egui::RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let id = ui.scope_id().with("view");
                let view = ui.interact(area, id, egui::Sense::click_and_drag());
                mouse.move_camera(&mut camera, ui, &view);
            });
            // Nothing is drawn here, so the font images have nowhere to go.
            output.textures_delta.clear();
        }
        camera
    }

    fn drag(button: PointerButton, modifiers: Modifiers) -> Vec<egui::Event> {
        let press = |x, y, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button,
            pressed,
            modifiers,
        };
        let mut events = vec![egui::Event::PointerMoved(MIDDLE), press(400.0, 300.0, true)];
        let steps = (1..=10).map(|i| i as f32);
        events.extend(
            steps.map(|i| egui::Event::PointerMoved(egui::pos2(400.0 - 10.0 * i, 300.0 + 6.0 * i))),
        );
        events.push(press(300.0, 360.0, false));
        // Moving on without a button changes nothing.
        events.push(egui::Event::PointerMoved(egui::pos2(700.0, 100.0)));
        events
    }

    fn dragged(mouse: Mouse, button: PointerButton, keys: Modifiers) -> Camera {
        camera_after(mouse, keys, drag(button, keys))
    }

    /// Where a point is on a view of 800 x 600.
    fn place(camera: &Camera, point: Point3<f32>) -> egui::Pos2 {
        let p = camera.matrix(800.0 / 600.0) * point.to_homogeneous();
        egui::pos2((p.x / p.w + 1.0) * 400.0, (1.0 - p.y / p.w) * 300.0)
    }

    fn with(preset: Preset) -> Mouse {
        Mouse { preset, tool: None }
    }

    #[test]
    fn panning_keeps_the_object_under_the_mouse() {
        let shift = Modifiers::SHIFT;
        for (preset, button, keys) in [
            (Preset::Fusion, PointerButton::Middle, Modifiers::NONE),
            (Preset::Onshape, PointerButton::Middle, Modifiers::NONE),
            (Preset::Blender, PointerButton::Middle, shift),
        ] {
            let camera = dragged(with(preset), button, keys);
            let moved = place(&camera, CENTER) - egui::pos2(300.0, 360.0);
            assert!(moved.length() < 0.5, "{preset:?} {moved}");
        }
    }

    #[test]
    fn orbiting_turns_like_a_held_object() {
        let mut expected = Camera::around(CENTER, 30.0);
        expected.turn(Vector2::new(-100.0, 60.0));
        let tool = Mouse {
            tool: Some(Motion::Orbit),
            ..Mouse::default()
        };
        for (mouse, button, keys) in [
            (
                with(Preset::Fusion),
                PointerButton::Secondary,
                Modifiers::NONE,
            ),
            (
                with(Preset::Fusion),
                PointerButton::Middle,
                Modifiers::SHIFT,
            ),
            (
                with(Preset::Onshape),
                PointerButton::Secondary,
                Modifiers::NONE,
            ),
            (
                with(Preset::SolidWorks),
                PointerButton::Middle,
                Modifiers::NONE,
            ),
            (
                with(Preset::Blender),
                PointerButton::Primary,
                Modifiers::CTRL,
            ),
            (tool, PointerButton::Primary, Modifiers::NONE),
        ] {
            let camera = dragged(mouse, button, keys);
            let difference = camera.matrix(1.0) - expected.matrix(1.0);
            assert!(difference.abs().max() < 0.01, "{mouse:?} {difference}");
        }
    }

    #[test]
    fn the_left_button_alone_is_only_for_clicks() {
        let still = Camera::around(CENTER, 30.0);
        for preset in Preset::ALL {
            let camera = dragged(with(preset), PointerButton::Primary, Modifiers::NONE);
            assert_eq!(camera, still, "{preset:?}");
        }
    }

    #[test]
    fn the_wheel_zooms_at_the_pointer() {
        let scroll = |y| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        let mut first = Camera::around(CENTER, 30.0);
        let [right, up] = first.right_and_up();
        let point = CENTER + right * 12.0 + up * 7.0;
        let pointer = place(&first, point);
        for (lines, is_closer) in [(3.0, true), (-3.0, false)] {
            let events = vec![egui::Event::PointerMoved(pointer), scroll(lines)];
            let camera = camera_after(Mouse::default(), Modifiers::NONE, events);
            assert_eq!(camera.distance() < first.distance(), is_closer);
            let moved = place(&camera, point) - pointer;
            assert!(moved.length() < 0.5, "{moved}");
        }
        first.zoom(10.0);
        assert_eq!(first.target(), CENTER, "buttons zoom at the middle");
    }
}
