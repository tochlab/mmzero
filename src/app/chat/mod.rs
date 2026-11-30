use std::collections::HashMap;

use crate::attachments::{delete_pasted_image, pasted_image_dir, save_pasted_image};
use crate::avatar;
use crate::display;
use crate::emoji::{self, EmojiTextures};
use crate::images::{ImageCache, ImageKey, ImageSlot, fit_attachment_size};
use crate::markdown::MarkdownCache;
use crate::mattermost::{CustomStatus, FileAttachment, Post, UserProfile};
use crate::reactions::{self, ReactionGroup};
use crate::settings::DEFAULT_FONT_SIZE;
use crate::state::{Action, CustomEmojiState};
use crate::ui;

use super::App;
use super::edit_post::EditComposerOutcome;
use super::events::{AppEvent, TaskKind};
use super::images::attachment_size;
use super::navigation::text_input_has_focus;
use super::profiles::ProfileEntry;

pub(super) const MAX_ATTACHMENTS: usize = 10;

mod menu;
mod message;
mod profile;

use self::menu::thread_context_menu;
use self::message::{
    CardCaches, CardContext, draw_focus_border, draw_or_cull_card, message_card,
    pinned_message_card,
};
pub(super) use self::profile::show_profile_card;

#[derive(Debug, Clone, PartialEq, Default)]
enum MessageAction {
    #[default]
    None,

    OpenThread,

    ShowThreadMenu {
        pos: egui::Pos2,
        copy_text: Option<String>,
        links: Vec<String>,
        images: Vec<FileAttachment>,
        message: String,
        can_open_thread: bool,
        can_edit: bool,
        pinned: bool,
    },

    OpenImage(FileAttachment),

    DownloadFile(FileAttachment),

    OpenUserProfile {
        user_id: String,
        anchor: egui::Rect,
        fallback_name: String,
    },

    ToggleReaction {
        post_id: String,
        emoji_name: String,
        own: bool,
    },

    OpenReactionPicker {
        post_id: String,
    },
}

#[derive(Default)]
struct MessageActions {
    open_thread: Option<String>,
    open_image: Option<FileAttachment>,
    download_file: Option<FileAttachment>,
    profile_request: Option<(String, egui::Rect, String)>,
    toggle_reaction: Option<(String, String, bool)>,
    picker_post: Option<String>,
    menu: Option<ThreadMenu>,
}

impl MessageActions {
    fn record(
        &mut self,
        action: MessageAction,
        post_id: &str,
        channel_id: Option<&str>,
        view_thread_id: Option<&str>,
        followed: bool,
        follow_pending: bool,
    ) {
        match action {
            MessageAction::None => {}
            MessageAction::OpenThread => {
                self.open_thread = Some(post_id.to_owned());
            }
            MessageAction::ShowThreadMenu {
                pos,
                copy_text,
                links,
                images,
                message,
                can_open_thread,
                can_edit,
                pinned,
            } => {
                if let Some(channel_id) = channel_id {
                    self.menu = Some(ThreadMenu {
                        post_id: post_id.to_owned(),
                        channel_id: channel_id.to_owned(),
                        view_thread_id: view_thread_id.map(str::to_owned),
                        copy_text,
                        links,
                        images,
                        message,
                        can_open_thread,
                        can_edit,
                        pinned,
                        followed,
                        follow_pending,
                        pos,
                        fresh: true,
                    });
                }
            }
            MessageAction::OpenImage(file) => self.open_image = Some(file),
            MessageAction::DownloadFile(file) => self.download_file = Some(file),
            MessageAction::OpenUserProfile {
                user_id,
                anchor,
                fallback_name,
            } => self.profile_request = Some((user_id, anchor, fallback_name)),
            MessageAction::ToggleReaction {
                post_id,
                emoji_name,
                own,
            } => self.toggle_reaction = Some((post_id, emoji_name, own)),
            MessageAction::OpenReactionPicker { post_id } => self.picker_post = Some(post_id),
        }
    }
}

pub(super) struct ProfileCardState {
    user_id: String,
    anchor: egui::Rect,
    fallback_name: String,
    opened_frame: u64,
}

#[derive(Debug, Clone)]
pub(super) struct ThreadMenu {
    post_id: String,
    channel_id: String,

    view_thread_id: Option<String>,

    copy_text: Option<String>,

    links: Vec<String>,

    images: Vec<FileAttachment>,

    message: String,

    can_open_thread: bool,
    can_edit: bool,
    pinned: bool,
    followed: bool,
    follow_pending: bool,
    pos: egui::Pos2,
    fresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ThreadMenuAction {
    OpenThread(String),
    EditMessage {
        post_id: String,
        channel_id: String,
        message: String,
    },
    AddReaction(String),
    CopyImage(FileAttachment),
    SetPinned {
        channel_id: String,
        post_id: String,
        pinned: bool,
    },
    SetFollowing {
        thread_id: String,
        following: bool,
    },
}

pub(super) struct SelectionCapture {
    selected_text: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    secondary_click: Option<egui::Pos2>,
}

impl SelectionCapture {
    pub(super) fn new() -> Self {
        let selected_text = std::sync::Arc::new(std::sync::Mutex::new(None));
        Self {
            selected_text,
            secondary_click: None,
        }
    }

