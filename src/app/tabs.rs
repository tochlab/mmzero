use crate::display;
use crate::mattermost::{Channel, Post, UserThread};
use crate::state::{MembersState, PinnedState, PostsState, ThreadState};
use crate::ui;

use super::App;
use super::edit_post::EditPost;
use super::events::{POST_VIEW_SIDE_PANEL_TASK_KINDS, POST_VIEW_TASK_KINDS, TaskKind};

const TABS_SCROLL_BUTTON_SIZE: f32 = 20.0;
const TABS_SCROLL_BUTTON_WIDTH: f32 = 22.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TabKind {
    Channel { channel_id: String },
    Thread { channel_id: String, root_id: String },
}

impl TabKind {
    fn channel_id(&self) -> &str {
        match self {
            Self::Channel { channel_id } | Self::Thread { channel_id, .. } => channel_id,
        }
    }

    fn root_id(&self) -> Option<&str> {
        match self {
            Self::Channel { .. } => None,
            Self::Thread { root_id, .. } => Some(root_id),
        }
    }

    fn composer_key(&self) -> String {
        match self {
            Self::Channel { channel_id } => format!("channel:{channel_id}"),
            Self::Thread {
                channel_id,
                root_id,
            } => format!("thread:{channel_id}:{root_id}"),
        }
    }
}

pub(super) struct TabSnapshot {
    selected_channel: Option<String>,
    previous_channel: Option<String>,
    draft: String,
    posts: PostsState,
    thread: ThreadState,
    pinned: PinnedState,
    members: MembersState,
    edit_post: Option<EditPost>,
    history_scroll_offset: Option<f32>,
    thread_scroll_offset: Option<f32>,
    expanded_channel_description: Option<String>,
}

pub(super) struct Tab {
    pub(super) id: u64,
    pub(super) kind: TabKind,
    pub(super) team_id: Option<String>,
    pub(super) pinned: bool,
    loaded_once: bool,
    pub(super) snapshot: Option<TabSnapshot>,
}

struct TabDisplay {
    id: u64,
    title: String,
    pinned: bool,
    active: bool,
    unread: bool,
    mentions: i64,
    muted: bool,
}

#[derive(Clone, Copy)]
enum TabBarAction {
    Activate(u64),
    Close(u64),
    TogglePin(u64),
}

impl App {
    pub(super) fn set_tabs_mode(&mut self, tabs_mode: bool) {
        if self.settings.tabs_mode == tabs_mode {
            return;
        }
        self.settings.tabs_mode = tabs_mode;
        if tabs_mode {
            self.enable_tabs_mode();
        } else {
            self.disable_tabs_mode();
        }
        self.persist_settings();
    }

