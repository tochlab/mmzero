use std::collections::HashSet;

use crate::custom_status::CustomStatusDisplay;
use crate::display;
use crate::images::ImageCache;
use crate::mattermost::{ChannelUnread, UserThread};
use crate::preview;
use crate::settings::{
    DEFAULT_FONT_SIZE, DEFAULT_NAV_WIDTH_PERCENT, MAX_PANEL_PERCENT, MIN_PANEL_PERCENT,
};
use crate::state::Action;
use crate::ui;

use super::{App, chat};

const MIN_NAV_WIDTH: f32 = 120.0;
const MAX_NAV_WIDTH: f32 = 220.0;

const ROW_AVATAR_SIZE: f32 = 32.0;
const ROW_AVATAR_RADIUS: u8 = 16;
const ROW_AVATAR_FONT_SIZE: f32 = 13.0;
const ROW_VERTICAL_PADDING: i8 = 3;

const DARK_TITLE_COLOR: egui::Color32 = egui::Color32::from_gray(200);

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(super) enum NavigationFilter {
    #[default]
    All,
    Favorites,
    Channels,
    Direct,
    Threads,
}

#[derive(Clone)]
struct ConversationBadge {
    text: String,
    personal: bool,
}

#[derive(Clone)]
struct ConversationRow {
    id: String,
    title: String,
    avatar: String,
    avatar_user_id: Option<String>,
    subtitle: ConversationSubtitle,
    timestamp: i64,
    badge: Option<ConversationBadge>,
    custom_status: Option<CustomStatusDisplay>,
    muted: bool,
    selected: bool,
    target: ConversationTarget,
}

pub(super) struct ConversationMenu {
    target: ConversationMenuTarget,
    pos: egui::Pos2,
    fresh: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConversationMenuTarget {
    Channel { channel_id: String, direct: bool },
    Thread { thread_id: String },
}

enum ConversationMenuChoice {
    SetFavorite { channel_id: String, favorite: bool },
    SetMuted { channel_id: String, muted: bool },
    LeaveChannel { channel_id: String },
    UnfollowThread { thread_id: String },
}

pub(super) struct NavigationMenu {
    target: NavigationTarget,
    pos: egui::Pos2,
    fresh: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NavigationTarget {
    Channels,
    Direct,
    Both,
}

impl NavigationTarget {
    fn for_filter(filter: NavigationFilter) -> Option<Self> {
        match filter {
            NavigationFilter::All => Some(Self::Both),
            NavigationFilter::Channels => Some(Self::Channels),
            NavigationFilter::Direct => Some(Self::Direct),
            NavigationFilter::Favorites | NavigationFilter::Threads => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CreateChatChoice {
    Channel,
    Direct,
}

enum CreateMenuResult {
    KeepOpen,
    Close,
    Create(CreateChatChoice),
}

#[derive(Clone, Default)]
struct ConversationSubtitle {
    author: String,
    text: String,
}

impl ConversationSubtitle {
    fn is_empty(&self) -> bool {
        self.author.is_empty() && self.text.is_empty()
    }

    fn plain(&self) -> String {
        match (self.author.is_empty(), self.text.is_empty()) {
            (true, _) => self.text.clone(),
            (false, true) => self.author.clone(),
            (false, false) => format!("{}: {}", self.author, self.text),
        }
    }

    fn layout_job(&self, style: &egui::Style, visuals: &egui::Visuals) -> egui::text::LayoutJob {
        let font_id = egui::TextStyle::Body.resolve(style);
        let weak = visuals.weak_text_color();
        let mut job = egui::text::LayoutJob::default();
        append_section(&mut job, &self.author, visuals.hyperlink_color, &font_id);
        if !self.author.is_empty() && !self.text.is_empty() {
            append_section(&mut job, ": ", weak, &font_id);
        }
        append_section(&mut job, &self.text, weak, &font_id);
        job
    }
}

fn append_section(
    job: &mut egui::text::LayoutJob,
    text: &str,
    color: egui::Color32,
    font_id: &egui::FontId,
) {
    if text.is_empty() {
        return;
    }
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font_id.clone(),
            color,
            ..Default::default()
        },
    );
}

fn conversation_title(
    title: &str,
    unread: bool,
    muted: bool,
    visuals: &egui::Visuals,
) -> egui::RichText {
    let label = if muted {
        format!("🔕 {title}")
    } else {
        title.to_owned()
    };
    let text = if unread {
        egui::RichText::new(label).strong()
    } else {
        egui::RichText::new(label)
    };
    if muted && !unread {
        text.color(visuals.weak_text_color())
    } else if visuals.dark_mode && !unread {
        text.color(DARK_TITLE_COLOR)
    } else {
        text
    }
}

#[derive(Clone)]
enum ConversationTarget {
    Channel { direct: bool },
    Thread(String),
}

#[derive(Debug, Default)]
struct ListKeys {
    open: Option<usize>,