    fn secondary_click(&self) -> Option<egui::Pos2> {
        self.secondary_click
    }
}

impl egui::Plugin for SelectionCapture {
    fn debug_name(&self) -> &'static str {
        "MessageSelectionCapture"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::TextSelectionSettled(text) = command
                && let Ok(mut selected_text) = self.selected_text.lock()
            {
                *selected_text = Some(text.clone());
            }
        }
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.secondary_click = None;
        for event in &input.events {
            if let egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: false,
                ..
            } = event
            {
                self.secondary_click = Some(*pos);
            }
        }

        input.events.retain(|event| {
            !matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Secondary,
                    ..
                }
            )
        });
    }
}

fn context_selection(ctx: &egui::Context) -> Option<String> {
    let selection_state = ctx.plugin_opt::<egui::text_selection::LabelSelectionState>()?;
    if !selection_state.lock().has_selection() {
        return None;
    }
    ctx.plugin_opt::<SelectionCapture>()?
        .lock()
        .selected_text
        .lock()
        .ok()
        .and_then(|text| text.clone())
}

pub(super) fn context_secondary_click(ctx: &egui::Context) -> Option<egui::Pos2> {
    ctx.plugin_opt::<SelectionCapture>()?
        .lock()
        .secondary_click()
}

fn menu_matches_view(
    menu: &ThreadMenu,
    active_channel: Option<&str>,
    active_thread: Option<&str>,
) -> bool {
    active_channel == Some(menu.channel_id.as_str())
        && active_thread == menu.view_thread_id.as_deref()
}

fn focus_cleared_by_scroll(
    scroll_anchor: bool,
    key_scrolled: bool,
    pointer_over_history: bool,
    scroll_delta: f32,
    previous_offset: Option<f32>,
    offset: f32,
    pointer_down: bool,
) -> bool {
    if scroll_anchor {
        return false;
    }
    if key_scrolled || (pointer_over_history && scroll_delta != 0.0) {
        return true;
    }
    pointer_down && previous_offset.is_some_and(|previous| (previous - offset).abs() > 0.5)
}

#[derive(Default)]
pub(super) struct ReactionCache {
    entries: HashMap<String, (u128, Vec<ReactionGroup>)>,
}

impl ReactionCache {
    pub(super) fn get_or_compute(
        &mut self,
        post_id: &str,
        hash: u128,
        reactions: &[crate::mattermost::Reaction],
        current_user_id: Option<&str>,
    ) -> &[ReactionGroup] {
        if self.entries.len() >= MAX_HEIGHT_CACHE_ENTRIES {
            self.entries.clear();
        }
        let entry = self
            .entries
            .entry(post_id.to_owned())
            .or_insert_with(|| (hash, reactions::groups(reactions, current_user_id)));
        if entry.0 != hash {
            *entry = (hash, reactions::groups(reactions, current_user_id));
        }
        &entry.1
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Default)]
pub(super) struct HeightCache {
    width_key: u32,
    font_key: u32,
    ppp_key: u32,
    heights: HashMap<String, (u128, f32)>,
}

const MAX_HEIGHT_CACHE_ENTRIES: usize = 8_192;

impl HeightCache {
    fn prepare(&mut self, width: f32, font_size: f32, ppp: f32) {
        let width_key = width.round() as u32;
        let font_key = (font_size * 10.0).round() as u32;
        let ppp_key = (ppp * 10.0).round() as u32;
        if width_key != self.width_key || font_key != self.font_key || ppp_key != self.ppp_key {
            self.heights.clear();
        }
        self.width_key = width_key;
        self.font_key = font_key;
        self.ppp_key = ppp_key;
    }

    fn get(&self, post_id: &str, message_hash: u128) -> Option<f32> {
        self.heights
            .get(post_id)
            .and_then(|(hash, height)| (*hash == message_hash).then_some(*height))
    }

    fn insert(&mut self, post_id: String, message_hash: u128, height: f32) {
        if self.heights.len() >= MAX_HEIGHT_CACHE_ENTRIES {
            self.heights.clear();
        }
        self.heights.insert(post_id, (message_hash, height));
    }

    pub(super) fn clear(&mut self) {
        self.heights.clear();
    }
}

impl App {
    pub(super) fn show_composer(&mut self, ui: &mut egui::Ui) {
        self.show_composer_panel(ui);
    }

