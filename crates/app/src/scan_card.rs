//! The Scan Settings card: what the object is like, how it is scanned, and which
//! points count.

use device_api::{LaserPattern, Surface};
use eframe::egui::Ui;
use engine::{Controller, Method, Phase, ScanCommand, Session, Source};
use scanning::DistanceRange;
use solidcraft_ui_kit::{self as ui_kit, Slider};

use crate::commands::Command;
use crate::forms;
use crate::hd_panel::HdPanel;

pub fn rows(ui: &mut Ui, session: &Session, hd: &mut HdPanel, commands: &mut Vec<Command>) {
    let controller = session.scan();
    if let Some(Source::Recording(_)) = controller.source() {
        forms::note(ui, "The object and the laser are as recorded.");
    } else {
        let can_change = !matches!(controller.phase(), Phase::HdTurn | Phase::Finishing);
        ui.add_enabled_ui(can_change, |ui| scanner(ui, session, hd, commands));
        if controller.method() == Method::HdTurn {
            return;
        }
    }
    distances(ui, controller, commands);
}

fn scanner(ui: &mut Ui, session: &Session, hd: &mut HdPanel, commands: &mut Vec<Command>) {
    let controller = session.scan();
    let current = controller.surface();
    let surface = forms::choice(ui, "Object", current, &Surface::ALL, surface_name);
    if let Some(surface) = surface {
        commands.push(ScanCommand::SetSurface(surface).into());
    }
    let current = controller.method();
    let can_turn = session
        .check(&ScanCommand::SetMethod(Method::HdTurn).into())
        .is_ok();
    let mut methods = LaserPattern::ALL.map(Method::Laser).to_vec();
    if can_turn || current == Method::HdTurn {
        methods.push(Method::HdTurn);
    }
    if let Some(method) = forms::choice(ui, "Method", current, &methods, method_name) {
        commands.push(ScanCommand::SetMethod(method).into());
    }
    let (table, phase) = (session.table(), controller.phase());
    let is_connected = table.is_connected();
    if phase == Phase::Scanning {
        forms::note(
            ui,
            "Another object or method interrupts the scan for about 3 seconds. The scan stays one. \
             HD Turn can be chosen during a pause.",
        );
    } else if hd.waits_for_table {
        forms::note(
            ui,
            "HD Turn is chosen again, as the last time, when the turntable is connected.",
        );
    } else if is_connected || phase == Phase::HdTurn {
        // During a turn in HD, that has the connection.
    } else if current == Method::HdTurn {
        forms::warning(ui, "Connect the turntable first, under Move Table.");
    } else {
        forms::note(ui, "With a connected turntable, there is also HD Turn.");
    }
    if phase == Phase::Paused {
        forms::note(
            ui,
            "Resume goes on with this object and method. Everything becomes one scan, as long as \
             the object is not moved on the plate.",
        );
        if is_connected && !table.is_used() && current != Method::HdTurn {
            forms::note(ui, "Resume turns the table only if Use Turntable is on.");
        }
    }
    let mut brightness = controller.brightness();
    let whole = Slider {
        integer: true,
        format: |brightness| format!("{brightness:.0}"),
        ..Slider::default()
    };
    ui_kit::row(ui, "Brightness", |ui| {
        ui_kit::slider(ui, &mut brightness, 1..=controller.brightest(), whole)
    });
    if brightness != controller.brightness() {
        commands.push(ScanCommand::SetBrightness(brightness).into());
    }
    if current == Method::HdTurn {
        hd.rows(ui);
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

fn method_name(method: Method) -> &'static str {
    match method {
        Method::Laser(LaserPattern::Single) => "Single Line",
        Method::Laser(LaserPattern::Cross) => "Cross Lines",
        Method::Laser(LaserPattern::Parallel) => "Parallel Lines",
        Method::HdTurn => "HD Turn",
    }
}
