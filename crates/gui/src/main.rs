// A Windows GUI program: no console window opens next to it.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod chart;
mod export;
mod history;
mod runs;
mod settings;
mod table;
mod theme;
mod trace;
mod update;

use std::sync::Arc;

use eframe::egui;

fn main() -> eframe::Result {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    let handle = runtime.handle().clone();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("TTLens")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([980.0, 640.0]);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon-512.png"))
        .ok()
        .map(Arc::new);
    if let Some(icon) = &icon {
        viewport = viewport.with_icon(Arc::clone(icon));
    }

    eframe::run_native(
        "TTLens",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let saved = cc
                .storage
                .and_then(|storage| eframe::get_value::<settings::Settings>(storage, settings::KEY))
                .unwrap_or_default()
                .sanitized();
            let runs = cc
                .storage
                .and_then(|storage| eframe::get_value::<runs::RunLog>(storage, runs::KEY))
                .unwrap_or_default();
            Ok(Box::new(app::TtlensApp::new(
                handle,
                &cc.egui_ctx,
                icon.as_deref(),
                saved,
                runs,
            )))
        }),
    )
}