    pub(super) fn show_composer_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let in_thread = self.state.thread.selected_thread.is_some();
        let editing = self.edit_post.is_some();
        let request_focus = !editing && self.focus_composer;
        let hint = if in_thread {
            "Reply in thread…"
        } else if self.state.selected_channel.is_none() {
            "Select a channel first…"
        } else {
            "Write a message…"
        };
        let send_label = if in_thread { "Reply" } else { "Send" };
        let composer_key = self.current_composer_key();
        let selected_files = composer_key
            .as_ref()
            .and_then(|key| self.attachments.get(key))
            .cloned()
            .unwrap_or_default();
        let draft_empty = if in_thread {
            self.state.thread.thread_draft.trim().is_empty()
        } else {
            self.state.draft.trim().is_empty()
        };
        let reply_channel = self
            .state
            .thread
            .thread_channel_id
            .clone()
            .or_else(|| self.state.selected_channel.clone());
        let target_available = if in_thread {
            reply_channel.is_some()
        } else {
            self.state.selected_channel.is_some()
        };
        let send_enabled = target_available
            && !self.state.sending()
            && (!draft_empty || !selected_files.is_empty());
        let attach_enabled = !self.state.sending() && reply_channel.is_some();
        let mention_channel = if in_thread {
            reply_channel.clone()
        } else {
            self.state.selected_channel.clone()
        };
        self.prepare_mention_channel(mention_channel.as_deref());
        let modal_open = self.overlays.create_chat.is_some()
            || self.overlays.emoji_picker.is_some()
            || self.overlays.settings_open
            || self.overlays.about_open
            || self.image_viewer.is_some();
        let mut send = false;
        let mut attach = false;
        let mut mention_active = false;
        let mut remove_files = Vec::new();
        let mut edit_outcome = EditComposerOutcome::default();
        egui::Panel::bottom(ui::COMPOSER_PANEL_ID)
            .default_size(ui::composer_panel_height(&ctx))
            .show(ui, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| {
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            if editing {
                                edit_outcome =
                                    self.show_edit_composer_row(ui, self.settings.send_shortcut);
                            } else {
                                remove_files = attachment_chips(ui, &selected_files);
                                let draft = if in_thread {
                                    &mut self.state.thread.thread_draft
                                } else {
                                    &mut self.state.draft
                                };
                                let outcome = ui::composer_row_with_mentions(
                                    ui,
                                    ui::ComposerRow {
                                        draft,
                                        mention_state: &mut self.mention_input,
                                        hint,
                                        send_label,
                                        send_enabled,
                                        attach_enabled,
                                        show_attach: true,
                                        editor_id: None,
                                        send_shortcut: self.settings.send_shortcut,
                                        users: self.mention_users.as_deref().unwrap_or_default(),
                                        loading: self.mention_loading,
                                        error: self.mention_error.as_deref(),
                                        request_focus,
                                    },
                                );
                                send = outcome.send;
                                attach = outcome.attach;
                                mention_active = outcome.mention_active;
                            }
                        });
                });
            });
        if editing {
            if ui::keyboard_available(ui) {
                let escaped = ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if edit_outcome.cancel || escaped {
                    self.cancel_edit_post();
                } else if edit_outcome.save {
                    self.submit_edit_post();
                } else if edit_outcome.mention_active
                    && let Some(channel_id) = reply_channel.clone()
                {
                    self.load_mention_users(channel_id);
                }
            }
            return;
        }
        if request_focus && ui::composer_input_has_focus(&ctx) {
            self.focus_composer = false;
        }
        if ui::keyboard_available(ui) {
            self.attach_pasted_image(&ctx, composer_key.as_deref());
        }
        if mention_active && let Some(channel_id) = reply_channel.clone() {
            self.load_mention_users(channel_id);
        }
        if send {
            self.focus_composer = true;
            if in_thread {
                let (Some(channel_id), Some(root_id)) = (
                    reply_channel.clone(),
                    self.state.thread.selected_thread.clone(),
                ) else {
                    return;
                };
                let message = self.state.thread.thread_draft.clone();
                let files = composer_key
                    .as_ref()
                    .and_then(|key| self.attachments.get(key))
                    .cloned()
                    .unwrap_or_default();
                self.handle_action(Action::SendPost {
                    channel_id,
                    root_id: Some(root_id),
                    message,
                    composer_key: composer_key.clone().unwrap_or_default(),
                    files,
                });
            } else if let Some(channel_id) = self.state.selected_channel.clone() {
                let message = self.state.draft.clone();
                let files = composer_key
                    .as_ref()
                    .and_then(|key| self.attachments.get(key))
                    .cloned()
                    .unwrap_or_default();
                self.handle_action(Action::SendPost {
                    channel_id,
                    root_id: None,
                    message,
                    composer_key: composer_key.clone().unwrap_or_default(),
                    files,
                });
            }
        }
        if let Some(key) = composer_key.as_deref() {
            let emptied = remove_selected_files(&mut self.attachments, key, &remove_files);
            if emptied && !remove_files.is_empty() {
                ui::reset_composer_panel_height(&ctx);
            }
            if attach {
                self.pick_attachments(key.to_owned());
            }
        }
    }

    pub(super) fn current_composer_key(&self) -> Option<String> {
        if let Some(root) = self.state.thread.selected_thread.as_deref() {
            let channel = self
                .state
                .thread
                .thread_channel_id
                .as_deref()
                .or(self.state.selected_channel.as_deref())?;
            return Some(thread_composer_key(channel, root));
        }
        self.state
            .selected_channel
            .as_deref()
            .map(channel_composer_key)
    }

    pub(super) fn show_pinned_panel(&mut self, ui: &mut egui::Ui) {
        if !self.state.pinned.open {
            return;
        }
        let Some(channel_id) = self.state.selected_channel.clone() else {
            self.state.reset_pinned();
            return;
        };
        let width = pinned_panel_width(ui.ctx().content_rect().width());
        let focus_post_id = self.state.posts.focus_post_id.clone();
        let mut close = false;
        let mut retry = false;
        let mut jump = None;
        let mut unpin = None;
        let load_images = self.image_viewer.is_none();
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        {
            let pinned = &self.state.pinned;
            let custom_emoji = &self.state.custom_emoji;
            let markdown = &mut self.markdown;
            let images = &mut self.images;
            let emoji_textures = &mut self.emoji_textures;
            let heights = &mut self.heights;
            let reactions = &mut self.reactions;
            let mut caches = CardCaches {
                images,
                markdown,
                emoji_textures,
                custom_emoji,
                heights,
                reactions,
            };
            let mut card_context = CardContext {
                current_user_id: current_user_id.as_deref(),
                caches: &mut caches,
                load_images,
            };
            egui::Panel::right("pinned-messages")
                .resizable(false)
                .default_size(width)
                .min_size(width)
                .max_size(width)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Pinned messages");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Close").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.separator();
                    if pinned.loading && pinned.posts.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.weak("Loading pinned messages…");
                        });
                        return;
                    }
                    if pinned.failed {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            "Could not load pinned messages",
                        );
                        if ui.button("Retry").clicked() {
                            retry = true;
                        }
                        if pinned.posts.is_empty() {
                            return;
                        }
                    }
                    if pinned.posts.is_empty() {
                        ui.weak("No pinned messages");
                        return;
                    }
                    let area = ui.available_rect_before_wrap();
                    let key_scrolled = ui::keyboard_scroll_in(ui, area, area.height());
                    egui::ScrollArea::vertical()
                        .id_salt(("pinned-messages", channel_id.as_str()))
                        .auto_shrink([false, false])
                        .animated(!key_scrolled)
                        .show(ui, |ui| {
                            for post in &pinned.posts {
                                let focused = focus_post_id.as_deref() == Some(post.id.as_str());
                                let own = current_user_id.as_deref() == Some(post.user_id.as_str());
                                let card = ui
                                    .scope(|ui| {
                                        pinned_message_card(ui, post, own, &mut card_context)
                                    })
                                    .response;
                                if focused {
                                    draw_focus_border(ui, card.rect);
                                }
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Unpin").clicked() {
                                                unpin = Some(post.id.to_string());
                                            }
                                            if ui
                                                .small_button("Jump")
                                                .on_hover_text("Jump to this message")
                                                .clicked()
                                            {
                                                jump = Some(post.id.to_string());
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                            }
                        });
                });
        }
        if close {
            self.state.hide_pinned();
            return;
        }
        if retry {
            self.handle_action(Action::LoadPinned { channel_id });
            return;
        }
        if let Some(post_id) = jump {
            self.handle_action(Action::JumpToPost {
                channel_id,
                post_id,
            });
            return;
        }
        if let Some(post_id) = unpin {
            self.handle_action(Action::SetPostPinned {
                channel_id,
                post_id,
                pinned: false,
            });
        }
    }

    pub(super) fn show_thread_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(root_id) = self.state.thread.selected_thread.clone() else {
            return;
        };
        let root_post = self.state.thread.thread_root_post.clone().or_else(|| {
            self.state
                .posts
                .posts
                .iter()
                .find(|post| post.id == root_id)
                .cloned()
        });
        let reply_channel = self
            .state
            .thread
            .thread_channel_id
            .clone()
            .or_else(|| self.state.selected_channel.clone());
        let channel_label = self
            .state
            .thread
            .thread_channel_id
            .as_deref()
            .map(|channel_id| self.state.channel_label(channel_id).to_owned())
            .filter(|label| !label.is_empty());
        let reply_count = self
            .state
            .thread
            .thread_root_post
            .as_ref()
            .map(|post| post.reply_count)
            .unwrap_or(self.state.thread.thread_posts.len() as i64);
        let can_load_older =
            self.state.thread.can_load_older_thread && !self.state.thread_loading();
        let followed = self.state.is_thread_followed(&root_id);
        let follow_pending = self.state.is_thread_follow_pending(&root_id);
        let stick =
            self.state.thread.thread_viewing_latest || self.state.thread.thread_jump_to_latest;
        let force_bottom = self.state.thread.thread_jump_to_latest;
        let mut close = false;
        let mut follow = None;
        let mut load_older = false;
        let mut reached_latest = false;
        let mut jump_to_latest = false;
        let mut actions = MessageActions::default();
        let scroll_anchor = self.state.thread.thread_scroll_anchor_post_id.clone();
        let focus_post_id = self.state.thread.thread_focus_post_id.clone();
        let previous_offset = self.thread_scroll_offset;
        let mut thread_offset = None;
        let mut clear_focus = false;

        let esc_pressed = !self.overlays.profile_card.is_some()
            && self.edit_post.is_none()
            && self.overlays.thread_menu.is_none()
            && self.overlays.create_chat.is_none()
            && self.overlays.emoji_picker.is_none()
            && !self.overlays.settings_open
            && !self.overlays.about_open
            && self.image_viewer.is_none()
            && ui::keyboard_available(ui)
            && !text_input_has_focus(&ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        self.show_composer_panel(ui);
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        let busy = self.state.thread_loading();
        let thread_posts = &self.state.thread.thread_posts;
        let custom_emoji = &self.state.custom_emoji;
        let load_images = self.image_viewer.is_none();
        let images = &mut self.images;
        let markdown = &mut self.markdown;
        let emoji_textures = &mut self.emoji_textures;
        let heights = &mut self.heights;
        let reactions = &mut self.reactions;
        let mut caches = CardCaches {
            images,
            markdown,
            emoji_textures,
            custom_emoji,
            heights,
            reactions,
        };
        let mut card_context = CardContext {
            current_user_id: current_user_id.as_deref(),
            caches: &mut caches,
            load_images,
        };
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("← Back to channel").clicked() {
                    close = true;
                }
                ui.heading("Thread");
                if let Some(label) = channel_label.as_deref() {
                    ui.label(egui::RichText::new(label).weak());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (label, hint) = if followed {
                        ("Unfollow", "Stop following this thread")
                    } else {
                        ("Follow", "Follow this thread to keep it in Threads")
                    };
                    if ui
                        .add_enabled(!follow_pending, egui::Button::new(label))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        follow = Some(!followed);
                    }
                    ui.label(display::reply_count_label(reply_count));
                });
            });
            ui.separator();

            ui.horizontal(|ui| {
                if can_load_older && ui.button("Show earlier replies").clicked() {
                    load_older = true;
                }
                if !stick && ui.button("↓ Latest replies").clicked() {
                    jump_to_latest = true;
                }
            });

            let area = ui.available_rect_before_wrap();
            let key_scrolled = ui::keyboard_scroll_in(ui, area, area.height());
            let pointer_over_history = ui.rect_contains_pointer(area);
            let scroll_delta = ui.input(|input| input.smooth_scroll_delta());
            let output = egui::ScrollArea::vertical()
                .id_salt(("thread-history", root_id.as_str()))
                .auto_shrink([false, false])
                .stick_to_bottom(stick)
                .animated(!force_bottom && !key_scrolled)
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    let font_size = ui
                        .style()
                        .text_styles
                        .get(&egui::TextStyle::Body)
                        .map(|font_id| font_id.size)
                        .unwrap_or(12.0);
                    card_context.caches.heights.prepare(
                        ui.clip_rect().width(),
                        font_size,
                        ui.ctx().pixels_per_point(),
                    );
                    if let Some(root) = root_post.as_ref() {
                        let own = current_user_id.as_deref() == Some(root.user_id.as_str());
                        let rendered =
                            ui.scope(|ui| message_card(ui, root, false, own, &mut card_context));
                        if focus_post_id.as_deref() == Some(root.id.as_str()) {
                            draw_focus_border(ui, rendered.response.rect);
                        }
                        actions.record(
                            rendered.inner,
                            &root.id,
                            reply_channel.as_deref(),
                            Some(&root_id),
                            followed,
                            follow_pending,
                        );
                        ui.add_space(6.0);
                    } else {
                        ui.label("The original message is not in the loaded history");
                        ui.add_space(6.0);
                    }
                    if thread_posts.is_empty() {
                        if busy {
                            ui.add_space(12.0);
                            ui.add(egui::Spinner::new().size(18.0));
                        } else {
                            ui.label("No replies yet");
                        }
                    }
                    for post in thread_posts {
                        let own = current_user_id.as_deref() == Some(post.user_id.as_str());
                        let action = draw_or_cull_card(
                            ui,
                            post,
                            false,
                            own,
                            &mut card_context,
                            focus_post_id.as_deref() == Some(post.id.as_str()),
                            scroll_anchor.as_deref() == Some(post.id.as_str()),
                        );
                        actions.record(
                            action,
                            &post.id,
                            reply_channel.as_deref(),
                            Some(&root_id),
                            followed,
                            follow_pending,
                        );
                    }
                    if force_bottom {
                        ui.scroll_to_cursor_animation(
                            Some(egui::Align::BOTTOM),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                });
            let offset = output.state.clamped_offset().y;
            clear_focus = focus_cleared_by_scroll(
                scroll_anchor.is_some(),
                key_scrolled,
                pointer_over_history,
                scroll_delta.y,
                previous_offset,
                offset,
                ui.input(|input| input.pointer.any_down()),
            );
            thread_offset = Some(offset);
            reached_latest = output.state.clamped_offset().y + output.inner_rect.height()
                >= output.content_size.y - 12.0;
        });
        if let Some(offset) = thread_offset {
            self.thread_scroll_offset = Some(offset);
        }
        if clear_focus {
            self.state.thread.thread_focus_post_id = None;
        }
        self.state.thread.thread_scroll_anchor_post_id = None;

        if close || esc_pressed {
            self.overlays.profile_card = None;
            self.close_thread_view();
            self.focus_composer = true;
            return;
        }
        self.apply_message_actions(actions);
        if let Some(following) = follow {
            self.set_thread_following(root_id.clone(), following);
        }
        if jump_to_latest {
            self.state.thread.thread_viewing_latest = true;
            self.state.thread.thread_jump_to_latest = true;
        } else if load_older {
            self.handle_action(Action::LoadOlderThread);
        } else {
            self.state.thread.thread_viewing_latest = reached_latest;
            self.state.thread.thread_jump_to_latest = false;
        }
        if !load_older && let Some(action) = self.state.mark_current_thread_read() {
            self.handle_action(action);
        }
    }

    fn pick_attachments(&mut self, composer_key: String) {
        self.attachment_picker = Some((self.state.login_generation, composer_key));
        self.file_dialog.pick_multiple();
    }

    fn attach_pasted_image(&mut self, ctx: &egui::Context, composer_key: Option<&str>) {
        let Some(key) = composer_key else {
            return;
        };
        if !ui::composer_input_has_focus(ctx) {
            return;
        }
        let Some(image) = ui::take_pasted_image(ctx) else {
            return;
        };
        match save_pasted_image(&image) {
            Ok(path) => {
                let selected = self.attachments.entry(key.to_owned()).or_default();
                if selected.len() >= MAX_ATTACHMENTS {
                    delete_pasted_image(&path);
                    self.state.set_status(format!(
                        "At most {MAX_ATTACHMENTS} files can be attached to one message"
                    ));
                } else {
                    selected.push(path);
                }
            }
            Err(error) => self.state.set_error_status(error),
        }
    }

    pub(super) fn clear_attachments(&mut self) {
        for paths in self.attachments.values() {
            for path in paths {
                delete_pasted_image(path);
            }
        }
        self.attachments.clear();
        self.attachment_picker = None;
        self.file_dialog = super::new_file_dialog();

        let _ = std::fs::remove_dir(pasted_image_dir());
        ui::reset_composer_panel_height(&self.events.ctx);
    }

    pub(super) fn show_channel(&mut self, ui: &mut egui::Ui) {
        let channel_id = self.state.selected_channel.clone();
        let mut actions = MessageActions::default();
        let mut load_older = false;
        let mut jump_to_latest = false;
        let mut reload_latest = false;
        let mut toggle_pinned = false;
        let mut reached_latest = false;
        let mut history_offset = None;
        let mut clear_focus = false;
        let previous_offset = self.history_scroll_offset;

        let label = channel_id
            .as_deref()
            .map(|channel_id| {
                let label = self.state.channel_label(channel_id);
                if label.is_empty() {
                    "Channel".to_owned()
                } else {
                    label.to_owned()
                }
            })
            .unwrap_or_default();
        let stick = self.state.posts.viewing_latest_messages || self.state.posts.jump_to_latest;
        let force_bottom = self.state.posts.jump_to_latest;
        let unread_marker = channel_id.as_deref().and_then(|channel_id| {
            let unread = self.state.unread_for(channel_id)?;
            if !unread.is_unread() {
                return None;
            }
            Some(
                self.read_markers
                    .get(channel_id)
                    .copied()
                    .unwrap_or(unread.last_viewed_at),
            )
        });
        let busy = self.state.posts_loading();
        let can_load_older = self.state.posts.can_load_older;
        let latest_loaded = self.state.posts.latest_loaded;
        let viewing_latest = self.state.posts.viewing_latest_messages && latest_loaded;
        let focus_post_id = self.state.posts.focus_post_id.clone();
        let pinned_known = self.state.pinned.loaded
            && self.state.pinned.channel_id.as_deref() == channel_id.as_deref();
        let pinned_count = if pinned_known {
            self.state.pinned.posts.len()
        } else {
            0
        };
        let show_pinned = pinned_known && pinned_count > 0;
        let channel_favorite = channel_id
            .as_deref()
            .is_some_and(|id| self.state.is_favorite_channel(id));
        let channel_favorite_pending = channel_id
            .as_deref()
            .is_some_and(|id| self.state.is_channel_favorite_pending(id));
        let mut toggle_favorite = None;
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        let posts = &self.state.posts.posts;
        let posts_empty = posts.is_empty();
        let scroll_anchor = self.state.posts.scroll_anchor_post_id.clone();
        let custom_emoji = &self.state.custom_emoji;
        let load_images = self.image_viewer.is_none();
        let images = &mut self.images;
        let markdown = &mut self.markdown;
        let emoji_textures = &mut self.emoji_textures;
        let heights = &mut self.heights;
        let reactions = &mut self.reactions;

        egui::CentralPanel::default().show(ui, |ui| {
            let Some(channel_id) = channel_id.as_deref() else {
                ui.centered_and_justified(|ui| {
                    ui.label(if busy {
                        "Loading…"
                    } else {
                        "Select a channel"
                    });
                });
                return;
            };

            ui.horizontal(|ui| {
                let title_size = ui
                    .style()
                    .text_styles
                    .get(&egui::TextStyle::Body)
                    .map(|font| font.size)
                    .unwrap_or(DEFAULT_FONT_SIZE);
                ui.label(egui::RichText::new(&label).size(title_size));
                let (mark, hint) = if channel_favorite {
                    ("★", "Remove from Favorites")
                } else {
                    ("☆", "Add to Favorites")
                };
                let star_size = ui.spacing().interact_size.y;
                let star = egui::Button::new(egui::RichText::new(mark).size(title_size + 3.0))
                    .frame(false)
                    .min_size(egui::vec2(star_size, star_size));
                let star_response = ui.add_enabled(!channel_favorite_pending, star);
                star_response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        ui.is_enabled(),
                        channel_favorite,
                        "Favorite channel",
                    )
                });
                if star_response.on_hover_text(hint).clicked() {
                    toggle_favorite = Some(!channel_favorite);
                }
                if show_pinned {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(format!("📌 Pinned ({pinned_count})")).clicked() {
                            toggle_pinned = true;
                        }
                    });
                }
            });
            ui.separator();

            ui.horizontal(|ui| {
                if can_load_older
                    && !busy
                    && !posts_empty
                    && ui.button("Load earlier messages").clicked()
                {
                    load_older = true;
                }
                if !viewing_latest && !posts_empty && ui.button("↓ Latest messages").clicked() {
                    if latest_loaded {
                        jump_to_latest = true;
                    } else {
                        reload_latest = true;
                    }
                }
            });

            let area = ui.available_rect_before_wrap();
            let key_scrolled = ui::keyboard_scroll_in(ui, area, area.height());
            let pointer_over_history = ui.rect_contains_pointer(area);
            let scroll_delta = ui.input(|input| input.smooth_scroll_delta());
            let output = egui::ScrollArea::vertical()
                .id_salt(("channel-message-history", channel_id))
                .auto_shrink([false, false])
                .stick_to_bottom(stick)
                .animated(!force_bottom && !key_scrolled)
                .show(ui, |ui| {
                    if posts_empty {
                        if busy {
                            ui.add_space(12.0);
                            ui.add(egui::Spinner::new().size(18.0));
                        } else {
                            ui.label("No messages in this channel yet");
                        }
                        return;
                    }
                    let mut current_day = None;
                    let mut divider_shown = unread_marker.is_none();
                    let font_size = ui
                        .style()
                        .text_styles
                        .get(&egui::TextStyle::Body)
                        .map(|font_id| font_id.size)
                        .unwrap_or(12.0);
                    heights.prepare(
                        ui.clip_rect().width(),
                        font_size,
                        ui.ctx().pixels_per_point(),
                    );
                    let mut caches = CardCaches {
                        images,
                        markdown,
                        emoji_textures,
                        custom_emoji,
                        heights,
                        reactions,
                    };
                    let mut card_context = CardContext {
                        current_user_id: current_user_id.as_deref(),
                        caches: &mut caches,
                        load_images,
                    };
                    for post in posts {
                        let day = display::local_day(post.create_at);
                        if day != current_day {
                            current_day = day;
                            if day.is_some() {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(display::format_date_local(post.create_at))
                                        .strong()
                                        .color(ui.visuals().weak_text_color()),
                                );
                            }
                        }
                        if !divider_shown
                            && unread_marker.is_some_and(|marker| post.create_at > marker)
                        {
                            divider_shown = true;
                            ui.horizontal(|ui| {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new("Unread")
                                        .strong()
                                        .color(ui.visuals().warn_fg_color),
                                );
                                ui.separator();
                            });
                        }
                        let own = current_user_id.as_deref() == Some(post.user_id.as_str());
                        let action = draw_or_cull_card(
                            ui,
                            post,
                            true,
                            own,
                            &mut card_context,
                            focus_post_id.as_deref() == Some(post.id.as_str()),
                            scroll_anchor.as_deref() == Some(post.id.as_str()),
                        );
                        actions.record(
                            action,
                            &post.id,
                            Some(channel_id),
                            None,
                            self.state.is_thread_followed(&post.id),
                            self.state.is_thread_follow_pending(&post.id),
                        );
                    }
                    if force_bottom {
                        ui.scroll_to_cursor_animation(
                            Some(egui::Align::BOTTOM),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                });
            let offset = output.state.clamped_offset().y;
            clear_focus = focus_cleared_by_scroll(
                scroll_anchor.is_some(),
                key_scrolled,
                pointer_over_history,
                scroll_delta.y,
                previous_offset,
                offset,
                ui.input(|input| input.pointer.any_down()),
            );
            history_offset = Some(offset);
            reached_latest = output.state.clamped_offset().y + output.inner_rect.height()
                >= output.content_size.y - 12.0;
        });
        if let Some(offset) = history_offset {
            self.history_scroll_offset = Some(offset);
        }
        if clear_focus {
            self.state.posts.focus_post_id = None;
        }
        self.state.posts.scroll_anchor_post_id = None;

        if let Some(channel_id) = channel_id.clone()
            && toggle_pinned
        {
            self.handle_action(Action::TogglePinned { channel_id });
        }
        if let Some(favorite) = toggle_favorite
            && let Some(channel_id) = channel_id.clone()
        {
            self.set_channel_favorite(channel_id, favorite);
        }
        if reload_latest {
            if let Some(channel_id) = channel_id.clone() {
                self.state.posts.focus_post_id = None;
                self.handle_action(Action::LoadPosts(channel_id));
            }
            return;
        }

        if load_older {
            self.handle_action(Action::LoadOlderPosts);
        }

        if jump_to_latest && latest_loaded {
            self.state.posts.jump_to_latest = true;
        } else if !posts_empty {
            self.state.posts.jump_to_latest = false;
        }
        if self.apply_message_actions(actions) {
            return;
        }

        if channel_id.is_some() && !load_older {
            self.state.posts.viewing_latest_messages = latest_loaded && reached_latest;
            if latest_loaded && reached_latest {
                if let Some(action) = self.state.mark_current_channel_read() {
                    self.handle_action(action);
                } else if let Some(delay) = self.state.channel_read_retry_delay() {
                    self.events.request_repaint_after(delay);
                }
            }
        }
    }

    fn apply_message_actions(&mut self, actions: MessageActions) -> bool {
        if let Some(menu) = actions.menu {
            self.overlays.thread_menu = Some(menu);
        }
        if let Some(file) = actions.open_image {
            self.open_image_viewer(file);
        }
        if let Some((user_id, anchor, fallback_name)) = actions.profile_request {
            self.open_user_profile(user_id, anchor, fallback_name);
        }
        if let Some(file) = actions.download_file {
            self.start_download(file);
        }
        if let Some((post_id, emoji_name, own)) = actions.toggle_reaction {
            self.handle_action(Action::ToggleReaction {
                post_id,
                emoji_name,
                own,
            });
        }
        if let Some(post_id) = actions.picker_post {
            self.open_emoji_picker(post_id);
        }
        if let Some(post_id) = actions.open_thread {
            self.overlays.profile_card = None;
            self.focus_composer = true;
            self.handle_action(Action::LoadThread(post_id));
            return true;
        }
        false
    }

    pub(super) fn show_thread_context_menu(&mut self, ctx: &egui::Context) {
        if self.overlays.thread_menu.as_ref().is_some_and(|menu| {
            let active_channel = self
                .state
                .thread
                .thread_channel_id
                .as_deref()
                .or(self.state.selected_channel.as_deref());
            !menu_matches_view(
                menu,
                active_channel,
                self.state.thread.selected_thread.as_deref(),
            )
        }) {
            self.overlays.thread_menu = None;
            return;
        }
        match thread_context_menu(ctx, &mut self.overlays.thread_menu) {
            Some(ThreadMenuAction::OpenThread(post_id)) => {
                self.handle_action(Action::LoadThread(post_id));
            }
            Some(ThreadMenuAction::EditMessage {
                post_id,
                channel_id,
                message,
            }) => {
                self.open_edit_post(post_id, channel_id, message);
            }
            Some(ThreadMenuAction::AddReaction(post_id)) => {
                self.open_emoji_picker(post_id);
            }
            Some(ThreadMenuAction::CopyImage(file)) => {
                self.start_copy_image(file);
            }
            Some(ThreadMenuAction::SetPinned {
                channel_id,
                post_id,
                pinned,
            }) => {
                self.handle_action(Action::SetPostPinned {
                    channel_id,
                    post_id,
                    pinned,
                });
            }
            Some(ThreadMenuAction::SetFollowing {
                thread_id,
                following,
            }) => {
                self.handle_action(Action::SetThreadFollowing {
                    thread_id,
                    following,
                });
            }
            None => {}
        }
    }
}

