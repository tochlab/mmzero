#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod attachments;
mod avatar;
mod display;
mod download;
mod emoji;
mod images;
mod markdown;
mod mattermost;
mod preview;
mod reactions;
mod settings;
mod state;
mod tray;
mod ui;

use std::sync::Arc;

use eframe::egui;

fn main() -> eframe::Result {
    let loaded = settings::SettingsStore::load();
    let viewport = viewport_for(loaded.values.window);
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to initialize async runtime"),
    );
    eframe::run_native(
        "mmzero",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, runtime.clone(), loaded)))),
    )
}

fn viewport_for(window: Option<settings::WindowGeometry>) -> egui::ViewportBuilder {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([320.0, 240.0])
        .with_icon(Arc::new(tray::window_icon()));
    if let Some(window) = window {
        viewport = viewport.with_inner_size([window.width, window.height]);
        if let (Some(x), Some(y)) = (window.x, window.y) {
            viewport = viewport.with_position([x, y]);
        }
        if window.maximized {
            viewport = viewport.with_maximized(true);
        }
    }
    viewport
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_viewport_is_used_without_saved_geometry() {
        let viewport = viewport_for(None);
        assert_eq!(viewport.inner_size, Some(egui::vec2(1180.0, 760.0)));
        assert!(viewport.icon.is_some());
    }

    #[test]
    fn saved_geometry_is_restored() {
        let viewport = viewport_for(Some(settings::WindowGeometry {
            width: 900.0,
            height: 600.0,
            x: Some(-20.0),
            y: Some(40.0),
            maximized: false,
        }));
        assert_eq!(viewport.inner_size, Some(egui::vec2(900.0, 600.0)));
        assert_eq!(viewport.position, Some(egui::pos2(-20.0, 40.0)));
    }
}