    fn enable_tabs_mode(&mut self) {
        self.sync_tab_channels();
        if let Some(kind) = self.active_view_kind() {
            if let Some(index) = self.tabs.iter().position(|tab| tab.kind == kind) {
                self.tabs[index].snapshot = None;
                self.tabs[index].loaded_once = true;
                self.active_tab = Some(self.tabs[index].id);
                self.last_active_tab = Some(self.tabs[index].id);
            } else {
                let channel_id = kind.channel_id().to_owned();
                let team_id = self.tab_team_for_channel(&channel_id);
                self.remember_channel_metadata(&channel_id);
                let id = self.allocate_tab_id();
                self.tabs.push(Tab {
                    id,
                    kind,
                    team_id,
                    pinned: false,
                    loaded_once: true,
                    snapshot: None,
                });
                self.active_tab = Some(id);
                self.last_active_tab = Some(id);
            }
            return;
        }
        let restore = self
            .last_active_tab
            .and_then(|id| self.tab(id))
            .map(|tab| tab.id)
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|tab| tab.snapshot.is_some())
                    .map(|tab| tab.id)
            });
        if let Some(id) = restore {
            self.restore_tab_by_id(id);
            self.ensure_sidebar_team_for_active_tab();
            self.refresh_activated_tab();
        }
    }

    fn disable_tabs_mode(&mut self) {
        self.active_tab = None;
    }

    fn allocate_tab_id(&mut self) -> u64 {
        self.next_tab_id = self.next_tab_id.wrapping_add(1);
        self.next_tab_id
    }

    pub(super) fn clear_tabs(&mut self) {
        self.tabs.clear();
        self.active_tab = None;
        self.last_active_tab = None;
        self.tabs_scroll_offset = 0.0;
        self.tabs_scroll_max_offset = 0.0;
    }

    pub(super) fn show_chat_tabs(&mut self, ui: &mut egui::Ui) {
        if !self.settings.tabs_mode || self.tabs.is_empty() {
            return;
        }
        let displays = self.tab_displays();
        let mut action = None;
        let mut scroll_offset = self
            .tabs_scroll_offset
            .clamp(0.0, self.tabs_scroll_max_offset.max(0.0));
        let mut next_scroll_offset = scroll_offset;
        let mut next_max_offset = self.tabs_scroll_max_offset;
        egui::Panel::top("chat-tabs")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal_centered(|ui| {
                    let page = (ui.available_width() * 0.55).clamp(120.0, 420.0);
                    let can_scroll_left = next_max_offset > 0.5 && scroll_offset > 0.5;
                    let can_scroll_right =
                        next_max_offset > 0.5 && scroll_offset < next_max_offset - 0.5;
                    let button_size = egui::vec2(TABS_SCROLL_BUTTON_WIDTH, TABS_SCROLL_BUTTON_SIZE);
                    let left = ui
                        .add_enabled(
                            can_scroll_left,
                            egui::Button::new("←").small().min_size(button_size),
                        )
                        .on_hover_text("Scroll tabs left");
                    if left.clicked() {
                        scroll_offset = (scroll_offset - page).max(0.0);
                    }
                    let right = ui
                        .add_enabled(
                            can_scroll_right,
                            egui::Button::new("→").small().min_size(button_size),
                        )
                        .on_hover_text("Scroll tabs right");
                    if right.clicked() {
                        scroll_offset = (scroll_offset + page).min(next_max_offset.max(0.0));
                    }
                    let output = egui::ScrollArea::horizontal()
                        .id_salt("chat-tabs-scroll")
                        .max_width(ui.available_width())
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .scroll_offset(egui::vec2(scroll_offset, 0.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for tab in displays {
                                    let active_text = ui.visuals().selection.stroke.color;
                                    let title_size = ui
                                        .style()
                                        .text_styles
                                        .get(&egui::TextStyle::Body)
                                        .map(|font| font.size)
                                        .unwrap_or(12.0);
                                    let title_rich = if tab.muted {
                                        egui::RichText::new(tab.title.clone()).weak()
                                    } else if tab.mentions > 0 {
                                        egui::RichText::new(tab.title.clone())
                                            .strong()
                                            .color(ui.visuals().warn_fg_color)
                                    } else if tab.unread {
                                        let rich = egui::RichText::new(tab.title.clone()).strong();
                                        if tab.active {
                                            rich.color(active_text)
                                        } else {
                                            rich
                                        }
                                    } else if tab.active {
                                        egui::RichText::new(tab.title.clone()).color(active_text)
                                    } else {
                                        egui::RichText::new(tab.title.clone())
                                    };
                                    let mention_badge =
                                        (tab.mentions > 0).then(|| format!("@{}", tab.mentions));
                                    let badge_rich = mention_badge.map(|text| {
                                        let rich =
                                            egui::RichText::new(text).strong().size(title_size);
                                        if tab.muted {
                                            rich.weak()
                                        } else {
                                            rich.color(ui.visuals().warn_fg_color)
                                        }
                                    });
                                    let show_unread_dot = tab.mentions == 0 && tab.unread;
                                    let fill = if tab.active {
                                        ui.visuals().selection.bg_fill
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    };
                                    egui::Frame::new()
                                        .fill(fill)
                                        .corner_radius(ui.visuals().widgets.inactive.corner_radius)
                                        .inner_margin(egui::Margin::symmetric(4, 1))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let response = ui
                                                    .add(
                                                        egui::Label::new(title_rich)
                                                            .extend()
                                                            .sense(egui::Sense::click()),
                                                    )
                                                    .on_hover_text(tab.title.clone());
                                                if response.double_clicked() {
                                                    action = Some(TabBarAction::TogglePin(tab.id));
                                                } else if response.clicked() && action.is_none() {
                                                    action = Some(TabBarAction::Activate(tab.id));
                                                }
                                                if let Some(badge_rich) = badge_rich {
                                                    let badge = ui.add(
                                                        egui::Label::new(badge_rich)
                                                            .extend()
                                                            .sense(egui::Sense::click()),
                                                    );
                                                    if badge.clicked() && action.is_none() {
                                                        action =
                                                            Some(TabBarAction::Activate(tab.id));
                                                    }
                                                }
                                                if show_unread_dot {
                                                    let dot_size = (title_size * 0.5).max(4.0);
                                                    let (dot_rect, dot_response) = ui
                                                        .allocate_exact_size(
                                                            egui::vec2(
                                                                dot_size,
                                                                response.rect.height(),
                                                            ),
                                                            egui::Sense::click(),
                                                        );
                                                    let color = if tab.muted {
                                                        ui.visuals().weak_text_color()
                                                    } else if tab.active {
                                                        active_text
                                                    } else {
                                                        ui.visuals().strong_text_color()
                                                    };
                                                    ui.painter().circle_filled(
                                                        dot_rect.center(),
                                                        dot_size * 0.5,
                                                        color,
                                                    );
                                                    let dot_response = dot_response
                                                        .on_hover_text(tab.title.clone());
                                                    if dot_response.clicked() && action.is_none() {
                                                        action =
                                                            Some(TabBarAction::Activate(tab.id));
                                                    }
                                                }
                                                if !tab.pinned {
                                                    let close_text = if tab.active {
                                                        egui::RichText::new("×").color(active_text)
                                                    } else {
                                                        egui::RichText::new("×")
                                                    };
                                                    let close = ui
                                                        .add(
                                                            egui::Button::new(close_text)
                                                                .frame(false),
                                                        )
                                                        .on_hover_text("Close tab");
                                                    if close.clicked() {
                                                        action = Some(TabBarAction::Close(tab.id));
                                                    }
                                                }
                                            });
                                        });
                                    ui.add_space(2.0);
                                }
                            });
                        });
                    let content_width = output.content_size.x.max(0.0);
                    let viewport_width = output.inner_rect.width().max(0.0);
                    next_max_offset = (content_width - viewport_width).max(0.0);
                    next_scroll_offset =
                        output.state.clamped_offset().x.clamp(0.0, next_max_offset);
                });
            });
        self.tabs_scroll_offset = next_scroll_offset;
        self.tabs_scroll_max_offset = next_max_offset;
        match action {
            Some(TabBarAction::Activate(id)) => self.activate_tab(id),
            Some(TabBarAction::Close(id)) => self.close_tabs_by_ids(vec![id]),
            Some(TabBarAction::TogglePin(id)) => self.toggle_tab_pin_and_sort(id),
            None => {}
        }
    }

    fn tab_displays(&self) -> Vec<TabDisplay> {
        self.tabs
            .iter()
            .map(|tab| {
                let channel_id = tab.kind.channel_id();
                let channel_label = self.channel_label_text(channel_id);
                let channel = self.state.channel(channel_id);
                let base_title = if channel_label.is_empty() {
                    display::channel_display_label(channel.unwrap_or(&Channel::default()))
                } else {
                    channel_label
                };
                let channel_type = channel.map(|channel| channel.channel_type.as_str());
                let mut full_title = base_title.clone();
                let (unread, mentions, muted) = match &tab.kind {
                    TabKind::Channel { channel_id } => {
                        match channel_type {
                            Some("O" | "P") => full_title = format!("# {base_title}"),
                            Some("D") => full_title = format!("@ {base_title}"),
                            _ => {}
                        }
                        let unread = self.state.unread_for(channel_id);
                        let mentions = unread.map(|value| value.mention_count.max(0)).unwrap_or(0);
                        (
                            unread.is_some_and(|value| value.is_unread()),
                            mentions,
                            self.state.is_channel_muted(channel_id),
                        )
                    }
                    TabKind::Thread {
                        channel_id,
                        root_id,
                    } => {
                        full_title = format!("& {base_title}");
                        let unread = self
                            .state
                            .thread_by_id(root_id)
                            .map(|thread| {
                                (
                                    self.state.is_thread_unread_visible(thread),
                                    thread.unread_mentions.max(0),
                                )
                            })
                            .unwrap_or((false, 0));
                        (unread.0, unread.1, self.state.is_channel_muted(channel_id))
                    }
                };
                TabDisplay {
                    id: tab.id,
                    title: full_title,
                    pinned: tab.pinned,
                    active: self.active_tab == Some(tab.id),
                    unread,
                    mentions,
                    muted,
                }
            })
            .collect()
    }

    fn channel_label_text(&self, channel_id: &str) -> String {
        let label = self.state.channel_label(channel_id);
        label.to_owned()
    }

    fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn active_tab_entry(&self) -> Option<&Tab> {
        self.tab(self.active_tab?)
    }

    fn channel_tab_id(&self, channel_id: &str) -> Option<u64> {
        self.tabs
            .iter()
            .find(|tab| {
                matches!(&tab.kind, TabKind::Channel { channel_id: existing } if existing == channel_id)
            })
            .map(|tab| tab.id)
    }

    pub(super) fn active_tab_team_id(&self) -> Option<String> {
        self.active_tab_entry()
            .and_then(|tab| tab.team_id.clone())
            .or_else(|| self.state.selected_team.clone())
    }

    pub(super) fn active_tab_is_thread(&self) -> bool {
        self.settings.tabs_mode
            && self
                .active_tab_entry()
                .is_some_and(|tab| matches!(tab.kind, TabKind::Thread { .. }))
    }

    pub(super) fn sync_tab_channels(&mut self) {
        let mut channels = Vec::new();
        for tab in &self.tabs {
            if let Some(channel) = self.state.channel(tab.kind.channel_id()) {
                channels.push(channel.clone());
            }
        }
        if let Some(channel_id) = self.state.selected_channel.as_deref()
            && let Some(channel) = self.state.channel(channel_id)
        {
            channels.push(channel.clone());
        }
        let mut seen = std::collections::HashSet::new();
        for channel in channels {
            if seen.insert(channel.id.clone()) {
                self.state.remember_tab_channel(channel);
            }
        }
    }

    fn remember_channel_metadata(&mut self, channel_id: &str) {
        if let Some(channel) = self.state.channel(channel_id).cloned() {
            self.state.remember_tab_channel(channel);
        }
    }

    fn tab_team_for_channel(&self, channel_id: &str) -> Option<String> {
        if self
            .state
            .direct_channels
            .iter()
            .any(|channel| channel.id == channel_id)
        {
            return None;
        }
        if let Some(team_id) = self
            .active_tab_entry()
            .filter(|tab| tab.kind.channel_id() == channel_id)
            .and_then(|tab| tab.team_id.clone())
        {
            return Some(team_id);
        }
        self.state.selected_team.clone()
    }

    fn active_view_kind(&self) -> Option<TabKind> {
        if let Some(root_id) = self.state.thread.selected_thread.clone() {
            let channel_id = self
                .state
                .thread
                .thread_channel_id
                .clone()
                .or_else(|| self.state.selected_channel.clone())?;
            return Some(TabKind::Thread {
                channel_id,
                root_id,
            });
        }
        self.state
            .selected_channel
            .clone()
            .map(|channel_id| TabKind::Channel { channel_id })
    }

    pub(super) fn open_channel(&mut self, channel_id: String) {
        if !self.settings.tabs_mode {
            if self.state.selected_channel.as_deref() != Some(channel_id.as_str()) {
                self.preserve_hidden_tab_before_classic_navigation();
            }
            self.load_posts(channel_id);
            return;
        }
        self.open_channel_inner(channel_id, None);
    }

    pub(super) fn preserve_hidden_tab_before_classic_navigation(&mut self) {
        if self.settings.tabs_mode || self.tabs.is_empty() {
            return;
        }
        let Some(kind) = self.active_view_kind() else {
            return;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.kind == kind) else {
            return;
        };
        if let Some(channel_id) = self.state.selected_channel.clone()
            && !self.state.draft.is_empty()
        {
            self.state
                .drafts
                .insert(channel_id, self.state.draft.clone());
        }
        self.cancel_active_view_requests();
        let snapshot = self.take_active_snapshot();
        self.tabs[index].snapshot = Some(snapshot);
        self.bump_view_generations();
    }

    pub(super) fn preserve_active_tab_in_place(&mut self) {
        if self.settings.tabs_mode || self.tabs.is_empty() {
            return;
        }
        let Some(kind) = self.active_view_kind() else {
            return;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.kind == kind) else {
            return;
        };
        self.suspend_edit_post_for_tab_switch();
        let posts = reset_snapshot_posts(self.state.posts.clone());
        let thread = reset_snapshot_thread(self.state.thread.clone());
        let mut pinned = reset_snapshot_pinned(self.state.pinned.clone());
        pinned.pending.clear();
        let members = reset_snapshot_members(self.state.members.clone());
        self.tabs[index].snapshot = Some(TabSnapshot {
            selected_channel: self.state.selected_channel.clone(),
            previous_channel: self.state.previous_channel.clone(),
            draft: self.state.draft.clone(),
            posts,
            thread,
            pinned,
            members,
            edit_post: self.edit_post.clone(),
            history_scroll_offset: self.history_scroll_offset,
            thread_scroll_offset: self.thread_scroll_offset,
            expanded_channel_description: self.expanded_channel_description.clone(),
        });
    }

    pub(super) fn open_channel_at_post(&mut self, channel_id: String, post_id: String) {
        if !self.settings.tabs_mode {
            self.open_channel_post_classic(channel_id, post_id, None);
            return;
        }
        self.open_channel_inner(channel_id, Some(post_id));
    }

    fn open_channel_inner(&mut self, channel_id: String, focus_post: Option<String>) {
        if let Some(id) = self.channel_tab_id(&channel_id) {
            self.activate_tab(id);
            if let Some(post_id) = focus_post {
                self.cancel_unread_window(false);
                self.jump_to_post(channel_id, post_id);
            }
            return;
        }
        let team_id = self.tab_team_for_channel(&channel_id);
        self.save_active_tab();
        self.remember_channel_metadata(&channel_id);
        let id = self.allocate_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Channel {
                channel_id: channel_id.clone(),
            },
            team_id: team_id.clone(),
            pinned: false,
            loaded_once: true,
            snapshot: None,
        });
        self.active_tab = Some(id);
        self.last_active_tab = Some(id);
        if let Some(team_id) = team_id
            && self.state.selected_team.as_deref() != Some(team_id.as_str())
        {
            self.switch_team_for_tabs(team_id);
        }
        self.load_posts(channel_id.clone());
        if let Some(post_id) = focus_post {
            self.cancel_unread_window(false);
            self.jump_to_post(channel_id, post_id);
        }
    }

    pub(super) fn open_thread_tab(
        &mut self,
        channel_id: String,
        root_id: String,
        thread: Option<UserThread>,
        focus_post_id: Option<String>,
    ) {
        if !self.settings.tabs_mode {
            self.open_thread_classic(channel_id, root_id, thread, focus_post_id);
            return;
        }
        if let Some(id) = self
            .tabs
            .iter()
            .find(|tab| {
                matches!(
                    &tab.kind,
                    TabKind::Thread {
                        channel_id: existing_channel,
                        root_id: existing_root
                    } if *existing_channel == channel_id && *existing_root == root_id
                )
            })
            .map(|tab| tab.id)
        {
            self.activate_tab(id);
            if let Some(post_id) = focus_post_id {
                self.schedule_thread_focus(root_id.clone(), post_id);
                self.load_thread(root_id);
            }
            return;
        }
        let root_post = thread
            .as_ref()
            .map(|thread| thread.post.clone())
            .or_else(|| self.state.post_copy(&root_id).cloned());
        let team_id = self.tab_team_for_channel(&channel_id);
        self.save_active_tab();
        self.remember_channel_metadata(&channel_id);
        let id = self.allocate_tab_id();
        self.tabs.push(Tab {
            id,
            kind: TabKind::Thread {
                channel_id: channel_id.clone(),
                root_id: root_id.clone(),
            },
            team_id: team_id.clone(),
            pinned: false,
            loaded_once: true,
            snapshot: None,
        });
        self.active_tab = Some(id);
        self.last_active_tab = Some(id);
        self.state.selected_channel = Some(channel_id.clone());
        self.initialize_thread_tab_state(channel_id, root_id.clone(), root_post, thread);
        self.state.thread.thread_generation = self.state.data_generation.wrapping_add(1);
        if let Some(team_id) = team_id
            && self.state.selected_team.as_deref() != Some(team_id.as_str())
        {
            self.switch_team_for_tabs(team_id);
        }
        self.focus_composer = true;
        if let Some(post_id) = focus_post_id {
            self.schedule_thread_focus(root_id.clone(), post_id);
        }
        self.load_thread(root_id);
    }

    fn initialize_thread_tab_state(
        &mut self,
        channel_id: String,
        root_id: String,
        root_post: Option<Post>,
        thread: Option<UserThread>,
    ) {
        if let Some(thread) = thread {
            self.state.select_thread(thread);
            return;
        }
        let record = self
            .state
            .threads
            .threads
            .iter()
            .find(|thread| thread.id == root_id)
            .cloned();
        if let Some(record) = record {
            let root = root_post.or(Some(record.post.clone()));
            self.state.thread.selected_thread = Some(root_id);
            self.state.thread.thread_channel_id = Some(channel_id);
            self.state.thread.thread_root_post = root;
            self.state.thread.thread_last_reply_at =
                record.last_reply_at.max(record.post.create_at);
            self.state.thread.thread_last_viewed_at = record.last_viewed_at;
            self.state.thread.thread_open_at_unread = record.is_unread();
            self.state.threads.thread_last_read_at.remove(&record.id);
            self.state.threads.thread_read_suppressed.remove(&record.id);
            return;
        }
        self.state.thread.selected_thread = Some(root_id);
        self.state.thread.thread_channel_id = Some(channel_id);
        self.state.thread.thread_root_post = root_post;
    }

    pub(super) fn open_thread_action(&mut self, root_id: String) {
        if !self.settings.tabs_mode {
            self.load_thread(root_id);
            return;
        }
        if let Some(tab) = self.active_tab_entry()
            && matches!(&tab.kind, TabKind::Thread { root_id: existing, .. } if *existing == root_id)
        {
            self.load_thread(root_id);
            return;
        }
        let Some(channel_id) = self
            .state
            .thread
            .thread_channel_id
            .clone()
            .or_else(|| self.state.selected_channel.clone())
        else {
            return;
        };
        self.open_thread_tab(channel_id, root_id, None, None);
    }

    pub(super) fn go_back_to_channel(&mut self, channel_id: String) {
        if !self.settings.tabs_mode {
            return;
        }
        if let Some(id) = self.channel_tab_id(&channel_id) {
            self.activate_tab(id);
            return;
        }
        self.open_channel_inner(channel_id, None);
    }

    pub(super) fn close_thread_tab_to_channel(&mut self, channel_id: String, root_id: String) {
        if !self.settings.tabs_mode {
            return;
        }
        self.go_back_to_channel(channel_id);
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.kind.root_id() == Some(root_id.as_str()))
            .map(|tab| tab.id)
            .collect();
        if !ids.is_empty() {
            self.close_tabs_by_ids(ids);
        }
    }

    fn open_thread_classic(
        &mut self,
        channel_id: String,
        root_id: String,
        thread: Option<UserThread>,
        focus_post_id: Option<String>,
    ) {
        self.preserve_active_tab_in_place();
        if self.state.selected_channel.as_deref() != Some(channel_id.as_str()) {
            self.load_posts(channel_id);
        }
        if let Some(thread) = thread {
            self.state.select_thread(thread);
        }
        self.focus_composer = true;
        if let Some(post_id) = focus_post_id {
            self.schedule_thread_focus(root_id.clone(), post_id);
        }
        self.load_thread(root_id);
    }

    pub(super) fn open_channel_post_classic(
        &mut self,
        channel_id: String,
        post_id: String,
        root_id: Option<String>,
    ) {
        let channel_changed = self.state.selected_channel.as_deref() != Some(channel_id.as_str());
        if channel_changed {
            self.load_posts(channel_id.clone());
        }
        self.cancel_unread_window(false);
        match root_id {
            Some(root_id) => {
                self.schedule_thread_focus(root_id.clone(), post_id);
                self.load_thread(root_id);
            }
            None => {
                if !channel_changed {
                    self.close_thread_view();
                }
                self.pending_thread_focus = None;
                self.jump_to_post(channel_id, post_id);
            }
        }
        self.focus_composer = false;
    }

    pub(super) fn activate_tab(&mut self, id: u64) {
        if !self.tabs.iter().any(|tab| tab.id == id) {
            return;
        }
        self.highlighted_conversation = None;
        if self.active_tab == Some(id) {
            self.ensure_sidebar_team_for_active_tab();
            return;
        }
        if self.overlays.delete_post_pending() {
            return;
        }
        self.save_active_tab();
        self.restore_tab_by_id(id);
        self.ensure_sidebar_team_for_active_tab();
        self.refresh_activated_tab();
    }

    fn ensure_sidebar_team_for_active_tab(&mut self) {
        let team = self.active_tab_entry().and_then(|tab| tab.team_id.clone());
        if let Some(team_id) = team
            && self.state.selected_team.as_deref() != Some(team_id.as_str())
        {
            self.switch_team_for_tabs(team_id);
        }
    }

    fn save_active_tab(&mut self) {
        self.highlighted_conversation = None;
        self.cancel_active_view_requests();
        if let Some(active_id) = self.active_tab {
            let snapshot = self.take_active_snapshot();
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == active_id) {
                tab.snapshot = Some(snapshot);
            }
        } else {
            self.reset_active_view_fields();
        }
        self.active_tab = None;
        self.bump_view_generations();
    }

    fn discard_active_tab_state(&mut self) {
        self.cancel_active_view_requests();
        self.take_active_snapshot();
        self.active_tab = None;
        self.bump_view_generations();
    }

    fn cancel_active_view_requests(&mut self) {
        for kind in POST_VIEW_TASK_KINDS
            .into_iter()
            .chain(POST_VIEW_SIDE_PANEL_TASK_KINDS)
        {
            self.cancel_task(kind);
        }
        self.cancel_task(TaskKind::Mentions);
        self.requests.permalink = self.requests.permalink.wrapping_add(1);
        if self.state.posts.unread_window_loading {
            self.state.posts.unread_window_loading = false;
            self.state.posts.unread_window_latest_at = 0;
            self.state.posts.latest_loaded = true;
        }
        self.requests.unread_window = self.requests.unread_window.wrapping_add(1);
        self.requests.mention = self.requests.mention.wrapping_add(1);
        self.reset_view_transient_state();
        if !self.overlays.delete_post_pending() {
            self.cancel_delete_post();
        }
        self.images.cancel_queued();
        self.suspend_edit_post_for_tab_switch();
        ui::reset_composer_panel_height(&self.events.ctx);
    }

    fn reset_view_transient_state(&mut self) {
        self.pending_permalink = None;
        self.pending_thread_focus = None;
        self.mention_channel = None;
        self.mention_users = None;
        self.mention_loading = false;
        self.mention_error = None;
        self.mention_error_at = None;
        self.mention_input = ui::MentionInputState::default();
        self.overlays.profile_card = None;
        self.overlays.thread_menu = None;
        self.overlays.composer_menu = None;
        self.overlays.conversation_menu = None;
        self.overlays.navigation_menu = None;
        self.overlays.emoji_picker = None;
        self.overlays.custom_status = None;
        self.attachment_picker = None;
    }

    fn take_active_snapshot(&mut self) -> TabSnapshot {
        ui::clear_text_edit_state(&self.events.ctx, egui::Id::unique(ui::COMPOSER_INPUT_ID));
        ui::clear_text_edit_state(&self.events.ctx, ui::edit_post_input_id());
        let posts = reset_snapshot_posts(std::mem::take(&mut self.state.posts));
        let mut thread = reset_snapshot_thread(std::mem::take(&mut self.state.thread));
        thread.thread_generation = thread.thread_generation.wrapping_add(1);
        let pinned = reset_snapshot_pinned(std::mem::take(&mut self.state.pinned));
        let members = reset_snapshot_members(std::mem::take(&mut self.state.members));
        TabSnapshot {
            selected_channel: self.state.selected_channel.take(),
            previous_channel: self.state.previous_channel.take(),
            draft: std::mem::take(&mut self.state.draft),
            posts,
            thread,
            pinned,
            members,
            edit_post: self.edit_post.take(),
            history_scroll_offset: self.history_scroll_offset.take(),
            thread_scroll_offset: self.thread_scroll_offset.take(),
            expanded_channel_description: self.expanded_channel_description.take(),
        }
    }

    fn reset_active_view_fields(&mut self) {
        ui::clear_text_edit_state(&self.events.ctx, egui::Id::unique(ui::COMPOSER_INPUT_ID));
        ui::clear_text_edit_state(&self.events.ctx, ui::edit_post_input_id());
        self.state.selected_channel = None;
        self.state.previous_channel = None;
        self.state.draft.clear();
        self.state.posts = PostsState::default();
        self.state.thread = ThreadState::default();
        self.state.pinned = PinnedState::default();
        self.state.members = MembersState::default();
        self.edit_post = None;
        self.history_scroll_offset = None;
        self.thread_scroll_offset = None;
        self.expanded_channel_description = None;
    }

    fn bump_view_generations(&mut self) {
        self.state.data_generation = self.state.data_generation.wrapping_add(1);
        self.state.refresh_generation = self.state.refresh_generation.wrapping_add(1);
    }

    fn restore_tab_by_id(&mut self, id: u64) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        self.highlighted_conversation = None;
        let kind = self.tabs[index].kind.clone();
        let snapshot = self.tabs[index].snapshot.take();
        let snapshot = snapshot.unwrap_or_else(|| {
            let mut thread = ThreadState::default();
            if let TabKind::Thread {
                channel_id,
                root_id,
            } = &kind
            {
                thread.selected_thread = Some(root_id.clone());
                thread.thread_channel_id = Some(channel_id.clone());
            }
            TabSnapshot {
                selected_channel: Some(kind.channel_id().to_owned()),
                previous_channel: None,
                draft: String::new(),
                posts: PostsState::default(),
                thread,
                pinned: PinnedState::default(),
                members: MembersState::default(),
                edit_post: None,
                history_scroll_offset: None,
                thread_scroll_offset: None,
                expanded_channel_description: None,
            }
        });
        self.state.selected_channel = snapshot.selected_channel;
        self.state.previous_channel = snapshot.previous_channel;
        self.state.draft = snapshot.draft;
        self.state.posts = snapshot.posts;
        self.state.thread = snapshot.thread;
        self.state.pinned = snapshot.pinned;
        self.state.members = snapshot.members;
        self.edit_post = snapshot.edit_post;
        self.history_scroll_offset = snapshot.history_scroll_offset;
        self.thread_scroll_offset = snapshot.thread_scroll_offset;
        self.expanded_channel_description = snapshot.expanded_channel_description;
        self.active_tab = Some(id);
        self.last_active_tab = Some(id);
        self.reset_view_transient_state();
        self.images.cancel_queued();
        ui::clear_text_edit_state(&self.events.ctx, egui::Id::unique(ui::COMPOSER_INPUT_ID));
        ui::clear_text_edit_state(&self.events.ctx, ui::edit_post_input_id());
        self.resume_edit_post_after_tab_switch();
        self.focus_composer = true;
        ui::reset_composer_panel_height(&self.events.ctx);
        self.bump_view_generations();
        self.state.thread.thread_generation = self.state.data_generation;
    }

    fn refresh_activated_tab(&mut self) {
        let Some(kind) = self.active_tab_entry().map(|tab| tab.kind.clone()) else {
            return;
        };
        if self.edit_post.is_some() || self.state.api.is_none() {
            return;
        }
        match kind {
            TabKind::Channel { channel_id } => {
                if self.state.posts.latest_loaded {
                    self.state.posts.refresh_pending = true;
                    self.refresh_posts(channel_id.clone());
                }
                if self.state.pinned.open {
                    self.load_pinned(channel_id.clone());
                }
                if self.state.members.open && !self.state.is_one_to_one_channel(&channel_id) {
                    self.load_members(channel_id);
                }
            }
            TabKind::Thread { root_id, .. } => {
                if self.state.thread.thread_loaded {
                    self.state.thread.thread_refresh_pending = true;
                    self.state.thread.thread_refresh = true;
                    self.load_thread(root_id);
                } else {
                    self.load_thread(root_id);
                }
            }
        }
    }

    pub(super) fn close_tabs_by_ids(&mut self, mut ids: Vec<u64>) {
        if ids.is_empty() {
            return;
        }
        ids.sort_unstable();
        ids.dedup();
        let active_removed = self.active_tab.is_some_and(|active| ids.contains(&active));
        let old_active_index = self
            .active_tab
            .and_then(|active| self.tabs.iter().position(|tab| tab.id == active))
            .map(|index| {
                let removed_before = self
                    .tabs
                    .iter()
                    .take(index)
                    .filter(|tab| ids.contains(&tab.id))
                    .count();
                index - removed_before
            });
        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(self.tabs.len());
        for mut tab in self.tabs.drain(..) {
            if ids.contains(&tab.id) {
                removed.push(Tab {
                    id: tab.id,
                    kind: tab.kind.clone(),
                    team_id: tab.team_id.clone(),
                    pinned: tab.pinned,
                    loaded_once: tab.loaded_once,
                    snapshot: tab.snapshot.take(),
                });
            } else {
                kept.push(tab);
            }
        }
        self.tabs = kept;
        for tab in &removed {
            let key = tab.kind.composer_key();
            self.remove_composer_key_attachments(&key);
            let channel_id = tab.kind.channel_id();
            let still_used = self
                .tabs
                .iter()
                .any(|other| other.kind.channel_id() == channel_id);
            if !still_used {
                self.state.drafts.remove(channel_id);
                self.state.forget_tab_channel(channel_id);
            }
        }
        if !active_removed {
            return;
        }
        self.discard_active_tab_state();
        if self.tabs.is_empty() {
            self.reset_active_view_fields();
            self.bump_view_generations();
            self.last_active_tab = None;
            return;
        }
        let Some(next_index) = neighbor_index(old_active_index, self.tabs.len()) else {
            return;
        };
        let next_id = self.tabs[next_index].id;
        self.restore_tab_by_id(next_id);
        self.ensure_sidebar_team_for_active_tab();
        self.refresh_activated_tab();
    }

    pub(super) fn switch_tab(&mut self, forward: bool) {
        if !self.settings.tabs_mode || self.tabs.len() < 2 {
            return;
        }
        let len = self.tabs.len();
        let current = self
            .active_tab
            .and_then(|active| self.tabs.iter().position(|tab| tab.id == active));
        let next_index = match current {
            Some(index) if forward => (index + 1) % len,
            Some(index) => (index + len - 1) % len,
            None if forward => 0,
            None => len - 1,
        };
        let next_id = self.tabs[next_index].id;
        self.activate_tab(next_id);
    }

    fn toggle_tab_pin_and_sort(&mut self, id: u64) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        tab.pinned = !tab.pinned;
        self.tabs.sort_by_key(|tab| !tab.pinned);
    }

    pub(super) fn tabs_on_post_deleted(&mut self, post_id: &str) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.kind.root_id() == Some(post_id))
            .map(|tab| tab.id)
            .collect();
        if !ids.is_empty() {
            self.close_tabs_by_ids(ids);
        }
    }

    pub(super) fn tabs_on_channel_left(&mut self, channel_id: &str) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.kind.channel_id() == channel_id)
            .map(|tab| tab.id)
            .collect();
        if !ids.is_empty() {
            self.close_tabs_by_ids(ids);
        }
    }

    pub(super) fn prune_tabs_for_current_team(&mut self) {
        let current_team = self.state.selected_team.clone();
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| {
                let channel_id = tab.kind.channel_id();
                match tab.team_id.as_deref() {
                    Some(team_id) if Some(team_id) == current_team.as_deref() => !self
                        .state
                        .channels
                        .iter()
                        .any(|channel| channel.id == channel_id),
                    None => !self
                        .state
                        .direct_channels
                        .iter()
                        .any(|channel| channel.id == channel_id),
                    _ => false,
                }
            })
            .map(|tab| tab.id)
            .collect();
        if !ids.is_empty() {
            self.close_tabs_by_ids(ids);
        }
    }

    pub(super) fn handle_post_sent_for_tabs(&mut self, post: &Post, sent_message: &str) {
        let channel_id = post.channel_id.as_str();
        let root_id = post.root_id.as_str();
        for tab in &mut self.tabs {
            let Some(snapshot) = tab.snapshot.as_mut() else {
                continue;
            };
            match &tab.kind {
                TabKind::Channel {
                    channel_id: tab_channel,
                } if tab_channel == channel_id && root_id.is_empty() => {
                    if snapshot.draft.trim() == sent_message {
                        snapshot.draft.clear();
                    }
                    insert_snapshot_post(
                        &mut snapshot.posts.posts,
                        post.clone(),
                        crate::state::MAX_HISTORY_POSTS,
                        crate::state::MAX_HISTORY_TEXT_BYTES,
                    );
                }
                TabKind::Thread {
                    channel_id: tab_channel,
                    root_id: tab_root,
                } if tab_channel == channel_id && tab_root == root_id && !root_id.is_empty() => {
                    if snapshot.thread.thread_draft.trim() == sent_message {
                        snapshot.thread.thread_draft.clear();
                    }
                    insert_snapshot_post(
                        &mut snapshot.thread.thread_posts,
                        post.clone(),
                        crate::state::MAX_THREAD_POSTS,
                        crate::state::MAX_THREAD_TEXT_BYTES,
                    );
                    snapshot.thread.thread_last_reply_at =
                        snapshot.thread.thread_last_reply_at.max(post.create_at);
                }
                _ => {}
            }
        }
        if !root_id.is_empty() {
            for tab in &mut self.tabs {
                let Some(snapshot) = tab.snapshot.as_mut() else {
                    continue;
                };
                if snapshot.posts.remember_counted_reply(post.id.as_str()) {
                    for_each_snapshot_post_copy_mut(snapshot, root_id, &mut |root| {
                        root.reply_count = root.reply_count.saturating_add(1);
                    });
                }
            }
        }
    }

    pub(super) fn switch_team_for_tabs(&mut self, team_id: String) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        self.overlays.navigation_menu = None;
        self.overlays.conversation_menu = None;
        for kind in [
            TaskKind::Channels,
            TaskKind::Navigation,
            TaskKind::Threads,
            TaskKind::TrayThreads,
            TaskKind::Favorites,
            TaskKind::FavoriteToggle,
            TaskKind::DirectChat,
            TaskKind::CreateChannel,
            TaskKind::UserDirectory,
            TaskKind::AddMembers,
        ] {
            self.cancel_task(kind);
        }
        self.sync_tab_channels();
        let generation = self
            .state
            .prepare_load_channels_preserving_view(team_id.clone());
        self.spawn_channels_load(api, team_id, generation);
    }

    pub(super) fn handle_post_edit_across_tabs(&mut self, post: &Post) {
        for tab in &mut self.tabs {
            if let Some(snapshot) = tab.snapshot.as_mut() {
                apply_post_edit_to_snapshot(snapshot, post);
            }
        }
    }

    pub(super) fn handle_reaction_across_tabs(
        &mut self,
        reaction: &crate::mattermost::Reaction,
        added: bool,
    ) {
        for tab in &mut self.tabs {
            let Some(snapshot) = tab.snapshot.as_mut() else {
                continue;
            };
            for_each_snapshot_post_copy_mut(snapshot, &reaction.post_id, &mut |post| {
                let existing = post.metadata.reactions.iter().position(|current| {
                    current.user_id == reaction.user_id && current.emoji_name == reaction.emoji_name
                });
                if added {
                    if existing.is_none() {
                        post.metadata.reactions.push(reaction.clone());
                    }
                } else if let Some(index) = existing {
                    post.metadata.reactions.remove(index);
                }
            });
        }
    }

    pub(super) fn handle_post_pin_across_tabs(&mut self, post_id: &str, pinned: bool) {
        for tab in &mut self.tabs {
            let Some(snapshot) = tab.snapshot.as_mut() else {
                continue;
            };
            let post_copy = snapshot_post_copy(snapshot, post_id).cloned();
            for_each_snapshot_post_copy_mut(snapshot, post_id, &mut |post| {
                post.is_pinned = pinned;
            });
            snapshot.pinned.pending.remove(post_id);
            if pinned {
                if let Some(mut post) = post_copy
                    && snapshot.pinned.loaded
                    && snapshot.pinned.channel_id.as_deref() == Some(post.channel_id.as_str())
                    && !snapshot
                        .pinned
                        .posts
                        .iter()
                        .any(|existing| existing.id == post.id)
                {
                    post.is_pinned = true;
                    snapshot.pinned.posts.push(post);
                    snapshot
                        .pinned
                        .posts
                        .sort_by_key(|post| std::cmp::Reverse(post.create_at));
                    snapshot.pinned.posts.truncate(200);
                }
            } else {
                snapshot.pinned.posts.retain(|post| post.id != post_id);
            }
        }
    }

    pub(super) fn tab_has_pending_pin(&self, post_id: &str) -> bool {
        self.tabs.iter().any(|tab| {
            tab.snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.pinned.pending.contains(post_id))
        })
    }

    pub(super) fn clear_post_pin_pending_across_tabs(&mut self, post_id: &str) {
        for tab in &mut self.tabs {
            if let Some(snapshot) = tab.snapshot.as_mut() {
                snapshot.pinned.pending.remove(post_id);
            }
        }
    }

    pub(super) fn clear_pinned_pending_across_tabs(&mut self) {
        for tab in &mut self.tabs {
            if let Some(snapshot) = tab.snapshot.as_mut() {
                snapshot.pinned.pending.clear();
            }
        }
    }

    pub(super) fn handle_post_deleted_across_tabs(&mut self, post_id: &str, root_id: Option<&str>) {
        for tab in &mut self.tabs {
            let Some(snapshot) = tab.snapshot.as_mut() else {
                continue;
            };
            apply_post_deleted_to_snapshot(snapshot, post_id, root_id);
        }
    }
}