impl App {
    pub(super) fn open_user_profile(
        &mut self,
        user_id: String,
        anchor: egui::Rect,
        fallback_name: String,
    ) {
        self.overlays.profile_card = Some(ProfileCardState {
            user_id: user_id.clone(),
            anchor,
            fallback_name,
            opened_frame: self.events.ctx.cumulative_frame_nr(),
        });
        self.load_user_profile(user_id);
    }

    pub(super) fn open_direct_chat(&mut self, user_id: String, author_name: String) -> Option<u64> {
        self.requests.direct_chat = self.requests.direct_chat.wrapping_add(1);
        let request_id = self.requests.direct_chat;
        if let Some(channel_id) = self
            .state
            .direct_channels
            .iter()
            .find(|channel| {
                channel.channel_type == "D"
                    && channel.peer_id(self.state.current_user_id().unwrap_or_default())
                        == Some(user_id.as_str())
            })
            .map(|channel| channel.id.clone())
        {
            self.focus_composer = true;
            self.overlays.profile_card = None;
            self.handle_action(Action::LoadPosts(channel_id));
            return None;
        }
        let api = self.state.api.clone()?;
        let events = self.sender();
        let requested_author_name = author_name.clone();
        self.spawn_task(TaskKind::DirectChat, async move {
            let result = api.direct_channel(&user_id).await;
            events.send_app(AppEvent::DirectChatOpened {
                request_id,
                author_name: requested_author_name,
                result,
            });
        });
        Some(request_id)
    }
}