    moved: bool,
}

fn conversation_list_id() -> egui::Id {
    egui::Id::unique("conversation-list-area")
}

fn navigation_panel_id(ctx: &egui::Context) -> egui::Id {
    ctx.viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new("navigation"))
}

pub(super) fn text_input_has_focus(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| {
        memory
            .focused()
            .is_some_and(|id| id != conversation_list_id())
    })
}

impl App {
    pub(super) fn show_navigation(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut rows = self.conversation_rows();
        let mut team_to_load = None;
        let mut channel_to_load = None;
        let mut thread_to_open = None;
        let mut load_more_threads = false;
        let mut reload_favorites = false;
        let mut unread_only_request = None;
        let mut menu_request = None;
        let mut create_menu_request = None;
        let window_width = ctx.content_rect().width();
        self.rescale_panels_on_window_resize(&ctx, window_width);
        let panel_width = navigation_panel_width(window_width, self.settings.nav_width_percent);
        let default_width = panel_width.default;
        let selected_team = self.state.selected_team.clone();
        let teams = self.state.teams.clone();
        let filter = self.navigation_filter;
        let mut images = std::mem::take(&mut self.images);
        let mut presence = std::mem::take(&mut self.state.presence);
        let mut custom_statuses = std::mem::take(&mut self.state.custom_statuses);
        let load_images = self.image_viewer.is_none();

        let panel = egui::Panel::left("navigation")
            .resizable(true)
            .default_size(default_width)
            .min_size(panel_width.minimum)
            .max_size(panel_width.maximum)
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);