fn snapshot_post_copy<'a>(snapshot: &'a TabSnapshot, post_id: &str) -> Option<&'a Post> {
    snapshot
        .posts
        .posts
        .iter()
        .find(|post| post.id == post_id)
        .or_else(|| {
            snapshot
                .thread
                .thread_posts
                .iter()
                .find(|post| post.id == post_id)
        })
        .or_else(|| {
            snapshot
                .thread
                .thread_root_post
                .as_ref()
                .filter(|post| post.id == post_id)
        })
        .or_else(|| snapshot.pinned.posts.iter().find(|post| post.id == post_id))
}

fn for_each_snapshot_post_copy_mut(
    snapshot: &mut TabSnapshot,
    post_id: &str,
    apply: &mut impl FnMut(&mut Post),
) {
    for post in snapshot
        .posts
        .posts
        .iter_mut()
        .filter(|post| post.id == post_id)
    {
        apply(post);
    }
    for post in snapshot
        .thread
        .thread_posts
        .iter_mut()
        .filter(|post| post.id == post_id)
    {
        apply(post);
    }
    if let Some(root) = snapshot
        .thread
        .thread_root_post
        .as_mut()
        .filter(|post| post.id == post_id)
    {
        apply(root);
    }
    for post in snapshot
        .pinned
        .posts
        .iter_mut()
        .filter(|post| post.id == post_id)
    {
        apply(post);
    }
}

