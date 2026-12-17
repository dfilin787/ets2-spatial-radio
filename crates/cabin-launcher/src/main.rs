//! Cabin Radio V2 — launcher GUI (egui/eframe).
//!
//! Modern replacement for the original Win32 launcher. Writes live settings to
//! the shared cabin bus, launches the game through Steam and attaches the DSP
//! DLL by injection (or via the auto-load plugin).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod theme;
mod widgets;

use app::Launcher;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([460.0, 560.0])
            .with_min_inner_size([420.0, 500.0])
            .with_title("Cabin Radio V2"),
        ..Default::default()
    };

    eframe::run_native(
        "Cabin Radio V2",
        options,
        Box::new(|cc| Ok(Box::new(Launcher::new(cc)))),
    )
}