                ui.horizontal(|ui| {
                    let menu_outcome = self.show_menu_button(ui);
                    if let Some(action) = menu_outcome.action {
                        self.pending_menu_action = Some(action);
                    }
                    if menu_outcome.refresh_status {
                        self.pending_status_refresh = true;
                    }
                    if teams.len() > 1 {
                        let selected_label = selected_team
                            .as_deref()
                            .and_then(|id| teams.iter().find(|team| team.id == id))
                            .map(display::team_label)
                            .unwrap_or("Select a team");
                        egui::ComboBox::from_id_salt("team-picker")
                            .selected_text(selected_label)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for team in &teams {
                                    let selected =
                                        selected_team.as_deref() == Some(team.id.as_str());
                                    if ui
                                        .selectable_label(selected, display::team_label(team))
                                        .clicked()
                                        && !selected
                                    {
                                        team_to_load = Some(team.id.clone());
                                    }
                                }
                            });
                    } else if let Some(team) = teams.first() {
                        ui.label(egui::RichText::new(display::team_label(team)).weak());
                    }
                });

                ui.add_space(6.0);
                if self.overlays.profile_card.is_none()
                    && self.overlays.navigation_menu.is_none()
                    && ui::keyboard_available(ui)
                    && search_shortcut_pressed(ui.ctx())
                {
                    self.focus_search = true;

                    self.overlays.thread_menu = None;
                    self.overlays.profile_card = None;
                }
                ui.horizontal(|ui| {
                    let icon_size = ui.spacing().interact_size.y;
                    let spacing = ui.spacing().item_spacing.x;
                    let field_width =
                        (ui.available_width() - icon_size * 2.0 - spacing * 2.0).max(1.0);
                    let (unread_rect, unread_response) = ui.allocate_exact_size(
                        egui::vec2(icon_size, icon_size),
                        egui::Sense::click(),
                    );
                    let unread_response = unread_response
                        .on_hover_text("Show only unread channels and direct messages");
                    if ui.is_rect_visible(unread_rect) {
                        let visuals = ui
                            .style()
                            .interact_selectable(&unread_response, self.settings.unread_only);
                        if self.settings.unread_only || unread_response.hovered() {
                            ui.painter().rect_filled(
                                unread_rect,
                                visuals.corner_radius,
                                visuals.weak_bg_fill,
                            );
                        }
                        paint_unread_filter_icon(
                            ui.painter(),
                            unread_rect,
                            ui.spacing().icon_width,
                            visuals.fg_stroke.color,
                        );
                    }
                    if unread_response.clicked() {
                        unread_only_request = Some(!self.settings.unread_only);
                    }
                    let search_response = ui.add(
                        egui::TextEdit::singleline(&mut self.navigation_search)
                            .id(egui::Id::unique("conversation-search"))
                            .hint_text("Search conversations")
                            .desired_width(field_width),
                    );
                    if search_response.changed() {
                        self.highlighted_conversation = None;
                    }
                    if search_response.has_focus()
                        && ui::keyboard_available(ui)
                        && ui.ctx().input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        })
                    {
                        if !self.navigation_search.is_empty() {
                            self.navigation_search.clear();
                            self.highlighted_conversation = None;
                        } else {
                            search_response.surrender_focus();
                        }
                    }
                    if self.focus_search {
                        self.focus_search = false;
                        search_response.request_focus();
                    }
                    let has_search = !self.navigation_search.is_empty();
                    let clear = ui.add_enabled(
                        has_search,
                        egui::Button::new("×")
                            .frame(false)
                            .min_size(egui::vec2(icon_size, icon_size)),
                    );
                    if clear.on_hover_text("Clear search").clicked() {
                        self.navigation_search.clear();
                        self.highlighted_conversation = None;
                        self.focus_search = false;
                        search_response.request_focus();
                    }
                });
                ui.add_space(5.0);
                let (channels_unread, direct_unread, threads_unread) = self.state.unread_counts();
                let favorites_unread = self.state.favorites_unread_count();
                ui.horizontal_wrapped(|ui| {
                    for (label, candidate, count) in [
                        (
                            "All",
                            NavigationFilter::All,
                            channels_unread + direct_unread,
                        ),
                        ("Favorites", NavigationFilter::Favorites, favorites_unread),
                        ("Channels", NavigationFilter::Channels, channels_unread),
                        ("Direct", NavigationFilter::Direct, direct_unread),
                        ("Threads", NavigationFilter::Threads, threads_unread),
                    ] {
                        let selected = filter == candidate;
                        let text = if count > 0 {
                            format!("{label} ({count})")
                        } else {
                            label.to_owned()
                        };
                        let response = ui.selectable_label(selected, egui::RichText::new(text));
                        if response.clicked() {
                            self.navigation_filter = candidate;
                            self.highlighted_conversation = None;
                            if candidate == NavigationFilter::Favorites {
                                reload_favorites = true;
                            }
                        }
                        if let Some(target) = NavigationTarget::for_filter(candidate)
                            && ui::keyboard_available(ui)
                            && let Some(pos) = chat::context_secondary_click(ui.ctx())
                            && response.rect.contains(pos)
                        {
                            create_menu_request = Some((target, pos));
                        }
                    }
                });
                ui.separator();

                rows.retain(|row| {
                    if !row_matches_filter(row, filter, &self.state.favorites.channels) {
                        return false;
                    }
                    if !self.settings.unread_only {
                        return true;
                    }
                    let channel_unread = match &row.target {
                        ConversationTarget::Channel { .. } => self.state.unread_for(&row.id),
                        ConversationTarget::Thread(_) => None,
                    };
                    let thread_unread = matches!(row.target, ConversationTarget::Thread(_))
                        && self
                            .state
                            .threads
                            .threads
                            .iter()
                            .find(|thread| thread.id == row.id)
                            .is_some_and(|thread| self.state.is_thread_unread_visible(thread));
                    unread_filter_matches(row, channel_unread, thread_unread)
                });
                let needle = self.navigation_search.trim().to_lowercase();
                if !needle.is_empty() {
                    rows.retain(|row| {
                        row.title.to_lowercase().contains(&needle)
                            || row.subtitle.plain().to_lowercase().contains(&needle)
                    });
                }

                let area = ui.available_rect_before_wrap();

                let list_area = ui.interact(area, conversation_list_id(), egui::Sense::click());
                if list_area.clicked() {
                    list_area.request_focus();
                }
                let list_focused = ui
                    .ctx()
                    .memory(|memory| memory.has_focus(conversation_list_id()));
                let profile_card_open = self.overlays.profile_card.is_some();
                let menu_open = self.overlays.conversation_menu.is_some()
                    || self.overlays.navigation_menu.is_some();
                let list_keys_active = !profile_card_open
                    && !menu_open
                    && ui::keyboard_available(ui)
                    && (list_focused
                        || (ui.rect_contains_pointer(area) && !text_input_has_focus(ui.ctx())));
                let keys = self.navigate_conversations(ui, &rows, list_keys_active);
                let key_scrolled = !profile_card_open
                    && !menu_open
                    && ui::keyboard_scroll_in(ui, area, area.height());
                let mut clicked_row = None;
                egui::ScrollArea::vertical()
                    .id_salt(("conversation-list", filter))
                    .auto_shrink([false, false])
                    .animated(!key_scrolled)
                    .show(ui, |ui| {
                        if rows.is_empty() {
                            ui.add_space(16.0);
                            ui.centered_and_justified(|ui| {
                                ui.label(navigation_empty_label(
                                    filter,
                                    self.state.threads.threads_loaded,
                                    self.state.favorites_loaded(),
                                    self.settings.unread_only,
                                    self.state.is_busy(),
                                    !self.navigation_search.trim().is_empty(),
                                ));
                            });
                        }
                        for (index, row) in rows.iter().enumerate() {
                            let cursor = self
                                .highlighted_conversation
                                .as_deref()
                                .is_some_and(|id| id == row.id);
                            let response = conversation_button(
                                ui,
                                row,
                                cursor,
                                &mut images,
                                &mut presence,
                                filter == NavigationFilter::Direct,
                                load_images,
                            );
                            if filter == NavigationFilter::Direct
                                && let Some(user_id) = row.avatar_user_id.as_deref()
                                && ui.clip_rect().intersects(response.rect)
                            {
                                custom_statuses.mark_visible(user_id);
                            }
                            if cursor && keys.moved {
                                response.scroll_to_me(None);
                            }
                            if ui::keyboard_available(ui)
                                && let Some(pos) = chat::context_secondary_click(ui.ctx())
                                && response.rect.contains(pos)
                                && ui.clip_rect().contains(pos)
                            {
                                let target = match &row.target {
                                    ConversationTarget::Channel { direct } => {
                                        ConversationMenuTarget::Channel {
                                            channel_id: row.id.clone(),
                                            direct: *direct,
                                        }
                                    }
                                    ConversationTarget::Thread(thread_id) => {
                                        ConversationMenuTarget::Thread {
                                            thread_id: thread_id.clone(),
                                        }
                                    }
                                };
                                menu_request = Some((target, pos));
                            }
                            if response.clicked() && !row.selected && !menu_open {
                                clicked_row = Some(index);
                            }
                        }
                        let row_to_open = clicked_row.or(keys.open);
                        if let Some(index) = row_to_open.filter(|index| !rows[*index].selected) {
                            let row = &rows[index];
                            self.highlighted_conversation = Some(row.id.clone());
                            match &row.target {
                                ConversationTarget::Channel { .. } => {
                                    channel_to_load = Some(row.id.clone());
                                }
                                ConversationTarget::Thread(thread_id) => {
                                    thread_to_open = self
                                        .state
                                        .threads
                                        .threads
                                        .iter()
                                        .find(|thread| thread.id == *thread_id)
                                        .cloned();
                                }
                            }
                        }
                        if filter == NavigationFilter::Threads
                            && self.state.threads.threads_has_more
                        {
                            ui.add_space(4.0);
                            if ui.button("Show more threads").clicked() {
                                load_more_threads = true;
                            }
                        }
                    });
            });
        self.images = images;
        self.state.presence = presence;
        self.state.custom_statuses = custom_statuses;
        let resizing = ctx
            .read_response(navigation_panel_id(&ctx).with("__resize"))
            .is_some_and(|response| response.dragged());
        self.record_navigation_width(panel.response.rect.width(), window_width, resizing);

        if let Some((target, pos)) = create_menu_request {
            self.overlays.conversation_menu = None;
            self.overlays.thread_menu = None;
            self.overlays.profile_card = None;
            self.overlays.navigation_menu = Some(NavigationMenu {
                target,
                pos,
                fresh: true,
            });
        }
        if let Some((target, pos)) = menu_request {
            self.overlays.navigation_menu = None;
            self.overlays.conversation_menu = Some(ConversationMenu {
                target,
                pos,
                fresh: true,
            });
        }
        if let Some(choice) = self.show_conversation_menu(&ctx) {
            match choice {
                ConversationMenuChoice::SetFavorite {
                    channel_id,
                    favorite,
                } => {
                    self.handle_action(Action::SetChannelFavorite {
                        channel_id,
                        favorite,
                    });
                }
                ConversationMenuChoice::SetMuted { channel_id, muted } => {
                    self.handle_action(Action::SetChannelMuted { channel_id, muted });
                }
                ConversationMenuChoice::LeaveChannel { channel_id } => {
                    self.handle_action(Action::LeaveChannel { channel_id });
                }
                ConversationMenuChoice::UnfollowThread { thread_id } => {
                    self.handle_action(Action::SetThreadFollowing {
                        thread_id,
                        following: false,
                    });
                }
            }
        }
        if let Some(choice) = self.show_navigation_menu(&ctx) {
            match choice {
                CreateChatChoice::Channel => self.open_create_channel(),
                CreateChatChoice::Direct => self.open_direct_picker(),
            }
        }

        if let Some(team_id) = team_to_load {
            self.handle_action(Action::LoadChannels(team_id));
        }
        if load_more_threads {
            self.handle_action(Action::LoadMoreThreads);
        }
        if reload_favorites {
            self.handle_action(Action::LoadFavorites);
        }
        if let Some(unread_only) = unread_only_request {
            self.set_unread_only(unread_only);
        }
        if let Some(channel_id) = channel_to_load {
            self.overlays.profile_card = None;
            self.focus_composer = true;
            self.handle_action(Action::LoadPosts(channel_id));
        }
        if let Some(thread) = thread_to_open {
            self.overlays.profile_card = None;
            self.focus_composer = true;
            self.open_thread(thread);
        }
    }

    pub(super) fn set_unread_only(&mut self, unread_only: bool) {
        if self.settings.unread_only == unread_only {
            return;
        }
        self.settings.unread_only = unread_only;
        self.persist_settings();
    }

    fn show_conversation_menu(&mut self, ctx: &egui::Context) -> Option<ConversationMenuChoice> {
        let menu = self.overlays.conversation_menu.as_mut()?;
        let target = menu.target.clone();
        let pos = menu.pos;
        let fresh = std::mem::replace(&mut menu.fresh, false);
        let muted = match &target {
            ConversationMenuTarget::Channel { channel_id, .. } => {
                if !self.state.is_known_channel(channel_id) {
                    self.overlays.conversation_menu = None;
                    return None;
                }
                self.state.is_channel_muted(channel_id)
            }
            ConversationMenuTarget::Thread { thread_id } => {
                if !self.state.is_thread_followed(thread_id) {
                    self.overlays.conversation_menu = None;
                    return None;
                }
                false
            }
        };
        let pending = match &target {
            ConversationMenuTarget::Channel { channel_id, .. } => {
                self.state.unread.pending_mute.contains(channel_id)
            }
            ConversationMenuTarget::Thread { thread_id } => {
                self.state.is_thread_follow_pending(thread_id)
            }
        };
        let (favorite, favorite_pending) = match &target {
            ConversationMenuTarget::Channel { channel_id, .. } => (
                self.state.is_favorite_channel(channel_id),
                self.state.is_channel_favorite_pending(channel_id),
            ),
            ConversationMenuTarget::Thread { .. } => (false, false),
        };
        let leave_pending = match &target {
            ConversationMenuTarget::Channel { channel_id, .. } => {
                self.state.is_channel_leave_pending(channel_id)
            }
            ConversationMenuTarget::Thread { .. } => false,
        };
        let mut action = None;
        let rect = chat::show_context_menu(
            ctx,
            "conversation-context-menu",
            pos,
            [ctx.global_style().spacing.menu_width, 60.0],
            |ui| {
                ui.set_min_width(180.0);
                match &target {
                    ConversationMenuTarget::Channel { channel_id, direct } => {
                        let favorite_label = if favorite {
                            "Remove from Favorites"
                        } else {
                            "Add to Favorites"
                        };
                        if ui
                            .add_enabled(!favorite_pending, egui::Button::new(favorite_label))
                            .clicked()
                        {
                            action = Some(ConversationMenuChoice::SetFavorite {
                                channel_id: channel_id.clone(),
                                favorite: !favorite,
                            });
                        }
                        let label = match (direct, muted) {
                            (true, false) => "Mute conversation",
                            (true, true) => "Unmute conversation",
                            (false, false) => "Mute channel",
                            (false, true) => "Unmute channel",
                        };
                        if ui.add_enabled(!pending, egui::Button::new(label)).clicked() {
                            action = Some(ConversationMenuChoice::SetMuted {
                                channel_id: channel_id.clone(),
                                muted: !muted,
                            });
                        }
                        if !direct
                            && ui
                                .add_enabled(!leave_pending, egui::Button::new("Leave channel"))
                                .clicked()
                        {
                            action = Some(ConversationMenuChoice::LeaveChannel {
                                channel_id: channel_id.clone(),
                            });
                        }
                    }
                    ConversationMenuTarget::Thread { thread_id } => {
                        if ui
                            .add_enabled(!pending, egui::Button::new("Unfollow thread"))
                            .clicked()
                        {
                            action = Some(ConversationMenuChoice::UnfollowThread {
                                thread_id: thread_id.clone(),
                            });
                        }
                    }
                }
            },
        );
        let dismissed = chat::context_menu_dismissed(ctx, rect, fresh);
        if action.is_some() {
            self.overlays.conversation_menu = None;
            return action;
        }
        if dismissed {
            self.overlays.conversation_menu = None;
        }
        None
    }

    fn show_navigation_menu(&mut self, ctx: &egui::Context) -> Option<CreateChatChoice> {
        let result = {
            let menu = self.overlays.navigation_menu.as_mut()?;
            create_chat_menu(ctx, menu)
        };
        match result {
            CreateMenuResult::KeepOpen => None,
            CreateMenuResult::Close => {
                self.overlays.navigation_menu = None;
                None
            }
            CreateMenuResult::Create(target) => {
                self.overlays.navigation_menu = None;
                Some(target)
            }
        }
    }

    fn navigate_conversations(
        &mut self,
        ui: &egui::Ui,
        rows: &[ConversationRow],
        active: bool,
    ) -> ListKeys {
        let mut keys = ListKeys::default();
        if !active {
            return keys;
        }
        ui.ctx().input_mut(|input| {
            let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            if up || down {
                keys.moved = true;
                self.highlighted_conversation = next_selection_index(
                    cursor_index(&self.highlighted_conversation, rows),
                    rows.len(),
                    up,
                )
                .map(|index| rows[index].id.clone());
            }

            let cursor = cursor_index(&self.highlighted_conversation, rows);
            if cursor.is_some() && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                keys.open = cursor;
            }
        });
        keys
    }

    fn conversation_rows(&self) -> Vec<ConversationRow> {
        build_conversation_rows(&self.state, &self.previews, self.settings.unread_on_top)
    }

    fn record_navigation_width(&mut self, width: f32, window_width: f32, user_resized: bool) {
        self.settings.nav_width_percent = navigation_percent_after_drag(
            self.settings.nav_width_percent,
            width,
            window_width,
            user_resized,
        );
    }

    fn rescale_panels_on_window_resize(&mut self, ctx: &egui::Context, window_width: f32) {
        if !window_width.is_finite() || window_width <= 0.0 {
            return;
        }
        if self.last_window_width > 0.0 && (window_width - self.last_window_width).abs() > 0.5 {
            let id = navigation_panel_id(ctx);
            ctx.data_mut(|data| {
                data.remove::<egui::containers::panel::PanelState>(id);
            });
        }
        self.last_window_width = window_width;
    }
}

