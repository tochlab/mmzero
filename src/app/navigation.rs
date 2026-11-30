use std::collections::HashSet;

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
struct ConversationRow {
    id: String,
    title: String,
    avatar: String,
    avatar_user_id: Option<String>,
    subtitle: ConversationSubtitle,
    timestamp: i64,
    badge: Option<String>,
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
        let load_images = self.image_viewer.is_none();

        let panel = egui::Panel::left("navigation")
            .resizable(true)
            .default_size(default_width)
            .min_size(panel_width.minimum)
            .max_size(panel_width.maximum)
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);

                ui.horizontal(|ui| {
                    if let Some(action) = self.show_menu_button(ui) {
                        self.pending_menu_action = Some(action);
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
                    let control_width = ui.spacing().interact_size.x;
                    let icon_size = ui.spacing().interact_size.y;
                    let spacing = ui.spacing().item_spacing.x;
                    let field_width =
                        (ui.available_width() - control_width - icon_size - spacing * 2.0).max(1.0);
                    let (unread_rect, unread_response) = ui.allocate_exact_size(
                        egui::vec2(icon_size, icon_size),
                        egui::Sense::click(),
                    );
                    let unread_response = unread_response
                        .on_hover_text("Show only unread channels and direct messages");
                    unread_response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            self.unread_only,
                            "Unread messages",
                        )
                    });
                    if ui.is_rect_visible(unread_rect) {
                        let visuals = ui
                            .style()
                            .interact_selectable(&unread_response, self.unread_only);
                        if self.unread_only || unread_response.hovered() {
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
                        unread_only_request = Some(!self.unread_only);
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
                    if self.focus_search {
                        self.focus_search = false;
                        search_response.request_focus();
                    }
                    if self.navigation_search.is_empty() {
                        ui.add_space(control_width);
                    } else {
                        let control_height = ui.spacing().interact_size.y;
                        let clear = ui
                            .add_sized(
                                [control_width, control_height],
                                egui::Button::new("×").frame(false),
                            )
                            .on_hover_text("Clear search");
                        if clear.clicked() {
                            self.navigation_search.clear();
                            self.highlighted_conversation = None;
                            self.focus_search = false;
                            search_response.request_focus();
                        }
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
                    if !self.unread_only {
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
                                    self.unread_only,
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
                            let response =
                                conversation_button(ui, row, cursor, &mut images, load_images);
                            if cursor && keys.moved {
                                response.scroll_to_me(None);
                            }
                            if ui::keyboard_available(ui)
                                && let Some(pos) = chat::context_secondary_click(ui.ctx())
                                && response.rect.contains(pos)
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
        if self.unread_only == unread_only {
            return;
        }
        self.unread_only = unread_only;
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
        let mut action = None;
        let area = egui::Area::new(egui::Id::unique("conversation-context-menu"))
            .kind(egui::UiKind::Menu)
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .default_size([ctx.global_style().spacing.menu_width, 60.0])
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        ui.set_min_width(180.0);
                        match &target {
                            ConversationMenuTarget::Channel { channel_id, direct } => {
                                let favorite_label = if favorite {
                                    "Remove from Favorites"
                                } else {
                                    "Add to Favorites"
                                };
                                if ui
                                    .add_enabled(
                                        !favorite_pending,
                                        egui::Button::new(favorite_label),
                                    )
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
                    });
                });
            });
        let click_pos = ctx
            .input(|input| {
                input
                    .pointer
                    .any_click()
                    .then(|| input.pointer.interact_pos())
                    .flatten()
            })
            .or_else(|| chat::context_secondary_click(ctx));
        let clicked_outside =
            !fresh && click_pos.is_some_and(|pos| !area.response.rect.contains(pos));
        let escaped =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if action.is_some() {
            self.overlays.conversation_menu = None;
            return action;
        }
        if clicked_outside || escaped {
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
        let mut rows = self
            .state
            .channels
            .iter()
            .map(|channel| (channel, false))
            .chain(
                self.state
                    .direct_channels
                    .iter()
                    .map(|channel| (channel, true)),
            )
            .map(|(channel, direct)| {
                let title = self.state.channel_label(&channel.id).to_owned();
                let preview = self.previews.get(&channel.id);
                let subtitle = preview
                    .map(|preview| {
                        let author =
                            if preview.user_id == self.state.current_user_id().unwrap_or("") {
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
                let avatar_user_id = direct_avatar_user_id(channel, self.state.current_user_id());
                ConversationRow {
                    id: channel.id.clone(),
                    avatar: crate::avatar::text(&title),
                    avatar_user_id,
                    title,
                    subtitle,

                    timestamp: if self.navigation_filter == NavigationFilter::All {
                        channel.sort_timestamp()
                    } else {
                        channel.recent_activity_timestamp()
                    },
                    badge: self.state.unread_for(&channel.id).and_then(unread_badge),
                    muted: self.state.is_channel_muted(&channel.id),
                    selected: self.state.thread.selected_thread.is_none()
                        && self.state.selected_channel.as_deref() == Some(channel.id.as_str()),
                    target: ConversationTarget::Channel { direct },
                }
            })
            .collect::<Vec<_>>();

        rows.extend(self.state.threads.threads.iter().map(|thread| {
            let channel = self.state.channel_label(&thread.post.channel_id);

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
                badge: thread_badge(thread, self.state.is_thread_unread_visible(thread)),
                muted: false,
                selected: self.state.thread.selected_thread.as_deref() == Some(thread.id.as_str()),
                target: ConversationTarget::Thread(thread.id.clone()),
            }
        }));
        rows.sort_by_key(|row| std::cmp::Reverse(row.timestamp));
        rows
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

fn create_chat_menu(ctx: &egui::Context, menu: &mut NavigationMenu) -> CreateMenuResult {
    let fresh = std::mem::replace(&mut menu.fresh, false);
    let target = menu.target;
    let pos = menu.pos;
    let mut chosen = None;
    let area = egui::Area::new(egui::Id::unique("create-chat-menu"))
        .kind(egui::UiKind::Menu)
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .default_size([ctx.global_style().spacing.menu_width, 60.0])
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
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
                });
            });
        });
    if let Some(target) = chosen {
        return CreateMenuResult::Create(target);
    }
    let click_pos = ctx
        .input(|input| {
            input
                .pointer
                .any_click()
                .then(|| input.pointer.interact_pos())
                .flatten()
        })
        .or_else(|| chat::context_secondary_click(ctx));
    let clicked_outside = !fresh && click_pos.is_some_and(|pos| !area.response.rect.contains(pos));
    let escaped =
        ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if clicked_outside || escaped {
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
                                    if let Some(badge) = row.badge.as_deref() {
                                        ui.label(
                                            egui::RichText::new(badge)
                                                .strong()
                                                .color(ui.visuals().selection.stroke.color),
                                        );
                                    }

                                    ui.with_layout(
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
    response.inner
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
        NavigationFilter::Favorites => {
            matches!(row.target, ConversationTarget::Channel { .. }) && favorites.contains(&row.id)
        }
        _ => navigation_filter_matches(&row.target, filter),
    }
}

