use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::images::ImageCache;
use crate::markdown::{MarkdownCache, block_disallowed_open_urls};
use crate::preview::PreviewCache;
use crate::settings::{LoadedSettings, SettingsStore};
use crate::state::AppState;
use crate::ui;

mod about;
mod add_members;
mod chat;
mod chrome;
mod create_chat;
mod custom_status;
mod delete_post;
mod download;
mod drop_files;
mod edit_post;
mod emoji_loader;
mod events;
mod file_picker;
mod images;
mod navigation;
mod notifications;
mod permalinks;
mod profiles;
mod reaction_picker;
mod realtime;
mod session;
mod settings_window;
mod spellcheck;
mod status;
mod tabs;
mod trusted_certificate;
mod user_directory;
mod user_picker;

use chat::ThreadMenu;
use chrome::{apply_font_size, apply_theme, install_navigation_fonts, install_ui_icon_font};
use create_chat::CreateChat;
use events::{EventSender, Tasks};
use file_picker::FilePicker;
use images::ImageViewer;
use navigation::{ConversationMenu, NavigationFilter, NavigationMenu};
use notifications::NotificationWorker;

const IMAGE_PARALLELISM: usize = 3;

pub(super) const EVENT_QUEUE_CAPACITY: usize = 1024;

pub(super) const MAX_EVENTS_PER_FRAME: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionEnd {
    Expired,
    SignedOut,
    CertificateRejected,
    Exit,
}

pub(super) struct PendingSend {
    pub(super) composer_key: String,
    pub(super) files: Vec<std::path::PathBuf>,
}

#[derive(Default)]
struct RequestIds {
    mention: u64,
    direct_chat: u64,
    create_chat: u64,
    directory: u64,
    add_members: u64,
    edit_post: u64,
    delete_post: u64,
    permalink: u64,
    unread_window: u64,
    own_status: u64,
    status_update: u64,
}

#[derive(Default)]
struct Overlays {
    profile_card: Option<chat::ProfileCardState>,
    thread_menu: Option<ThreadMenu>,
    composer_menu: Option<chat::ComposerMenu>,
    conversation_menu: Option<ConversationMenu>,
    navigation_menu: Option<NavigationMenu>,
    create_chat: Option<CreateChat>,
    add_members: Option<add_members::AddMembersModal>,
    delete_post: Option<delete_post::DeletePost>,
    untrusted_certificate: Option<crate::certificates::UntrustedCertificate>,
    emoji_picker: Option<reaction_picker::EmojiPicker>,
    custom_status: Option<custom_status::CustomStatusModal>,
    settings_open: bool,
    about_open: bool,
}

impl Overlays {
    fn delete_post_pending(&self) -> bool {
        self.delete_post
            .as_ref()
            .is_some_and(|delete| delete.is_pending())
    }
}

pub struct App {
    state: AppState,
    rx: tokio::sync::mpsc::Receiver<(u64, events::IncomingEvent)>,
    events: EventSender,
    events_overflow: Arc<AtomicBool>,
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
    reactions: chat::ReactionCache,
    image_viewer: Option<ImageViewer>,
    attachment_picker: Option<FilePicker>,
    image_permits: Arc<tokio::sync::Semaphore>,
    downloads_in_flight: HashMap<String, tokio::task::AbortHandle>,

    attachments: HashMap<String, Vec<std::path::PathBuf>>,
    pasted_files: Vec<std::path::PathBuf>,
    pending_send: Option<PendingSend>,
    tabs: Vec<tabs::Tab>,
    active_tab: Option<u64>,
    last_active_tab: Option<u64>,
    next_tab_id: u64,
    tabs_scroll_offset: f32,
    tabs_scroll_max_offset: f32,

    profiles: profiles::ProfileCache,
    overlays: Overlays,
    requests: RequestIds,