fn build_conversation_rows(
    state: &crate::state::AppState,
    previews: &crate::preview::PreviewCache,
    unread_on_top: bool,
) -> Vec<ConversationRow> {
    let mut rows = state
        .channels
        .iter()
        .map(|channel| (channel, false))
        .chain(state.direct_channels.iter().map(|channel| (channel, true)))
        .map(|(channel, direct)| {
            let title = state.channel_label(&channel.id).to_owned();
            let preview = previews.get(&channel.id);
            let subtitle = preview
                .map(|preview| {
                    let author = if preview.user_id == state.current_user_id().unwrap_or("") {
                        "You".to_owned()
                    } else {
                        preview.username.clone()
                    };
                    ConversationSubtitle {
                        author,
                        text: message_preview(&preview.message),
                    }
                })
                .filter(|subtitle| !subtitle.is_empty())
                .unwrap_or_else(|| ConversationSubtitle {
                    text: match channel.channel_type.as_str() {
                        "D" => "Direct message".to_owned(),
                        "G" => "Group chat".to_owned(),
                        _ => "Channel".to_owned(),
                    },
                    ..ConversationSubtitle::default()
                });
            let avatar_user_id = direct_avatar_user_id(channel, state.current_user_id());
            let custom_status = avatar_user_id
                .as_deref()
                .and_then(|user_id| state.custom_statuses.get(user_id))
                .and_then(|custom| CustomStatusDisplay::new(custom, &state.custom_emoji));
            ConversationRow {
                id: channel.id.clone(),
                avatar: crate::avatar::text(&title),
                avatar_user_id,
                title,
                subtitle,
                timestamp: channel.root_activity_timestamp(),
                badge: state
                    .unread_for(&channel.id)
                    .and_then(|unread| unread_badge(unread, channel.channel_type == "D")),
                custom_status,
                muted: state.is_channel_muted(&channel.id),
                selected: state.thread.selected_thread.is_none()
                    && state.selected_channel.as_deref() == Some(channel.id.as_str()),
                target: ConversationTarget::Channel { direct },
            }
        })
        .collect::<Vec<_>>();

    rows.extend(state.threads.threads.iter().map(|thread| {
        let channel = state.channel_label(&thread.post.channel_id);

        let prompt = message_preview(preview::summary(&thread.post));
        let title = if prompt.is_empty() {
            if channel.is_empty() {
                "Untitled".to_owned()
            } else {
                channel.to_owned()
            }
        } else {
            prompt
        };
        let subtitle = ConversationSubtitle {
            author: thread.post.username.to_string(),
            text: String::new(),
        };
        ConversationRow {
            id: thread.id.clone(),
            avatar: crate::avatar::text(&thread.post.username),
            avatar_user_id: None,
            title,
            subtitle,
            timestamp: thread.last_reply_at.max(thread.post.create_at),
            badge: thread_badge(
                thread,
                state.is_thread_unread_visible(thread),
                state.is_one_to_one_channel(&thread.post.channel_id),
            ),
            custom_status: None,
            muted: false,
            selected: state.thread.selected_thread.as_deref() == Some(thread.id.as_str()),
            target: ConversationTarget::Thread(thread.id.clone()),
        }
    }));
    if unread_on_top {
        rows.sort_by_cached_key(|row| {
            (
                row.badge.is_none(),
                std::cmp::Reverse(row.timestamp),
                row.title.to_lowercase(),
            )
        });
    } else {
        rows.sort_by_cached_key(|row| (std::cmp::Reverse(row.timestamp), row.title.to_lowercase()));
    }
    rows
}

