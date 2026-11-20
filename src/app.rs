//! The eframe application shell.
//!
//! `App` is split by responsibility into sibling modules:
//!
//! - [`events`] — the `UiEvent` pump, task registry and action dispatch.
//! - [`session`] — login/logout and every outbound request task.
//! - [`realtime`] — the WebSocket loop and reconnect backoff.
//! - [`navigation`] — the conversation list, filters, keyboard cursor and
//!   panel width math.
//! - [`chat`] — channel history, thread view, composer and message widgets.
//! - [`chrome`] — header, login form, theme, fonts and window geometry.
//!
//! This file owns the struct and the frame loop only; each module has an
//! `impl App` block with the methods it needs. Keeping the frame loop here makes
//! the order in which panels are drawn explicit.

use std::collections::HashMap;
use std::sync::{Arc, mpsc};

use eframe::egui;

use crate::images::ImageCache;
use crate::markdown::MarkdownCache;
use crate::preview::PreviewCache;
use crate::settings::{LoadedSettings, SettingsStore};
use crate::state::{AppState, UiEvent};
use crate::ui;

mod chat;
mod chrome;
mod download;
mod events;
mod images;
mod navigation;
mod profiles;
mod realtime;
mod session;

use chat::ThreadMenu;
use chrome::{apply_font_size, apply_theme, install_navigation_fonts};
use events::{EventSender, Tasks};
use images::ImageViewer;
use navigation::NavigationFilter;

/// Concurrent image downloads/decodes. This is intentionally separate from the
/// shared HTTP semaphore: images are decoration and must not starve message or
/// read-state requests.
const IMAGE_PARALLELISM: usize = 3;

pub struct App {
    state: AppState,
    rx: mpsc::Receiver<(u64, UiEvent)>,
    events: EventSender,
    runtime: Arc<tokio::runtime::Runtime>,
    tasks: Tasks,
    realtime_stop: tokio::sync::watch::Sender<bool>,
    settings_store: SettingsStore,
    settings: crate::settings::SettingsValues,
    settings_warning: Option<String>,
    settings_save_error: Option<String>,
    read_markers: HashMap<String, i64>,
    previews: PreviewCache,
    images: ImageCache,
    markdown: MarkdownCache,
    heights: chat::HeightCache,
    image_viewer: Option<ImageViewer>,
    file_dialog: egui_file_dialog::FileDialog,
    attachment_picker: Option<(u64, String)>,
    image_permits: Arc<tokio::sync::Semaphore>,
    downloads_in_flight: HashMap<String, tokio::task::AbortHandle>,
    /// Selected attachment paths keyed by channel or channel/thread composer.
    attachments: HashMap<String, Vec<std::path::PathBuf>>,
    /// Click-open profile cards for message authors.
    profiles: profiles::ProfileCache,
    profile_card: Option<chat::ProfileCardState>,
    direct_chat_request_id: u64,
    /// Profiles of users who can be mentioned in the current conversation.
    mention_channel: Option<String>,
    mention_users: Option<Vec<crate::mattermost::MentionUser>>,
    mention_loading: bool,
    mention_error: Option<String>,
    mention_error_at: Option<std::time::Instant>,
    mention_generation: u64,
    mention_input: ui::MentionInputState,
    navigation_filter: NavigationFilter,
    navigation_search: String,
    highlighted_conversation: Option<String>,
    focus_search: bool,
    focus_composer: bool,
    thread_menu: Option<ThreadMenu>,
    last_window_width: f32,
    last_threads_refresh: Option<std::time::Instant>,
    threads_refresh_due: Option<std::time::Instant>,
    tray: crate::tray::SystemTray,
    shutting_down: bool,
    window_hidden: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        runtime: Arc<tokio::runtime::Runtime>,
        loaded: LoadedSettings,
    ) -> Self {
        let LoadedSettings {
            store,
            values,
            warning,
        } = loaded;
        let (tx, rx) = mpsc::channel();
        let events = EventSender {
            tx,
            ctx: cc.egui_ctx.clone(),
            generation: 0,
        };
        let (realtime_stop, _) = tokio::sync::watch::channel(false);
        let tray = crate::tray::SystemTray::new(cc.egui_ctx.clone(), runtime.handle());

        let settings_warning = warning;
        install_navigation_fonts(&cc.egui_ctx);
        apply_font_size(&cc.egui_ctx, values.font_size);
        apply_theme(&cc.egui_ctx, values.theme);
        cc.egui_ctx.add_plugin(chat::SelectionCapture::new());

        let mut state = AppState::new(values.url.clone(), values.username.clone());
        state.preferred_team_id = values.team_id.clone();
        Self {
            state,
            rx,
            events,
            runtime,
            tasks: Tasks::default(),
            realtime_stop,
            settings_store: store,
            settings: values,
            settings_warning,
            settings_save_error: None,
            read_markers: HashMap::new(),
            previews: PreviewCache::default(),
            images: ImageCache::default(),
            markdown: MarkdownCache::default(),
            heights: chat::HeightCache::default(),
            image_viewer: None,
            file_dialog: new_file_dialog(),
            attachment_picker: None,
            image_permits: Arc::new(tokio::sync::Semaphore::new(IMAGE_PARALLELISM)),
            downloads_in_flight: HashMap::new(),
            attachments: HashMap::new(),
            profiles: profiles::ProfileCache::default(),
            profile_card: None,
            direct_chat_request_id: 0,
            mention_channel: None,
            mention_users: None,
            mention_loading: false,
            mention_error: None,
            mention_error_at: None,
            mention_generation: 0,
            mention_input: ui::MentionInputState::default(),
            navigation_filter: NavigationFilter::All,
            navigation_search: String::new(),
            highlighted_conversation: None,
            focus_search: false,
            focus_composer: false,
            thread_menu: None,
            last_window_width: 0.0,
            last_threads_refresh: None,
            threads_refresh_due: None,
            tray,
            shutting_down: false,
            window_hidden: false,
        }
    }

    /// An event sender tagged with the current session generation.
    fn sender(&self) -> EventSender {
        self.events.at_generation(self.state.login_generation)
    }
}

