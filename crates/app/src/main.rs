//! Desktop window and 3D view (epic 9).

mod buttons;
mod camera;
mod camera_panel;
mod cloud_view;
mod controller;
mod distance_gauge;
#[cfg(test)]
mod fake_scanner;
mod library;
mod loading;
mod log_file;
mod picking;
mod project_desk;
mod project_panel;
mod table_scan;
mod tracking_warning;
mod turntable_panel;
mod viewer;

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use eframe::egui;

use viewer::Viewer;

/// Bits per pixel for sorting points by distance.
const DEPTH_BITS: u8 = 32;

fn main() -> Result<()> {
    // The app is still useful without a log.
    let log_problem = log_file::start().err();
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        depth_buffer: DEPTH_BITS,
        ..Default::default()
    };
    eframe::run_native(
        "Scanner",
        options,
        Box::new(|context| {
            // Without this, Ctrl+C would end the program with the laser on.
            let window = context.egui_ctx.clone();
            ctrlc::set_handler(move || window.send_viewport_cmd(egui::ViewportCommand::Close))?;
            Ok(Box::new(Viewer::new(context, file, log_problem)?))
        }),
    )
    .map_err(|e| anyhow!("could not open the window: {e}"))
}
