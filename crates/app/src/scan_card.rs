//! The Laser Settings card: what the object is like, and which points count.

use device_api::{LaserPattern, Surface};
use eframe::egui::Ui;
use scanning::DistanceRange;
use solidcraft_ui_kit::{self as ui_kit, Slider};

use crate::controller::{Controller, Phase};
use crate::forms;
use crate::loading::Source;

pub fn rows(ui: &mut Ui, controller: &mut Controller) {
    if let Some(Source::Recording(_)) = controller.source() {
        forms::note(ui, "The object and the laser are as recorded.");
    } else {
        laser(ui, controller);
    }
    distances(ui, controller);
}

fn laser(ui: &mut Ui, controller: &mut Controller) {
    ui.add_enabled_ui(controller.phase() == Phase::Ready, |ui| {
        let current = controller.surface();
        let surface = forms::choice(ui, "Object", current, &Surface::ALL, surface_name);
        if let Some(surface) = surface {
            controller.set_surface(surface);
        }
        let current = controller.pattern();
        let pattern = forms::choice(ui, "Laser", current, &LaserPattern::ALL, pattern_name);
        if let Some(pattern) = pattern {
            controller.set_pattern(pattern);
        }
    });
    let mut brightness = controller.brightness();
    let whole = Slider {
        integer: true,
        format: |brightness| format!("{brightness:.0}"),
        ..Slider::default()
    };
    ui_kit::row(ui, "Brightness", |ui| {
        ui_kit::slider(
            ui,
            &mut brightness,
            1..=controller.model().brightest(),
            whole,
        )
    });
    if brightness != controller.brightness() {
        controller.set_brightness(brightness);
    }
}

/// The distance filter.
fn distances(ui: &mut Ui, controller: &mut Controller) {
    ui_kit::section_heading(ui, "Distance Filter");
    let current = controller.range();
    let (mut near, mut far) = (current.near(), current.far());
    for (name, value) in [("Nearest", &mut near), ("Farthest", &mut far)] {
        let millimetres = Slider {
            step: Some(5.0),
            format: |distance| format!("{distance:.0} mm"),
            ..Slider::default()
        };
        ui_kit::row(ui, name, |ui| {
            ui_kit::slider(ui, value, DistanceRange::LIMITS, millimetres)
        });
    }
    forms::note(
        ui,
        "Only laser points in this range are added to the scan. Changes during a scan count for \
         new points.",
    );
    let chosen = DistanceRange::new(near, far);
    if chosen != current {
        controller.set_range(chosen);
    }
}

fn surface_name(surface: Surface) -> &'static str {
    match surface {
        Surface::Normal => "Normal",
        Surface::Dark => "Dark / Black",
        Surface::Shiny => "Shiny Metal",
    }
}

fn pattern_name(pattern: LaserPattern) -> &'static str {
    match pattern {
        LaserPattern::Single => "Single Line",
        LaserPattern::Cross => "Cross Lines",
        LaserPattern::Parallel => "Parallel Lines",
    }
}