fn apply_post_deleted_to_snapshot(
    snapshot: &mut TabSnapshot,
    post_id: &str,
    root_id: Option<&str>,
) {
    if snapshot
        .edit_post
        .as_ref()
        .is_some_and(|edit| edit.post_id() == post_id)
    {
        snapshot.edit_post = None;
    }
    if !snapshot.posts.remember_deleted(post_id) {
        return;
    }
    let root_id = snapshot
        .thread
        .thread_posts
        .iter()
        .find(|post| post.id == post_id)
        .map(|post| post.root_id.to_string())
        .filter(|root_id| !root_id.is_empty())
        .or_else(|| {
            root_id
                .filter(|root_id| !root_id.is_empty() && *root_id != post_id)
                .map(str::to_owned)
        });
    snapshot.posts.posts.retain(|post| post.id != post_id);
    snapshot
        .thread
        .thread_posts
        .retain(|post| post.id != post_id);
    snapshot.pinned.posts.retain(|post| post.id != post_id);
    if let Some(root_id) = root_id {
        for_each_snapshot_post_copy_mut(snapshot, &root_id, &mut |root| {
            root.reply_count = root.reply_count.saturating_sub(1);
        });
    }
    if snapshot.thread.selected_thread.as_deref() == Some(post_id) {
        let thread_generation = snapshot.thread.thread_generation.wrapping_add(1);
        snapshot.thread = ThreadState {
            thread_generation,
            thread_viewing_latest: true,
            thread_jump_to_latest: true,
            ..ThreadState::default()
        };
    }
}