fn create_chat_menu(ctx: &egui::Context, menu: &mut NavigationMenu) -> CreateMenuResult {
    let fresh = std::mem::replace(&mut menu.fresh, false);
    let target = menu.target;
    let pos = menu.pos;
    let mut chosen = None;
    let rect = chat::show_context_menu(
        ctx,
        "create-chat-menu",
        pos,
        [ctx.global_style().spacing.menu_width, 60.0],
        |ui| {
            ui.set_min_width(200.0);
            if matches!(target, NavigationTarget::Channels | NavigationTarget::Both)
                && ui.button("Create channel…").clicked()
            {
                chosen = Some(CreateChatChoice::Channel);
            }
            if matches!(target, NavigationTarget::Direct | NavigationTarget::Both)
                && ui.button("Start direct message…").clicked()
            {
                chosen = Some(CreateChatChoice::Direct);
            }
        },
    );
    if let Some(target) = chosen {
        return CreateMenuResult::Create(target);
    }
    if chat::context_menu_dismissed(ctx, rect, fresh) {
        CreateMenuResult::Close
    } else {
        CreateMenuResult::KeepOpen
    }
}

fn conversation_button(
    ui: &mut egui::Ui,
    row: &ConversationRow,
    cursor: bool,
    images: &mut ImageCache,
    presence: &mut crate::state::PresenceState,
    show_custom_status: bool,
    load_images: bool,
) -> egui::Response {
    let body_size = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|font_id| font_id.size)
        .unwrap_or(DEFAULT_FONT_SIZE);
    let line_height = ui.text_style_height(&egui::TextStyle::Body);
    let avatar_size = ROW_AVATAR_SIZE.max(line_height * 2.0);
    let avatar_scale = avatar_size / ROW_AVATAR_SIZE;
    let avatar_radius = (f32::from(ROW_AVATAR_RADIUS) * avatar_scale)
        .round()
        .min(f32::from(u8::MAX)) as u8;
    let avatar_font_size = ROW_AVATAR_FONT_SIZE * avatar_scale;
    let meta_font_size = body_size * 11.0 / DEFAULT_FONT_SIZE;
    let mut status_tooltip: Option<(egui::Rect, String)> = None;
    let response = ui.push_id(("conversation-row", &row.id), |ui| {
        let background = ui.painter().add(egui::Shape::Noop);
        let response = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(8, ROW_VERTICAL_PADDING))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    if let Some(user_id) = row.avatar_user_id.as_deref() {
                        crate::avatar::user_avatar(
                            ui,
                            user_id,
                            &row.title,
                            avatar_size,
                            images,
                            presence,
                            load_images,
                        );
                    } else {
                        let accent = crate::avatar::color(&row.id);
                        egui::Frame::new()
                            .fill(accent)
                            .corner_radius(egui::CornerRadius::same(avatar_radius))
                            .inner_margin(egui::Margin::same(0))
                            .show(ui, |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(avatar_size, avatar_size),
                                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(&row.avatar)
                                                .color(egui::Color32::WHITE)
                                                .strong()
                                                .size(avatar_font_size),
                                        );
                                    },
                                );
                            });
                    }
                    let details_width = ui.available_width().max(0.0);
                    let details_height = avatar_size;
                    ui.allocate_ui_with_layout(
                        egui::vec2(details_width, details_height),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(details_width);
                            ui.allocate_ui_with_layout(
                                egui::vec2(details_width, line_height),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(display::format_timestamp_local(
                                            row.timestamp,
                                        ))
                                        .weak()
                                        .size(meta_font_size),
                                    );
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let status = show_custom_status
                                                .then_some(row.custom_status.as_ref())
                                                .flatten()
                                                .filter(|status| status.emoji.is_some());
                                            let status_size =
                                                (line_height * 0.85).clamp(12.0, 20.0);
                                            let spacing = ui.spacing().item_spacing.x;
                                            let font_id = egui::TextStyle::Body.resolve(ui.style());
                                            let badge_width = row
                                                .badge
                                                .as_ref()
                                                .map(|badge| {
                                                    let color = unread_badge_color(
                                                        ui.visuals(),
                                                        badge.personal,
                                                    );
                                                    ui.painter()
                                                        .layout_no_wrap(
                                                            badge.text.clone(),
                                                            font_id.clone(),
                                                            color,
                                                        )
                                                        .size()
                                                        .x
                                                })
                                                .unwrap_or(0.0);
                                            let mut reserved = badge_width;
                                            if status.is_some() {
                                                reserved += status_size + spacing;
                                            }
                                            if row.badge.is_some() {
                                                reserved += spacing;
                                            }
                                            let title_width =
                                                (ui.available_width() - reserved).max(0.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(title_width, line_height),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    let title = conversation_title(
                                                        &row.title,
                                                        row.badge.is_some(),
                                                        row.muted,
                                                        ui.visuals(),
                                                    );
                                                    ui.add(egui::Label::new(title).truncate());
                                                },
                                            );
                                            if let Some(badge) = row.badge.as_ref() {
                                                let color = unread_badge_color(
                                                    ui.visuals(),
                                                    badge.personal,
                                                );
                                                ui.label(
                                                    egui::RichText::new(&badge.text)
                                                        .strong()
                                                        .color(color),
                                                );
                                            }
                                            if let Some(status) = status {
                                                if let Some(response) =
                                                    status.emoji_response(ui, status_size)
                                                    && !status.tooltip.trim().is_empty()
                                                {
                                                    status_tooltip = Some((
                                                        response.rect,
                                                        status.tooltip.clone(),
                                                    ));
                                                }
                                                status.request_expiry_repaint(ui.ctx());
                                            }
                                        },
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(details_width, line_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let job = row.subtitle.layout_job(ui.style(), ui.visuals());
                                    ui.add(egui::Label::new(job).truncate());
                                },
                            );
                        },
                    );
                });
            })
            .response
            .interact(egui::Sense::click());

        let (fill, stroke) = if row.selected {
            (ui.visuals().selection.bg_fill, egui::Stroke::NONE)
        } else if cursor {
            (
                ui.visuals().selection.bg_fill.gamma_multiply(0.45),
                ui.visuals().selection.stroke,
            )
        } else if response.hovered() {
            (
                ui.visuals().widgets.hovered.weak_bg_fill,
                egui::Stroke::NONE,
            )
        } else {
            (egui::Color32::TRANSPARENT, egui::Stroke::NONE)
        };
        ui.painter().set(
            background,
            egui::epaint::RectShape::new(
                response.rect,
                egui::CornerRadius::same(8),
                fill,
                stroke,
                egui::epaint::StrokeKind::Inside,
            ),
        );
        response
    });
    let response = response.inner;
    if let Some((rect, tooltip)) = status_tooltip
        && response.hovered()
        && ui.rect_contains_pointer(rect)
    {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            response.layer_id,
            response.id.with("custom-status-tooltip"),
            rect,
        )
        .show(|ui| {
            ui.label(tooltip);
        });
    }
    response
}