fn channel_composer_key(channel_id: &str) -> String {
    format!("channel:{channel_id}")
}

fn thread_composer_key(channel_id: &str, root_id: &str) -> String {
    format!("thread:{channel_id}:{root_id}")
}

fn attachment_chips(ui: &mut egui::Ui, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut remove = Vec::new();
    if !files.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for path in files {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Attachment");
                let response = ui.small_button(format!("{name}  ×"));
                if response.clicked() {
                    remove.push(path.clone());
                }
                response.on_hover_text(path.display().to_string());
            }
        });
    }
    remove
}

pub(super) fn merge_attachments(
    selected: &mut Vec<std::path::PathBuf>,
    paths: &[std::path::PathBuf],
) -> (usize, usize) {
    let mut added = 0;
    let mut skipped = 0;
    for path in paths {
        if !path.is_file() {
            skipped += 1;
            continue;
        }
        if selected.contains(path) {
            continue;
        }
        if selected.len() >= MAX_ATTACHMENTS {
            skipped += 1;
            continue;
        }
        selected.push(path.clone());
        added += 1;
    }
    (added, skipped)
}

fn remove_selected_files(
    attachments: &mut HashMap<String, Vec<std::path::PathBuf>>,
    key: &str,
    remove: &[std::path::PathBuf],
) -> bool {
    if !remove.is_empty()
        && let Some(files) = attachments.get_mut(key)
    {
        let mut removed = Vec::new();
        for path in remove {
            if let Some(index) = files.iter().position(|file| file == path) {
                files.remove(index);
                removed.push(path.clone());
            }
        }
        if files.is_empty() {
            attachments.remove(key);
        }
        for path in removed {
            delete_pasted_image(&path);
        }
    }
    attachments.get(key).is_none_or(Vec::is_empty)
}

fn pinned_panel_width(window_width: f32) -> f32 {
    let window_width = if window_width.is_finite() && window_width > 0.0 {
        window_width
    } else {
        1180.0
    };
    let maximum = (window_width * 0.4).max(160.0);
    (window_width * 0.3).clamp(200.0, 360.0).min(maximum)
}

#[cfg(test)]
mod cull_stats {
    use std::cell::Cell;

    thread_local! {
        static DRAWN: Cell<usize> = const { Cell::new(0) };
        static CULLED: Cell<usize> = const { Cell::new(0) };
    }

    pub fn drawn_add() {
        DRAWN.with(|count| count.set(count.get() + 1));
    }

    pub fn culled_add() {
        CULLED.with(|count| count.set(count.get() + 1));
    }

    pub fn reset() {
        DRAWN.with(|count| count.set(0));
        CULLED.with(|count| count.set(0));
    }

    pub fn drawn() -> usize {
        DRAWN.with(Cell::get)
    }

    pub fn culled() -> usize {
        CULLED.with(Cell::get)
    }
}

#[cfg(test)]
mod tests;
