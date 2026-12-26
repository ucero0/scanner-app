//! Desktop window and 3D view (epic 9).

// Otherwise Windows opens a terminal beside the window. Only a debug build still
// has one, for messages and Ctrl+C.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod browser_panel;
mod buttons;
mod camera;
mod camera_panel;
mod choosing;
mod closing;
mod cloud_card;
mod cloud_look;
mod cloud_view;
mod commands;
mod deleting;
mod distance_gauge;
mod face_card;
mod forms;
mod hd_panel;
mod last_scan;
mod live_shade;
mod log_file;
mod look;
mod mouse;
mod navigation;
mod offers;
mod open_card;
mod origin;
mod part_panel;
mod picking;
mod preferences;
mod preparing;
mod ribbon;
mod scan_card;
mod scan_scene;
mod scan_strip;
mod scene;
mod settings_file;
mod status_bar;
mod timeline;
mod title_bar;
mod toolbar;
mod tracking_warning;
mod turntable_panel;
mod update_card;
mod updating;
mod viewer;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;

use anyhow::{Result, anyhow};
use device::UsbScanners;
use eframe::egui;

use turntable::{Link, TurntableError};
use turntable_bluetooth::BluetoothLink;
use update_web::Https;
use viewer::Viewer;

/// Bits per pixel for sorting points by distance.
const DEPTH_BITS: u8 = 32;

fn connect_turntable(is_wanted: &dyn Fn() -> bool) -> Result<Box<dyn Link>, TurntableError> {
    Ok(Box::new(BluetoothLink::connect(is_wanted)?))
}

fn main() -> Result<()> {
    // The app is still useful without a log.
    let log_problem = log_file::start().err();
    log_file::keep_panics();
    // Without a terminal, only the log can tell why the app ended.
    run(log_problem).inspect_err(|error| tracing::error!("the app ended: {error:#}"))
}

fn run(log_problem: Option<anyhow::Error>) -> Result<()> {
    let (installer, installs) = channel();
    let updates = updating::updates(Arc::new(Https::new()));
    let problem = updating::problem_before().or(log_problem);
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0])
            // title_bar.rs draws the bar instead of Windows.
            .with_decorations(false),
        depth_buffer: DEPTH_BITS,
        ..Default::default()
    };
    eframe::run_native(
        "Scanner",
        options,
        Box::new(|context| {
            // Without this, Ctrl+C would end the program with the laser on.
            let scanners = Arc::new(UsbScanners);
            let window = context.egui_ctx.clone();
            ctrlc::set_handler(move || window.send_viewport_cmd(egui::ViewportCommand::Close))?;
            let mut viewer = Viewer::new(context, scanners, connect_turntable, file, problem)?;
            if let Some(updates) = updates {
                viewer.offer_updates(updates, installer);
            }
            Ok(Box::new(viewer))
        }),
    )
    .map_err(|e| anyhow!("could not open the window: {e}"))?;
    updating::finish(&installs)
}
