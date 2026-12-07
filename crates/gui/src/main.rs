// A Windows GUI program: no console window opens next to it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod trace;

use std::sync::Arc;

use eframe::egui;

fn main() -> eframe::Result {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    let handle = runtime.handle().clone();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Hoptrace")
        .with_inner_size([980.0, 720.0])
        .with_min_inner_size([760.0, 480.0]);
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon-512.png"))
    {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    eframe::run_native(
        "Hoptrace",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |_cc| Ok(Box::new(app::HopTraceApp::new(handle)))),
    )
}