fn insert_snapshot_post(posts: &mut Vec<Post>, post: Post, max: usize, budget: usize) {
    if posts.iter().any(|existing| existing.id == post.id) {
        return;
    }
    posts.push(post);
    posts.sort_by_key(|post| post.create_at);
    if posts.len() > max {
        let excess = posts.len() - max;
        posts.drain(..excess);
    }
    crate::state::enforce_text_budget(posts, budget);
}

fn neighbor_index(old_active_index: Option<usize>, remaining_len: usize) -> Option<usize> {
    if remaining_len == 0 {
        return None;
    }
    Some(old_active_index.unwrap_or(0).min(remaining_len - 1))
}

fn apply_post_edit_to_snapshot(snapshot: &mut TabSnapshot, post: &Post) {
    for_each_snapshot_post_copy_mut(snapshot, post.id.as_str(), &mut |existing| {
        apply_edit(existing, post);
    });
    if !post.is_pinned {
        snapshot
            .pinned
            .posts
            .retain(|existing| existing.id != post.id);
    }
}

fn reset_snapshot_posts(mut posts: PostsState) -> PostsState {
    posts.refresh_pending = false;
    posts.refresh_failed = false;
    posts.refresh_floor = 0;
    posts.pending_refresh_posts = None;
    posts
}

fn reset_snapshot_thread(mut thread: ThreadState) -> ThreadState {
    thread.thread_refresh_pending = false;
    thread.thread_refresh = false;
    thread.thread_refresh_floor = 0;
    thread
}

fn reset_snapshot_pinned(mut pinned: PinnedState) -> PinnedState {
    pinned.loading = false;
    pinned.generation = pinned.generation.wrapping_add(1);
    pinned
}

fn reset_snapshot_members(mut members: MembersState) -> MembersState {
    members.loading = false;
    members.generation = members.generation.wrapping_add(1);
    members
}

fn apply_edit(existing: &mut Post, post: &Post) {
    if post.edit_at >= existing.edit_at {
        existing.message = post.message.clone();
        existing.is_pinned = post.is_pinned;
        existing.edit_at = post.edit_at;
        existing.props = post.props.clone();
    }
}

#[cfg(test)]
#[path = "../tests/app/tabs.rs"]
mod tests;
