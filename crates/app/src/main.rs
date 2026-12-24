//! Desktop window and 3D view (epic 9).

mod browser_panel;
mod buttons;
mod camera;
mod camera_panel;
mod cloud_card;
mod cloud_look;
mod cloud_view;
mod commands;
mod controller;
mod distance_gauge;
#[cfg(test)]
mod fake_scanner;
mod forms;
mod library;
mod loading;
mod log_file;
mod look;
mod mouse;
mod navigation;
mod notice;
mod origin;
mod part_desk;
mod part_panel;
mod picking;
mod preferences;
mod ribbon;
mod scan_card;
mod scan_scene;
mod scan_strip;
mod scene;
mod status_bar;
mod table_scan;
mod timeline;
mod title_bar;
mod tracking_warning;
mod turntable_panel;
mod viewer;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use device::UsbScanners;
use eframe::egui;

use turntable::{Link, TurntableError};
use turntable_bluetooth::BluetoothLink;
use viewer::Viewer;

/// Bits per pixel for sorting points by distance.
const DEPTH_BITS: u8 = 32;

fn connect_turntable(is_wanted: &dyn Fn() -> bool) -> Result<Box<dyn Link>, TurntableError> {
    Ok(Box::new(BluetoothLink::connect(is_wanted)?))
}

fn main() -> Result<()> {
    // The app is still useful without a log.
    let log_problem = log_file::start().err();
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
            Ok(Box::new(Viewer::new(
                context,
                scanners,
                connect_turntable,
                file,
                log_problem,
            )?))
        }),
    )
    .map_err(|e| anyhow!("could not open the window: {e}"))
}