/// Whether the process is running as a native Wayland client. Mirrors winit's
/// backend selection: Wayland is chosen when `WAYLAND_DISPLAY` or
/// `WAYLAND_SOCKET` is set (empty values count as unset), otherwise X11.
fn running_on_wayland() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let set = |name: &str| std::env::var(name).is_ok_and(|value| !value.is_empty());
    set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET")
}

/// The viewport command that takes the window off screen when hiding to the
/// tray. Wayland has no way to hide a client window (`Visible(false)` is a
/// no-op there), so it minimizes instead.
fn hide_to_tray_command(wayland: bool) -> egui::ViewportCommand {
    if wayland {
        egui::ViewportCommand::Minimized(true)
    } else {
        egui::ViewportCommand::Visible(false)
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.tray.take_quit_request() {
            self.shutting_down = true;
            // A tray exit can be requested while the root viewport is hidden.
            // Restore it before closing so Windows runs the normal viewport
            // teardown (including `on_exit`) instead of leaving the hidden
            // application event loop alive.
            self.window_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.tray.take_show_request() {
            self.window_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if ctx.input(|input| input.viewport().close_requested())
            && crate::tray::should_hide_on_close(self.shutting_down, self.tray.is_available())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(hide_to_tray_command(running_on_wayland()));
            self.window_hidden = true;
            // NOTE: while the window is hidden the event pump (`drain_events`,
            // `tray.set_unread`) keeps running because eframe 0.37 repaints
            // invisible windows directly instead of waiting for
            // `RedrawRequested` (which Windows never delivers to a hidden
            // window). See `check_redraw_requests` in eframe's `run.rs`.
        }
        self.update_window_geometry(ctx);
        // A Wayland window hidden by minimizing cannot be restored from the
        // tray icon (the protocol has no unminimize), so the user brings it
        // back from the taskbar. Clear the hidden flag as soon as the window
        // regains focus, so read-marking resumes without a tray click.
        if self.window_hidden && ctx.input(|input| input.viewport().focused == Some(true)) {
            self.window_hidden = false;
        }
        self.state.window_active = !self.window_hidden
            && ctx.input(|input| {
                let viewport = input.viewport();
                viewport.focused == Some(true) && viewport.minimized != Some(true)
            });
        self.drain_events();
        self.settle_tasks();
        let (direct_unread, other_unread) = self.state.tray_unread_state();
        self.tray.set_unread(direct_unread, other_unread);
        if let Some(action) = self.state.take_pending_refresh_posts() {
            self.handle_action(action);
        }
        self.run_due_threads_refresh();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.show_header(ui);
        if self.state.api.is_none() {
            self.thread_menu = None;
            self.show_login(ui);
            return;
        }

        // The image overlay sits above the thread screen, so it owns Escape
        // while it is open. Consuming the key here prevents the same press
        // from also closing the thread underneath.
        if self.image_viewer.is_some()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.close_image_viewer();
        }

        self.show_navigation(ui);
        if self.state.thread.selected_thread.is_some() {
            self.show_thread_screen(ui);
        } else {
            self.show_composer(ui);
            self.show_channel(ui);
        }
        // Drawn last so the popup sits above the panels it was opened from.
        self.show_thread_context_menu(&ctx);
        chat::show_profile_card(self, &ctx);
        if self.image_viewer.is_some() {
            self.show_image_viewer(ui);
        }
        self.file_dialog.update(&ctx);
        match self.file_dialog.state() {
            egui_file_dialog::DialogState::PickedMultiple(_) => {
                let paths = self.file_dialog.take_picked_multiple().unwrap_or_default();
                if let Some((generation, composer_key)) = self.attachment_picker.take()
                    && generation == self.state.login_generation
                {
                    if self.current_composer_key().as_deref() == Some(composer_key.as_str()) {
                        self.sender().send(crate::state::UiEvent::FilesSelected {
                            composer_key,
                            result: Ok(paths),
                        });
                    } else {
                        self.state
                            .set_status("Files were not attached because the conversation changed");
                    }
                }
            }
            egui_file_dialog::DialogState::Cancelled => {
                if let Some((generation, composer_key)) = self.attachment_picker.take()
                    && generation == self.state.login_generation
                    && self.current_composer_key().as_deref() == Some(composer_key.as_str())
                {
                    self.sender()
                        .send(crate::state::UiEvent::AttachmentPickerClosed { composer_key });
                }
            }
            _ => {}
        }
        self.start_queued_image_loads();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.persist_settings();
        self.logout_on_exit();
    }
}

/// A fresh attachment picker. Recreated on logout/team switch so an abandoned
/// dialog cannot reappear in the next session.
fn new_file_dialog() -> egui_file_dialog::FileDialog {
    egui_file_dialog::FileDialog::new()
        .default_size([760.0, 520.0])
        .show_pinned_folders(false)
        .max_selections(chat::MAX_ATTACHMENTS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_to_tray_hides_except_on_wayland_where_it_minimizes() {
        assert!(matches!(
            hide_to_tray_command(false),
            egui::ViewportCommand::Visible(false)
        ));
        assert!(matches!(
            hide_to_tray_command(true),
            egui::ViewportCommand::Minimized(true)
        ));
    }
}