fn direct_avatar_user_id(
    channel: &crate::mattermost::Channel,
    current_user_id: Option<&str>,
) -> Option<String> {
    if channel.channel_type != "D" {
        return None;
    }
    current_user_id
        .and_then(|current_user_id| channel.peer_id(current_user_id))
        .map(str::to_owned)
}

fn paint_unread_filter_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    icon_width: f32,
    color: egui::Color32,
) {
    let center = rect.center();
    let bar_height = 2.0;
    let gap = 3.0;
    let widths = [icon_width, icon_width * 0.64, icon_width * 0.28];
    let total_height = bar_height * widths.len() as f32 + gap * (widths.len() - 1) as f32;
    let mut y = center.y - total_height / 2.0;
    for width in widths {
        let bar = egui::Rect::from_min_size(
            egui::pos2(center.x - width / 2.0, y),
            egui::vec2(width, bar_height),
        );
        painter.rect_filled(bar, egui::CornerRadius::same(1), color);
        y += bar_height + gap;
    }
}

fn unread_filter_matches(
    row: &ConversationRow,
    channel_unread: Option<ChannelUnread>,
    thread_unread: bool,
) -> bool {
    match row.target {
        ConversationTarget::Channel { .. } => channel_unread.is_some_and(ChannelUnread::is_unread),
        ConversationTarget::Thread(_) => thread_unread,
    }
}

