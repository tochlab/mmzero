#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod attachments;
mod avatar;
mod certificates;
mod custom_status;
mod display;
mod download;
mod emoji;
#[allow(dead_code)]
mod icon_shape;
mod images;
mod markdown;
mod mattermost;
mod preview;
mod reactions;
mod settings;
mod shell;
mod state;
mod tray;
mod ui;

use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let loaded = settings::SettingsStore::load();
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to initialize async runtime"),
    );
    shell::run(loaded, runtime)
}