    mention_channel: Option<String>,
    mention_users: Option<Vec<crate::mattermost::MentionUser>>,
    mention_loading: bool,
    mention_error: Option<String>,
    mention_error_at: Option<std::time::Instant>,
    mention_input: ui::MentionInputState,
    navigation_filter: NavigationFilter,
    navigation_search: String,
    highlighted_conversation: Option<String>,
    focus_search: bool,
    focus_composer: bool,
    focus_login_password: bool,
    edit_post: Option<edit_post::EditPost>,
    pending_menu_action: Option<chrome::MenuAction>,
    pending_status_refresh: bool,
    pending_permalink: Option<permalinks::PendingPermalink>,
    pending_thread_focus: Option<permalinks::PendingThreadFocus>,
    history_scroll_offset: Option<f32>,
    thread_scroll_offset: Option<f32>,
    expanded_channel_description: Option<String>,
    emoji_textures: crate::emoji::EmojiTextures,
    emoji_loader: std::sync::Arc<emoji_loader::EmojiImageLoader>,
    recent_emoji_save_due: Option<std::time::Instant>,
    recent_emoji_save_snapshot: Option<String>,
    last_window_width: f32,
    last_threads_refresh: Option<std::time::Instant>,
    threads_refresh_due: Option<std::time::Instant>,
    tray: Option<crate::tray::SystemTray>,
    notifications: Option<NotificationWorker>,
    spellcheck: spellcheck::SpellcheckUi,
    attention_requested: bool,
    shutting_down: bool,
    window_hidden: bool,
    tray_notice_pending: bool,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        runtime: Arc<tokio::runtime::Runtime>,
        loaded: LoadedSettings,
    ) -> Self {
        let LoadedSettings {
            store,
            values,
            warning,
        } = loaded;
        let (tx, rx) = tokio::sync::mpsc::channel(EVENT_QUEUE_CAPACITY);
        let events_overflow = Arc::new(AtomicBool::new(false));
        let events = EventSender {
            tx,
            ctx: ctx.clone(),
            generation: 0,
            overflow: events_overflow.clone(),
        };
        let (realtime_stop, _) = tokio::sync::watch::channel(false);
        let emoji_loader = std::sync::Arc::new(emoji_loader::EmojiImageLoader::new(
            runtime.handle().clone(),
        ));
        ctx.add_texture_loader(emoji_loader.clone());

        let settings_warning = warning;
        install_navigation_fonts(ctx);
        install_ui_icon_font(ctx);
        apply_font_size(ctx, values.font_size);
        apply_theme(ctx, values.theme);
        ctx.add_plugin(chat::SelectionCapture::new());

        let mut state = AppState::new(values.url.clone(), values.username.clone());
        state.preferred_team_id = values.team_id.clone();
        state.set_notification_prefs(crate::state::NotificationPrefs {
            enabled: values.notifications_enabled,
            show_preview: values.notifications_show_preview,
            sound: values.notifications_sound,
            attention: values.notifications_attention,
        });
        let focus_login_password =
            chrome::should_focus_login_password(&values.url, &values.username);
        let spellcheck_context = ctx.clone();
        let spellcheck_language =
            (!values.spell_check_language.is_empty()).then(|| values.spell_check_language.clone());
        let spellcheck = spellcheck::SpellcheckUi::new(
            move || spellcheck_context.request_repaint(),
            spellcheck_language,
        );
        Self {
            state,
            rx,
            events,
            events_overflow,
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
            reactions: chat::ReactionCache::default(),
            image_viewer: None,
            attachment_picker: None,
            image_permits: Arc::new(tokio::sync::Semaphore::new(IMAGE_PARALLELISM)),
            downloads_in_flight: HashMap::new(),
            attachments: HashMap::new(),
            pasted_files: Vec::new(),
            pending_send: None,
            tabs: Vec::new(),
            active_tab: None,
            last_active_tab: None,
            next_tab_id: 0,
            tabs_scroll_offset: 0.0,
            tabs_scroll_max_offset: 0.0,
            profiles: profiles::ProfileCache::default(),
            overlays: Overlays::default(),
            requests: RequestIds::default(),
            mention_channel: None,
            mention_users: None,
            mention_loading: false,
            mention_error: None,
            mention_error_at: None,
            mention_input: ui::MentionInputState::default(),
            navigation_filter: NavigationFilter::All,
            navigation_search: String::new(),
            highlighted_conversation: None,
            focus_search: false,
            focus_composer: false,
            focus_login_password,
            edit_post: None,
            pending_menu_action: None,
            pending_status_refresh: false,
            pending_permalink: None,
            pending_thread_focus: None,
            history_scroll_offset: None,
            thread_scroll_offset: None,
            expanded_channel_description: None,
            emoji_textures: crate::emoji::EmojiTextures::default(),
            emoji_loader,
            recent_emoji_save_due: None,
            recent_emoji_save_snapshot: None,
            last_window_width: 0.0,
            last_threads_refresh: None,
            threads_refresh_due: None,
            tray: None,
            notifications: NotificationWorker::new(),
            spellcheck,
            attention_requested: false,
            shutting_down: false,
            window_hidden: false,
            tray_notice_pending: false,
        }
    }

    pub(crate) fn init_platform_controls(&mut self, ctx: &egui::Context) {
        self.tray = crate::tray::SystemTray::new(
            ctx.clone(),
            self.runtime.handle(),
            self.settings.show_tray_icon,
        );
    }

    pub(crate) fn should_start_hidden(&self) -> bool {
        self.settings.launch_minimized
            && self
                .tray
                .as_ref()
                .is_some_and(crate::tray::SystemTray::is_available)
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn sender(&self) -> EventSender {
        self.events.at_generation(self.state.login_generation)
    }

    pub(super) fn request_quit(&mut self, ctx: &egui::Context) {
        self.shutting_down = true;
        self.window_hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(crate) fn set_window_hidden(&mut self, hidden: bool) {
        self.window_hidden = hidden;
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        if !self.settings.tray_notice_shown {
            self.settings.tray_notice_shown = true;
            self.tray_notice_pending = true;
            self.persist_settings();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.window_hidden = true;
    }
}

impl App {
    pub(crate) fn repaint_debug_summary(&self) -> String {
        let mut operations = self
            .state
            .pending_operations
            .iter()
            .map(|(kind, count)| format!("{kind:?}={count}"))
            .collect::<Vec<_>>();
        operations.sort();
        let operations = if operations.is_empty() {
            "none".to_owned()
        } else {
            operations.join(",")
        };
        format!(
            "tabs={} pending_operations=[{}] posts_loading={} thread_loading={} channels_loading={} sending={} has_modal={} focus_composer={} window_active={}",
            self.tabs.len(),
            operations,
            self.state.posts_loading(),
            self.state.thread_loading(),
            self.state.channels_loading(),
            self.state.sending(),
            self.has_modal(),
            self.focus_composer,
            self.state.window_active,
        )
    }

    pub(super) fn has_modal(&self) -> bool {
        self.overlays.create_chat.is_some()
            || self.overlays.add_members.is_some()
            || self.overlays.delete_post.is_some()
            || self.overlays.untrusted_certificate.is_some()
            || self.overlays.emoji_picker.is_some()
            || self.overlays.custom_status.is_some()
            || self.overlays.settings_open
            || self.overlays.about_open
            || self.image_viewer.is_some()
            || self.attachment_picker.is_some()
    }

    pub(crate) fn logic(&mut self, ctx: &egui::Context) {
        let (
            quit,
            toggle,
            notifications,
            hide,
            settings,
            about,
            status_refresh,
            status_action,
            tray_available,
        ) = match self.tray.as_ref() {
            Some(tray) => (
                tray.take_quit_request(),
                tray.take_toggle_request(),
                tray.take_notifications_request(),
                tray.take_hide_request(),
                tray.take_settings_request(),
                tray.take_about_request(),
                tray.take_status_refresh_request(),
                tray.take_status_action(),
                tray.is_available(),
            ),
            None => (false, false, false, false, false, false, false, None, false),
        };
        if status_refresh && self.state.api.is_some() {
            self.load_own_status();
        }
        if let Some(action) = status_action
            && self.state.api.is_some()
        {
            match action {
                crate::tray::TrayStatusAction::Set(choice) => self.apply_status_choice(choice),
                crate::tray::TrayStatusAction::OpenCustomStatus => {
                    self.show_window(ctx);
                    self.open_custom_status();
                }
            }
        }
        if quit {
            self.request_quit(ctx);
        }
        if notifications {
            self.set_notifications_enabled(!self.settings.notifications_enabled);
        }
        if toggle {
            if self.state.window_active {
                self.hide_to_tray(ctx);
            } else {
                self.show_window(ctx);
            }
        }
        if settings {
            self.show_window(ctx);
            self.open_settings();
        }
        if about {
            self.show_window(ctx);
            self.open_about();
        }
        if ctx.input(|input| input.viewport().close_requested())
            && crate::tray::should_hide_on_close(
                self.shutting_down,
                tray_available,
                self.settings.close_to_tray,
            )
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }
        if hide {
            if crate::tray::should_hide_on_close(
                self.shutting_down,
                tray_available,
                self.settings.close_to_tray,
            ) {
                self.hide_to_tray(ctx);
            } else {
                self.request_quit(ctx);
            }
        }
        if self.window_hidden && !tray_available {
            self.show_window(ctx);
        }
        self.update_window_geometry(ctx);

        self.state.window_active = window_active(
            self.window_hidden,
            ctx.input(|input| {
                let viewport = input.viewport();
                (viewport.focused, viewport.minimized)
            }),
        );
        self.drain_events();
        self.settle_tasks();
        self.update_spellcheck(ctx);
        self.poll_untrusted_certificate();
        self.run_pending_permalink();
        self.run_pending_thread_focus();
        self.run_pending_unread_scroll();
        let mut attention = false;
        for notification in self.state.take_pending_notifications() {
            if notification.attention {
                attention = true;
            }
            if let Some(worker) = self.notifications.as_ref() {
                worker.send(notification);
            }
        }
        if attention && !self.state.window_active {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
            self.attention_requested = true;
        }
        if self.attention_requested && self.state.window_active {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Reset,
            ));
            self.attention_requested = false;
        }
        if self.tray_notice_pending && !self.window_hidden {
            self.tray_notice_pending = false;
            self.state
                .set_status("mmzero is still running in the background. Use Quit mmzero to exit.");
        }
        let status = self.state.tray_status();
        let dark = ctx.global_style().visuals.dark_mode;
        if let Some(tray) = self.tray.as_mut() {
            tray.set_status(status, self.settings.tray_icon_theme, dark);
            tray.set_window_active(self.state.window_active);
            tray.set_notifications_enabled(self.settings.notifications_enabled);
            tray.set_own_status(crate::tray::TrayOwnStatus {
                signed_in: self.state.api.is_some(),
                presence: self.state.own_status.presence,
                dnd_end_time: self.state.own_status.dnd_end_time,
                updating: self.state.own_status.updating,
            });
        }
        if let Some(action) = self.state.take_pending_refresh_posts() {
            self.handle_action(action);
        }
        self.run_due_threads_refresh();
        self.run_due_recent_emoji_save();
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(action) = self.pending_menu_action.take() {
            self.handle_menu_action(&ctx, action);
        }
        if std::mem::take(&mut self.pending_status_refresh) {
            self.load_own_status();
        }
        self.show_status_bar(ui);
        if self.state.api.is_none() {
            self.show_login_menu_bar(ui);
            self.overlays.thread_menu = None;
            self.overlays.composer_menu = None;
            self.overlays.conversation_menu = None;
            self.overlays.navigation_menu = None;
            self.overlays.create_chat = None;
            self.overlays.add_members = None;
            self.overlays.delete_post = None;
            self.overlays.emoji_picker = None;
            self.overlays.custom_status = None;
            self.attachment_picker = None;
            self.show_login(ui);
            self.show_settings(&ctx);
            self.show_about(&ctx);
            self.show_untrusted_certificate_modal(&ctx);
            block_disallowed_open_urls(&ctx);
            return;
        }
        self.state.presence.discard_visible();
        self.state.custom_statuses.discard_visible();
        self.state.reactor_names.discard_visible();

        if self
            .image_viewer
            .as_ref()
            .is_some_and(|viewer| viewer.menu.is_none())
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.close_image_viewer();
        }
        if self.image_viewer.is_some() {
            let direction = ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    -1
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    1
                } else {
                    0
                }
            });
            if direction != 0 {
                self.navigate_image_viewer(direction);
            }
        }
        if !self.has_modal() && self.settings.tabs_mode && self.tabs.len() > 1 {
            let switch = ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::CTRL, egui::Key::PageUp) {
                    Some(false)
                } else if input.consume_key(egui::Modifiers::CTRL, egui::Key::PageDown) {
                    Some(true)
                } else {
                    None
                }
            });
            if let Some(forward) = switch {
                self.switch_tab(forward);
            }
        }

        self.discard_stale_edit_post();
        self.discard_stale_delete_post();
        self.handle_dropped_files(&ctx);
        self.handle_pasted_files(&ctx);
        self.show_navigation(ui);
        self.show_chat_tabs(ui);
        if self.state.thread.selected_thread.is_some() {
            self.show_thread_screen(ui);
        } else {
            self.show_pinned_panel(ui);
            self.show_members_panel(ui);
            self.show_composer_panel(ui);
            self.show_channel(ui);
        }

        self.show_thread_context_menu(&ctx);
        self.show_delete_post_modal(&ctx);
        chat::show_profile_card(self, &ctx);
        self.show_create_chat(&ctx);
        self.show_add_members_modal(&ctx);
        self.show_emoji_picker(&ctx);
        self.show_custom_status_modal(&ctx);
        if self.image_viewer.is_some() {
            self.show_image_viewer(ui);
        }
        self.show_settings(&ctx);
        self.show_about(&ctx);
        self.show_file_picker(&ctx);
        self.show_untrusted_certificate_modal(&ctx);
        self.start_queued_image_loads();
        self.request_visible_presence();
        self.request_visible_custom_statuses();
        self.request_visible_reactor_names();
        self.handle_message_links(&ctx);
        self.start_custom_emoji_lookups();
        self.show_file_drop_overlay(&ctx);
    }

    pub(crate) fn on_exit(&mut self) {
        self.persist_settings();
        self.logout_on_exit();
    }
}

fn window_active(hidden: bool, viewport: (Option<bool>, Option<bool>)) -> bool {
    !hidden && viewport.0 == Some(true) && viewport.1 != Some(true)
}

#[cfg(test)]
#[path = "tests/app/mod.rs"]
mod tests;
