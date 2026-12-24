//! The Laser Settings card: what the object is like, and which points count.

use device_api::{LaserPattern, Surface};
use eframe::egui::Ui;
use engine::{Controller, Phase, ScanCommand, Source};
use scanning::DistanceRange;
use solidcraft_ui_kit::{self as ui_kit, Slider};

use crate::commands::Command;
use crate::forms;

pub fn rows(ui: &mut Ui, controller: &Controller, commands: &mut Vec<Command>) {
    if let Some(Source::Recording(_)) = controller.source() {
        forms::note(ui, "The object and the laser are as recorded.");
    } else {
        laser(ui, controller, commands);
    }
    distances(ui, controller, commands);
}

fn laser(ui: &mut Ui, controller: &Controller, commands: &mut Vec<Command>) {
    ui.add_enabled_ui(controller.phase() != Phase::Finishing, |ui| {
        let current = controller.surface();
        let surface = forms::choice(ui, "Object", current, &Surface::ALL, surface_name);
        if let Some(surface) = surface {
            commands.push(ScanCommand::SetSurface(surface).into());
        }
        let current = controller.pattern();
        let pattern = forms::choice(ui, "Laser", current, &LaserPattern::ALL, pattern_name);
        if let Some(pattern) = pattern {
            commands.push(ScanCommand::SetPattern(pattern).into());
        }
    });
    if matches!(controller.phase(), Phase::Scanning | Phase::Paused) {
        forms::note(
            ui,
            "Another object or laser interrupts the scan for about 3 seconds. The scan stays one.",
        );
    }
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
        commands.push(ScanCommand::SetBrightness(brightness).into());
    }
}

/// The distance filter.
fn distances(ui: &mut Ui, controller: &Controller, commands: &mut Vec<Command>) {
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
        commands.push(ScanCommand::SetRange(chosen).into());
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