fn row_matches_filter(
    row: &ConversationRow,
    filter: NavigationFilter,
    favorites: &HashSet<String>,
) -> bool {
    match filter {
        NavigationFilter::All => matches!(row.target, ConversationTarget::Channel { .. }),
        NavigationFilter::Favorites => {
            matches!(row.target, ConversationTarget::Channel { .. }) && favorites.contains(&row.id)
        }
        NavigationFilter::Channels => {
            matches!(row.target, ConversationTarget::Channel { direct: false })
        }
        NavigationFilter::Direct => {
            matches!(row.target, ConversationTarget::Channel { direct: true })
        }
        NavigationFilter::Threads => matches!(row.target, ConversationTarget::Thread(_)),
    }
}

fn cursor_index(highlighted: &Option<String>, rows: &[ConversationRow]) -> Option<usize> {
    highlighted
        .as_deref()
        .and_then(|id| rows.iter().position(|row| row.id == id))
}

pub(super) fn next_selection_index(
    current: Option<usize>,
    count: usize,
    up: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match current {
        None if up => Some(count - 1),
        None => Some(0),
        Some(index) => {
            if up {
                Some(index.saturating_sub(1))
            } else {
                Some((index + 1).min(count - 1))
            }
        }
    }
}

fn search_shortcut_pressed(ctx: &egui::Context) -> bool {
    if text_input_has_focus(ctx) || ctx.any_popup_open() {
        return false;
    }
    ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::COMMAND, egui::Key::F) {
            return true;
        }
        input.consume_key(egui::Modifiers::NONE, egui::Key::Slash)
    })
}