fn navigation_filter_matches(target: &ConversationTarget, filter: NavigationFilter) -> bool {
    match filter {
        NavigationFilter::All => matches!(target, ConversationTarget::Channel { .. }),
        NavigationFilter::Favorites => false,
        NavigationFilter::Channels => {
            matches!(target, ConversationTarget::Channel { direct: false })
        }
        NavigationFilter::Direct => matches!(target, ConversationTarget::Channel { direct: true }),
        NavigationFilter::Threads => matches!(target, ConversationTarget::Thread(_)),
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

fn unread_badge_parts(mentions: i64, unread: bool) -> Option<String> {
    if !unread {
        return None;
    }
    if mentions > 0 {
        Some(format!("@{mentions}"))
    } else {
        Some("●".to_owned())
    }
}

fn thread_badge(thread: &UserThread, unread: bool) -> Option<String> {
    unread_badge_parts(thread.unread_mentions, unread)
}

fn message_preview(message: &str) -> String {
    preview::first_line(message, 160)
}

fn unread_badge(unread: ChannelUnread) -> Option<String> {
    unread_badge_parts(unread.mention_count, unread.is_unread())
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
mod tests {
    use super::*;
    use crate::ui::TestContextExt;

    #[test]
    fn create_menu_offers_the_actions_for_the_requested_tab() {
        fn collect(shape: &egui::epaint::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    labels.push(text.galley.text().to_owned());
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }

        fn labels(target: NavigationTarget) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut menu = NavigationMenu {
                target,
                pos: egui::pos2(20.0, 20.0),
                fresh: true,
            };
            let input = || egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_test_ui(input(), |ctx| {
                let _ = create_chat_menu(ctx, &mut menu);
            });
            let output = ctx.run_test_ui(input(), |ctx| {
                let _ = create_chat_menu(ctx, &mut menu);
            });
            let mut labels = Vec::new();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut labels);
            }
            labels
        }

        assert_eq!(labels(NavigationTarget::Channels), vec!["Create channel…"]);
        assert_eq!(
            labels(NavigationTarget::Direct),
            vec!["Start direct message…"]
        );
        assert_eq!(
            labels(NavigationTarget::Both),
            vec!["Create channel…", "Start direct message…"]
        );
    }

    #[test]
    fn tab_filters_map_to_their_creation_targets() {
        assert_eq!(
            NavigationTarget::for_filter(NavigationFilter::Channels),
            Some(NavigationTarget::Channels)
        );
        assert_eq!(
            NavigationTarget::for_filter(NavigationFilter::Direct),
            Some(NavigationTarget::Direct)
        );
        assert_eq!(
            NavigationTarget::for_filter(NavigationFilter::All),
            Some(NavigationTarget::Both)
        );
        assert_eq!(
            NavigationTarget::for_filter(NavigationFilter::Threads),
            None
        );
    }

    #[test]
    fn conversation_filters_keep_channels_directs_and_threads_separate() {
        let channel = ConversationTarget::Channel { direct: false };
        assert!(navigation_filter_matches(&channel, NavigationFilter::All));
        assert!(navigation_filter_matches(
            &channel,
            NavigationFilter::Channels
        ));
        assert!(!navigation_filter_matches(
            &channel,
            NavigationFilter::Direct
        ));
        assert!(!navigation_filter_matches(
            &channel,
            NavigationFilter::Threads
        ));

        let thread = ConversationTarget::Thread("thread".to_owned());
        assert!(
            !navigation_filter_matches(&thread, NavigationFilter::All),
            "threads must NOT appear in the \"All\" (All) tab"
        );
        assert!(navigation_filter_matches(
            &thread,
            NavigationFilter::Threads
        ));
        assert!(!navigation_filter_matches(
            &thread,
            NavigationFilter::Channels
        ));
        assert!(!navigation_filter_matches(
            &thread,
            NavigationFilter::Direct
        ));
    }

    #[test]
    fn direct_chat_avatars_use_the_other_participant() {
        let channel = |channel_type: &str| crate::mattermost::Channel {
            id: "channel".to_owned(),
            display_name: String::new(),
            name: "me__peer".to_owned(),
            channel_type: channel_type.to_owned(),
            last_post_at: 0,
            latest_post_at: 0,
            total_msg_count: 0,
            total_msg_count_root: None,
            peer_name: None,
            member_names: Vec::new(),
        };
        assert_eq!(
            direct_avatar_user_id(&channel("D"), Some("me")).as_deref(),
            Some("peer")
        );
        assert_eq!(
            direct_avatar_user_id(&channel("D"), Some("peer")).as_deref(),
            Some("me")
        );
        assert!(direct_avatar_user_id(&channel("G"), Some("me")).is_none());
        assert!(direct_avatar_user_id(&channel("O"), Some("me")).is_none());
        assert!(direct_avatar_user_id(&channel("D"), None).is_none());
    }

    #[test]
    fn channel_filter_does_not_hide_direct_message_from_all_list() {
        let direct_channel = ConversationTarget::Channel { direct: true };
        assert!(navigation_filter_matches(
            &direct_channel,
            NavigationFilter::All
        ));
        assert!(navigation_filter_matches(
            &direct_channel,
            NavigationFilter::Direct
        ));
        assert!(!navigation_filter_matches(
            &direct_channel,
            NavigationFilter::Channels
        ));
    }

    #[test]
    fn all_tab_uses_server_timestamp_while_channel_and_direct_tabs_use_recent_activity() {
        let channel = crate::mattermost::Channel {
            id: "channel".to_owned(),
            display_name: "channel".to_owned(),
            name: "channel".to_owned(),
            channel_type: "O".to_owned(),
            last_post_at: 10,
            latest_post_at: 20,
            total_msg_count: 0,
            total_msg_count_root: None,
            peer_name: None,
            member_names: Vec::new(),
        };
        assert_eq!(channel.sort_timestamp(), 10);
        assert_eq!(channel.recent_activity_timestamp(), 20);
    }

    #[test]
    fn conversation_avatar_uses_up_to_two_unicode_initials() {
        assert_eq!(crate::avatar::text("Alice Example"), "AE");
        assert_eq!(crate::avatar::text("Сергей Петров"), "СП");
        assert_eq!(crate::avatar::text(""), "?");
    }

    #[test]
    fn navigation_panel_bounds_never_exceed_the_window() {
        for window in [1180.0_f32, 800.0, 600.0, 400.0, 240.0, 140.0, 90.0, 40.0] {
            let width = navigation_panel_width(window, 21.0);
            assert!(width.minimum.is_finite() && width.minimum > 0.0);
            assert!(
                width.minimum <= window,
                "min width {} exceeds window {window}",
                width.minimum
            );
            assert!(width.minimum <= width.default);
            assert!(width.default <= width.maximum);
            assert!(
                width.maximum <= window,
                "max width {} exceeds window {window}",
                width.maximum
            );
        }
    }

    #[test]
    fn navigation_panel_respects_saved_width_when_window_is_wide() {
        let width = navigation_panel_width(1200.0, 30.0);
        assert_eq!(width.default, 360.0);
        assert!(width.default >= width.minimum);
        assert!(width.default <= width.maximum);
    }

    #[test]
    fn navigation_panel_keeps_content_inside_its_rectangle_when_narrow() {
        for window in [1180.0_f32, 600.0, 400.0, 240.0, 140.0, 90.0] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(window, 480.0));
            let bounds = navigation_panel_width(window, 21.0);
            let mut panel_frame_width = 0.0;
            let mut central_width = 0.0;
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run_test_ui(input, |ctx| {
                    let _ = egui::Panel::top("nav-test-header").show(ctx, |ui| ui.label("mmzero"));
                    let panel = egui::Panel::left("nav-test-panel")
                        .resizable(true)
                        .default_size(bounds.default)
                        .min_size(bounds.minimum)
                        .max_size(bounds.maximum)
                        .show(ctx, |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            ui.add(
                                egui::Label::new(egui::RichText::new(
                                    "Очень длинное название канала, которое не помещается в панель",
                                ))
                                .truncate(),
                            );
                        });
                    panel_frame_width = panel.response.rect.width();
                    egui::CentralPanel::default().show(ctx, |ui| {
                        central_width = ui.available_width();
                    });
                });
            }
            assert!(
                panel_frame_width <= bounds.default + 1.0,
                "content expanded the panel frame to {panel_frame_width} \
                 (requested {}) at window {window}",
                bounds.default
            );
            assert!(
                panel_frame_width <= window + 1.0,
                "panel frame {panel_frame_width} exceeded window {window}"
            );
            if window > panel_frame_width + 1.0 {
                assert!(
                    central_width > 0.0,
                    "central area collapsed at window {window}"
                );
            }
        }
    }

    #[test]
    fn selection_index_wraps_within_the_visible_list() {
        assert_eq!(next_selection_index(None, 0, false), None);
        assert_eq!(next_selection_index(None, 0, true), None);
        assert_eq!(next_selection_index(None, 3, false), Some(0));
        assert_eq!(next_selection_index(None, 3, true), Some(2));
        assert_eq!(next_selection_index(Some(0), 3, false), Some(1));
        assert_eq!(next_selection_index(Some(2), 3, false), Some(2));
        assert_eq!(next_selection_index(Some(2), 3, true), Some(1));
        assert_eq!(next_selection_index(Some(0), 3, true), Some(0));
    }

    #[test]
    fn empty_list_labels_distinguish_loading_search_and_per_filter_states() {
        use NavigationFilter as F;
        assert_eq!(
            navigation_empty_label(F::Threads, false, true, false, false, false),
            "Loading threads…"
        );
        assert_eq!(
            navigation_empty_label(F::Threads, true, true, false, false, false),
            "No threads yet"
        );
        assert_eq!(
            navigation_empty_label(F::Favorites, true, false, false, false, false),
            "Loading favorites…"
        );
        assert_eq!(
            navigation_empty_label(F::Favorites, true, true, false, false, false),
            "No favorites yet"
        );
        assert_eq!(
            navigation_empty_label(F::Direct, true, true, false, false, false),
            "No direct conversations yet"
        );
        assert_eq!(
            navigation_empty_label(F::Channels, true, true, false, false, false),
            "No channels yet"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, false, false, false),
            "Nothing here yet"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, false, true, false),
            "Loading…"
        );
        assert_eq!(
            navigation_empty_label(F::Threads, false, true, false, true, true),
            "Loading threads…"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, false, true, true),
            "Loading…"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, false, false, true),
            "Nothing found"
        );
        assert_eq!(
            navigation_empty_label(F::Threads, true, true, true, false, false),
            "No unread threads"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, true, false, false),
            "No unread messages"
        );
        assert_eq!(
            navigation_empty_label(F::Favorites, true, false, true, false, false),
            "Loading favorites…"
        );
        assert_eq!(
            navigation_empty_label(F::Threads, false, true, true, false, false),
            "Loading threads…"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, true, false, true),
            "Nothing found"
        );
    }

    #[test]
    fn search_shortcut_fires_only_without_focus_and_consumes_the_keys() {
        fn key(value: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
            egui::Event::Key {
                key: value,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let run = |events: Vec<egui::Event>, focus: bool| -> bool {
            let ctx = egui::Context::default();
            let mut edit = String::new();
            let mut pressed = false;
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.extend(events);
            let _ = ctx.run_test_ui(input, |ctx| {
                if focus {
                    let response = egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut edit).id(egui::Id::unique("foc")))
                    });
                    response.inner.request_focus();
                }
                pressed = search_shortcut_pressed(ctx);
            });
            pressed
        };
        assert!(run(
            vec![key(egui::Key::Slash, egui::Modifiers::NONE)],
            false
        ));
        assert!(run(
            vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
            false
        ));
        assert!(!run(
            vec![key(egui::Key::Slash, egui::Modifiers::NONE)],
            true
        ));
    }

    #[test]
    fn the_focused_conversation_list_is_not_text_input() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let input = || egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };

        let ctx = egui::Context::default();
        let mut list_focused_typing = None;
        let _ = ctx.run_test_ui(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let list = ui.interact(area, conversation_list_id(), egui::Sense::click());
                list.request_focus();
                list_focused_typing = Some(text_input_has_focus(ui.ctx()));
            });
        });
        assert_eq!(list_focused_typing, Some(false));

        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut text_focused_typing = None;
        let _ = ctx.run_test_ui(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut text))
                    .request_focus();
                text_focused_typing = Some(text_input_has_focus(ui.ctx()));
            });
        });
        assert_eq!(text_focused_typing, Some(true));

        let ctx = egui::Context::default();
        let mut focused_list_shortcut = None;
        let mut event_input = input();
        event_input.events.push(egui::Event::Key {
            key: egui::Key::Slash,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run_test_ui(event_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let list = ui.interact(area, conversation_list_id(), egui::Sense::click());
                list.request_focus();
                focused_list_shortcut = Some(search_shortcut_pressed(ui.ctx()));
            });
        });
        assert_eq!(focused_list_shortcut, Some(true));
    }

    #[test]
    fn navigation_panel_state_and_resize_handle_use_the_salted_id() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            ctx.run_test_ui(input, |ui| {
                let _ = egui::Panel::left("navigation")
                    .resizable(true)
                    .default_size(200.0)
                    .show(ui, |ui| ui.label("list"));
            });
        }

        let panel_id = navigation_panel_id(&ctx);
        assert!(
            egui::containers::panel::PanelState::load(&ctx, panel_id).is_some(),
            "panel state must be stored under the salted id"
        );
        assert!(
            ctx.read_response(panel_id.with("__resize")).is_some(),
            "the resize handle must be readable under the salted id"
        );
        assert!(
            egui::containers::panel::PanelState::load(&ctx, egui::Id::unique("navigation"))
                .is_none(),
            "a pre-hashed id must not be used for panel state"
        );
    }

    #[test]
    fn the_conversation_list_is_reachable_with_tab() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let run = |event: Option<egui::Event>| {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.extend(event);
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let area = ui.available_rect_before_wrap();
                    let _ = ui.interact(area, conversation_list_id(), egui::Sense::click());
                });
            });
        };
        run(None);
        run(Some(egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }));
        assert!(
            ctx.memory(|memory| memory.has_focus(conversation_list_id())),
            "Tab did not reach the conversation list"
        );
    }

    fn sample_row() -> ConversationRow {
        ConversationRow {
            id: "channel".to_owned(),
            title: "Общий канал".to_owned(),
            avatar: "ОК".to_owned(),
            avatar_user_id: None,
            subtitle: ConversationSubtitle {
                author: "alice".to_owned(),
                text: "последнее сообщение".to_owned(),
            },
            timestamp: 3_600_000,
            badge: Some("●".to_owned()),
            muted: false,
            selected: false,
            target: ConversationTarget::Channel { direct: false },
        }
    }

    #[test]
    fn the_unread_filter_matches_unread_channels_and_threads() {
        let row = sample_row();
        assert!(unread_filter_matches(
            &row,
            Some(ChannelUnread {
                msg_count: 1,
                ..ChannelUnread::default()
            }),
            false
        ));
        assert!(unread_filter_matches(
            &row,
            Some(ChannelUnread {
                mention_count: 1,
                ..ChannelUnread::default()
            }),
            false
        ));
        assert!(!unread_filter_matches(
            &row,
            Some(ChannelUnread::default()),
            false
        ));
        assert!(!unread_filter_matches(&row, None, false));

        let mut thread = sample_row();
        thread.target = ConversationTarget::Thread("root".to_owned());
        assert!(unread_filter_matches(&thread, None, true));
        assert!(!unread_filter_matches(&thread, None, false));
    }

    #[test]
    fn the_favorites_filter_matches_only_favorite_channels() {
        use NavigationFilter as F;

        let row = sample_row();
        let favorites = HashSet::from(["channel".to_owned()]);
        assert!(row_matches_filter(&row, F::Favorites, &favorites));
        assert!(!row_matches_filter(&row, F::Favorites, &HashSet::new()));

        let mut direct = sample_row();
        direct.id = "dm".to_owned();
        direct.target = ConversationTarget::Channel { direct: true };
        assert!(row_matches_filter(
            &direct,
            F::Favorites,
            &HashSet::from(["dm".to_owned()])
        ));

        let mut thread = sample_row();
        thread.id = "root".to_owned();
        thread.target = ConversationTarget::Thread("root".to_owned());
        assert!(!row_matches_filter(
            &thread,
            F::Favorites,
            &HashSet::from(["root".to_owned()])
        ));
    }

    #[test]
    fn hovering_a_row_paints_its_background() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let row = sample_row();
        let mut fills = Vec::new();
        for _ in 0..2 {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(60.0, 25.0)));
            let output = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut images = ImageCache::default();
                    let _ = conversation_button(ui, &row, false, &mut images, false);
                });
            });
            fills.extend(
                output
                    .shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        egui::epaint::Shape::Rect(rect) => Some(rect.fill),
                        _ => None,
                    }),
            );
        }
        let hover_fill = ctx.global_style().visuals.widgets.hovered.weak_bg_fill;
        assert!(
            fills.contains(&hover_fill),
            "hover background was not painted: {fills:?}"
        );
    }

    #[test]
    fn a_cursor_row_still_reports_a_click() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let row = sample_row();
        let pos = egui::pos2(60.0, 25.0);
        let events = [
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let mut clicked = false;
        for (index, event) in events.into_iter().enumerate() {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(event);
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut images = ImageCache::default();
                    let response = conversation_button(ui, &row, true, &mut images, false);
                    if index == 2 {
                        clicked = response.clicked();
                    }
                });
            });
        }
        assert!(clicked, "a cursor row must stay clickable");
    }

    #[test]
    fn panel_percent_is_relative_to_the_window_width() {
        assert_eq!(panel_percent(250.0, 1000.0), Some(25.0));
        assert_eq!(panel_percent(380.0, 1180.0), Some(32.2));
        assert_eq!(panel_percent(1.0, 1000.0), Some(MIN_PANEL_PERCENT));
        assert_eq!(panel_percent(900.0, 1000.0), Some(MAX_PANEL_PERCENT));
        assert_eq!(panel_percent(250.0, 0.0), None);
        assert_eq!(panel_percent(f32::NAN, 1000.0), None);
    }

    #[test]
    fn window_resize_does_not_rewrite_the_saved_panel_percent() {
        assert_eq!(
            navigation_percent_after_drag(21.0, 300.0, 1000.0, false),
            21.0
        );
        assert_eq!(
            navigation_percent_after_drag(21.0, 400.0, 1000.0, true),
            40.0
        );
        assert_eq!(navigation_percent_after_drag(21.0, 400.0, 0.0, true), 21.0);
    }

    #[test]
    fn conversation_title_starts_at_the_left_edge() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let row = sample_row();
        let mut panel_left = 0.0;
        let mut title_x = None;
        let mut subtitle_x = None;
        let mut timestamp_x = None;
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                panel_left = ui.min_rect().min.x;
                let mut images = ImageCache::default();
                let _ = conversation_button(ui, &row, false, &mut images, false);
            });
        });
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                match text.galley.text() {
                    "Общий канал" => title_x = Some(text.pos.x),
                    "alice: последнее сообщение" => subtitle_x = Some(text.pos.x),
                    "●" => timestamp_x = Some(text.pos.x),
                    _ => {}
                }
            }
        }
        let title_x = title_x.expect("title was not rendered");
        let subtitle_x = subtitle_x.expect("subtitle was not rendered");
        let timestamp_x = timestamp_x.expect("badge was not rendered");
        assert!(
            title_x < panel_left + 150.0,
            "title looks right-aligned: x={title_x}, panel left={panel_left}"
        );
        assert!(
            timestamp_x > title_x + 100.0,
            "meta should stay on the right: badge x={timestamp_x}, title x={title_x}"
        );
        assert!(
            (subtitle_x - title_x).abs() < 1.0,
            "subtitle must start at the same left edge as the title: subtitle x={subtitle_x}, title x={title_x}"
        );
    }

    #[test]
    fn preview_author_is_blue_and_the_dark_title_is_brighter() {
        let ctx = egui::Context::default();
        crate::app::chrome::apply_theme(&ctx, crate::settings::Theme::Dark);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let mut row = sample_row();
        row.badge = None;
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut images = ImageCache::default();
                let _ = conversation_button(ui, &row, false, &mut images, false);
            });
        });
        let mut title = None;
        let mut subtitle = None;
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                match text.galley.text() {
                    "Общий канал" => title = Some(text.galley.clone()),
                    "alice: последнее сообщение" => {
                        subtitle = Some(text.galley.clone())
                    }
                    _ => {}
                }
            }
        }

        let title = title.expect("title was not rendered");
        assert_eq!(
            title.job.sections[0].format.color, DARK_TITLE_COLOR,
            "a read title must be lighter than the default dark text"
        );

        let subtitle = subtitle.expect("subtitle was not rendered");
        let visuals = &ctx.global_style().visuals;
        let colors = subtitle
            .job
            .sections
            .iter()
            .map(|section| section.format.color)
            .collect::<Vec<_>>();
        assert_eq!(colors.len(), 2, "author and preview text: {colors:?}");
        assert_eq!(colors[0], visuals.hyperlink_color);
        assert_eq!(colors[1], visuals.weak_text_color());
    }

    #[test]
    fn unread_badges_prefer_mentions_over_generic_marker() {
        assert_eq!(
            unread_badge(ChannelUnread {
                msg_count: 3,
                mention_count: 2,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            })
            .as_deref(),
            Some("@2")
        );
        assert_eq!(
            unread_badge(ChannelUnread {
                msg_count: 1,
                mention_count: 0,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            })
            .as_deref(),
            Some("●")
        );
        assert!(unread_badge(ChannelUnread::default()).is_none());
    }
}