fn navigation_empty_label(
    filter: NavigationFilter,
    threads_loaded: bool,
    favorites_loaded: bool,
    unread_only: bool,
    busy: bool,
    has_search: bool,
) -> &'static str {
    if busy {
        return match filter {
            NavigationFilter::Threads if !threads_loaded => "Loading threads…",
            NavigationFilter::Favorites if !favorites_loaded => "Loading favorites…",
            _ => "Loading…",
        };
    }
    if has_search {
        return "Nothing found";
    }
    if unread_only {
        return match filter {
            NavigationFilter::Threads if !threads_loaded => "Loading threads…",
            NavigationFilter::Favorites if !favorites_loaded => "Loading favorites…",
            NavigationFilter::Threads => "No unread threads",
            _ => "No unread messages",
        };
    }
    match filter {
        NavigationFilter::Threads if !threads_loaded => "Loading threads…",
        NavigationFilter::Threads => "No threads yet",
        NavigationFilter::Favorites if !favorites_loaded => "Loading favorites…",
        NavigationFilter::Favorites => "No favorites yet",
        NavigationFilter::Direct => "No direct conversations yet",
        NavigationFilter::Channels => "No channels yet",
        NavigationFilter::All => "Nothing here yet",
    }
}

fn unread_badge_parts(mentions: i64, unread: bool, personal: bool) -> Option<ConversationBadge> {
    if !unread {
        return None;
    }
    Some(ConversationBadge {
        text: if mentions > 0 {
            format!("@{mentions}")
        } else {
            "●".to_owned()
        },
        personal: personal || mentions > 0,
    })
}

fn unread_badge_color(visuals: &egui::Visuals, personal: bool) -> egui::Color32 {
    if !personal {
        return visuals.selection.stroke.color;
    }
    if visuals.dark_mode {
        egui::Color32::from_rgb(92, 205, 125)
    } else {
        egui::Color32::from_rgb(22, 130, 62)
    }
}

fn thread_badge(thread: &UserThread, unread: bool, personal: bool) -> Option<ConversationBadge> {
    unread_badge_parts(thread.unread_mentions, unread, personal)
}

fn message_preview(message: &str) -> String {
    preview::first_line(message, 160)
}

fn unread_badge(unread: ChannelUnread, personal: bool) -> Option<ConversationBadge> {
    unread_badge_parts(unread.mention_count, unread.is_unread(), personal)
}

fn panel_percent(width: f32, window_width: f32) -> Option<f32> {
    if !width.is_finite() || !window_width.is_finite() || window_width <= 0.0 {
        return None;
    }
    let percent = ((width / window_width) * 100.0).clamp(MIN_PANEL_PERCENT, MAX_PANEL_PERCENT);
    Some((percent * 10.0).round() / 10.0)
}

fn navigation_percent_after_drag(
    current: f32,
    width: f32,
    window_width: f32,
    user_resized: bool,
) -> f32 {
    if user_resized {
        panel_percent(width, window_width).unwrap_or(current)
    } else {
        current
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct NavigationPanelWidth {
    default: f32,
    minimum: f32,
    maximum: f32,
}

fn navigation_panel_width(window_width: f32, preferred_percent: f32) -> NavigationPanelWidth {
    let window_width = if window_width.is_finite() && window_width > 0.0 {
        window_width
    } else {
        1180.0
    };
    let preferred_percent = if preferred_percent.is_finite() {
        preferred_percent.clamp(MIN_PANEL_PERCENT, MAX_PANEL_PERCENT)
    } else {
        DEFAULT_NAV_WIDTH_PERCENT
    };

    let minimum = (window_width * 0.28)
        .clamp(MIN_NAV_WIDTH, MAX_NAV_WIDTH)
        .min(window_width);
    let maximum = (window_width * 0.48).max(minimum).min(window_width);
    let default = (window_width * preferred_percent / 100.0).clamp(minimum, maximum);
    NavigationPanelWidth {
        default,
        minimum,
        maximum,
    }
}

#[cfg(test)]
#[path = "navigation/tests.rs"]
mod tests;
