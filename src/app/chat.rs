use std::collections::HashMap;

use eframe::egui;

use crate::avatar;
use crate::display;
use crate::emoji::{self, EmojiTextures};
use crate::images::{ImageCache, ImageKey, ImageSlot, fit_attachment_size};
use crate::markdown::MarkdownCache;
use crate::mattermost::{CustomStatus, FileAttachment, Post, UserProfile};
use crate::reactions;
use crate::state::{Action, CustomEmojiState, UiEvent};
use crate::ui;

use super::App;
use super::events::TaskKind;
use super::images::attachment_size;
use super::navigation::text_input_has_focus;
use super::profiles::ProfileEntry;

pub(super) const MAX_ATTACHMENTS: usize = 10;

#[derive(Debug, Clone, PartialEq, Default)]
enum MessageAction {
    #[default]
    None,

    OpenThread,

    ShowThreadMenu {
        pos: egui::Pos2,
        copy_text: Option<String>,
        links: Vec<String>,
        message: String,
        can_open_thread: bool,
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

    message: String,

    can_open_thread: bool,
    pinned: bool,
    pos: egui::Pos2,
    fresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ThreadMenuAction {
    OpenThread(String),
    AddReaction(String),
    SetPinned {
        channel_id: String,
        post_id: String,
        pinned: bool,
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

impl App {
    pub(super) fn show_composer(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let request_focus = self.focus_composer;
        let hint = if self.state.selected_channel.is_none() {
            "Select a channel first…"
        } else {
            "Write a message…"
        };
        let composer_key = self.current_composer_key();
        let selected_files = composer_key
            .as_ref()
            .and_then(|key| self.attachments.get(key))
            .cloned()
            .unwrap_or_default();
        let enabled = self.state.selected_channel.is_some()
            && self.state.thread.selected_thread.is_none()
            && !self.state.busy
            && (!self.state.draft.trim().is_empty() || !selected_files.is_empty());
        let ctrl_enter = ctx.input(ctrl_enter_pressed);
        let mention_channel = self.state.selected_channel.clone();
        self.prepare_mention_channel(mention_channel.as_deref());
        let mut send = false;
        let mut attach = false;
        let mut mention_active = false;
        let mut remove_files = Vec::new();
        egui::Panel::bottom(ui::COMPOSER_PANEL_ID)
            .default_size(ui::composer_panel_height(&ctx))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        connection_indicator_row(
                            ui,
                            self.state.ws_connected,
                            self.state.unread.unread_initialized,
                        );
                        remove_files = attachment_chips(ui, &selected_files);
                        ((send, attach), mention_active) = ui::composer_row_with_mentions(
                            ui,
                            &mut self.state.draft,
                            hint,
                            "Send",
                            enabled,
                            !self.state.busy && self.state.selected_channel.is_some(),
                            ctrl_enter,
                            self.mention_users.as_deref().unwrap_or_default(),
                            self.mention_loading,
                            self.mention_error.as_deref(),
                            &mut self.mention_input,
                            request_focus,
                        );
                    });
            });
        if request_focus && ui::composer_input_has_focus(&ctx) {
            self.focus_composer = false;
        }
        self.attach_pasted_image(&ctx, composer_key.as_deref());
        if mention_active && let Some(channel_id) = self.state.selected_channel.clone() {
            self.load_mention_users(channel_id);
        }
        if send && let Some(channel_id) = self.state.selected_channel.clone() {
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
        {
            let pinned = &self.state.pinned;
            let custom_emoji = &self.state.custom_emoji;
            let markdown = &mut self.markdown;
            let images = &mut self.images;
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
                    egui::ScrollArea::vertical()
                        .id_salt(("pinned-messages", channel_id.as_str()))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for post in &pinned.posts {
                                let focused = focus_post_id.as_deref() == Some(post.id.as_str());
                                let mut frame = egui::Frame::new()
                                    .fill(ui.visuals().faint_bg_color)
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(8, 6));
                                if focused {
                                    frame = frame.stroke(ui.visuals().selection.stroke);
                                }
                                let author = if post.username.trim().is_empty() {
                                    crate::mattermost::UNKNOWN_USER
                                } else {
                                    &post.username
                                };
                                let card = frame.show(ui, |ui| {
                                    ui.horizontal_top(|ui| {
                                        avatar::user_avatar(
                                            ui,
                                            &post.user_id,
                                            author,
                                            avatar::PINNED_SIZE,
                                            images,
                                            load_images,
                                        );
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(author).strong(),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.small(display::format_timestamp_local(
                                                    post.create_at,
                                                ))
                                                .on_hover_text(display::format_full_local(
                                                    post.create_at,
                                                ));
                                            });
                                            let preview = pinned_preview(&post.message);
                                            if !preview.is_empty() {
                                                markdown.render(ui, &preview, custom_emoji);
                                            }
                                            if !post.metadata.files.is_empty() {
                                                let names = post
                                                    .metadata
                                                    .files
                                                    .iter()
                                                    .take(3)
                                                    .map(FileAttachment::display_name)
                                                    .collect::<Vec<_>>()
                                                    .join(", ");
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(format!("📎 {names}"))
                                                            .weak(),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        });
                                    });
                                });
                                if card
                                    .response
                                    .interact(egui::Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Jump to this message")
                                    .clicked()
                                {
                                    jump = Some(post.id.to_string());
                                }
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Unpin").clicked() {
                                                unpin = Some(post.id.to_string());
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
        self.prepare_mention_channel(reply_channel.as_deref());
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
        let can_load_older = self.state.thread.can_load_older_thread && !self.state.busy;
        let stick =
            self.state.thread.thread_viewing_latest || self.state.thread.thread_jump_to_latest;
        let force_bottom = self.state.thread.thread_jump_to_latest;
        let composer_key = self.current_composer_key();
        let request_focus = self.focus_composer;
        let selected_files = composer_key
            .as_ref()
            .and_then(|key| self.attachments.get(key))
            .cloned()
            .unwrap_or_default();
        let send_enabled = !self.state.busy
            && (!self.state.thread.thread_draft.trim().is_empty() || !selected_files.is_empty());
        let ctrl_enter = ctx.input(ctrl_enter_pressed);
        let mut close = false;
        let mut load_older = false;
        let mut send_reply = false;
        let mut attach = false;
        let mut mention_active = false;
        let mut remove_files = Vec::new();
        let mut reached_latest = false;
        let mut jump_to_latest = false;
        let mut open_image = None;
        let mut download_file = None;
        let mut menu_request = None;
        let mut profile_request = None;
        let mut toggle_reaction = None;
        let mut pick_reaction_for = None;
        let scroll_anchor = self.state.thread.thread_scroll_anchor_post_id.clone();

        let esc_pressed = !self.profile_card.is_some()
            && !text_input_has_focus(&ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::Panel::bottom(ui::COMPOSER_PANEL_ID)
            .default_size(ui::composer_panel_height(&ctx))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        connection_indicator_row(
                            ui,
                            self.state.ws_connected,
                            self.state.unread.unread_initialized,
                        );
                        remove_files = attachment_chips(ui, &selected_files);
                        ((send_reply, attach), mention_active) = ui::composer_row_with_mentions(
                            ui,
                            &mut self.state.thread.thread_draft,
                            "Reply in thread…",
                            "Reply",
                            send_enabled,
                            !self.state.busy && reply_channel.is_some(),
                            ctrl_enter,
                            self.mention_users.as_deref().unwrap_or_default(),
                            self.mention_loading,
                            self.mention_error.as_deref(),
                            &mut self.mention_input,
                            request_focus,
                        );
                    });
            });
        if request_focus && ui::composer_input_has_focus(&ctx) {
            self.focus_composer = false;
        }
        self.attach_pasted_image(&ctx, composer_key.as_deref());
        if mention_active && let Some(channel_id) = reply_channel.clone() {
            self.load_mention_users(channel_id);
        }
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        let busy = self.state.busy;
        let thread_posts = &self.state.thread.thread_posts;
        let custom_emoji = &self.state.custom_emoji;
        let load_images = self.image_viewer.is_none();
        let images = &mut self.images;
        let markdown = &mut self.markdown;
        let emoji_textures = &mut self.emoji_textures;
        let heights = &mut self.heights;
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
                    ui.label(display::reply_count_label(reply_count));
                });
            });
            ui.separator();

            let root_scroll_id = ("thread-root", root_id.as_str());
            egui::ScrollArea::vertical()
                .id_salt(root_scroll_id)
                .max_height(180.0)
                .show(ui, |ui| {
                    if let Some(root) = root_post.as_ref() {
                        let own = current_user_id.as_deref() == Some(root.user_id.as_str());

                        match message_card(
                            ui,
                            root,
                            false,
                            own,
                            current_user_id.as_deref(),
                            images,
                            markdown,
                            emoji_textures,
                            custom_emoji,
                            load_images,
                        ) {
                            MessageAction::OpenImage(file) => open_image = Some(file),
                            MessageAction::DownloadFile(file) => download_file = Some(file),
                            MessageAction::OpenUserProfile {
                                user_id,
                                anchor,
                                fallback_name,
                            } => profile_request = Some((user_id, anchor, fallback_name)),
                            MessageAction::ShowThreadMenu {
                                pos,
                                copy_text,
                                links,
                                message,
                                can_open_thread,
                                pinned,
                            } => {
                                if let Some(channel_id) = reply_channel.as_deref() {
                                    menu_request = Some(ThreadMenu {
                                        post_id: root.id.to_string(),
                                        channel_id: channel_id.to_owned(),
                                        view_thread_id: Some(root_id.clone()),
                                        copy_text,
                                        links,
                                        message,
                                        can_open_thread,
                                        pinned,
                                        pos,
                                        fresh: true,
                                    });
                                }
                            }
                            MessageAction::ToggleReaction {
                                post_id,
                                emoji_name,
                                own,
                            } => toggle_reaction = Some((post_id, emoji_name, own)),
                            MessageAction::OpenReactionPicker { post_id } => {
                                pick_reaction_for = Some(post_id);
                            }
                            _ => {}
                        }
                    } else {
                        ui.label("The original message is not in the loaded history");
                    }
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
            let output = egui::ScrollArea::vertical()
                .id_salt(("thread-replies", root_id.as_str()))
                .auto_shrink([false, false])
                .stick_to_bottom(stick)
                .animated(!force_bottom && !key_scrolled)
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    if thread_posts.is_empty() {
                        ui.label(if busy {
                            "Loading replies…"
                        } else {
                            "No replies yet"
                        });
                    }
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
                    };
                    for post in thread_posts {
                        let own = current_user_id.as_deref() == Some(post.user_id.as_str());
                        let action = draw_or_cull_card(
                            ui,
                            post,
                            false,
                            own,
                            current_user_id.as_deref(),
                            &mut caches,
                            load_images,
                            false,
                            scroll_anchor.as_deref() == Some(post.id.as_str()),
                        );
                        match action {
                            MessageAction::OpenImage(file) => open_image = Some(file),
                            MessageAction::DownloadFile(file) => download_file = Some(file),
                            MessageAction::OpenUserProfile {
                                user_id,
                                anchor,
                                fallback_name,
                            } => profile_request = Some((user_id, anchor, fallback_name)),
                            MessageAction::ToggleReaction {
                                post_id,
                                emoji_name,
                                own,
                            } => toggle_reaction = Some((post_id, emoji_name, own)),
                            MessageAction::OpenReactionPicker { post_id } => {
                                pick_reaction_for = Some(post_id);
                            }
                            MessageAction::ShowThreadMenu {
                                pos,
                                copy_text,
                                links,
                                message,
                                can_open_thread,
                                pinned,
                            } => {
                                if let Some(channel_id) = reply_channel.as_deref() {
                                    menu_request = Some(ThreadMenu {
                                        post_id: post.id.to_string(),
                                        channel_id: channel_id.to_owned(),
                                        view_thread_id: Some(root_id.clone()),
                                        copy_text,
                                        links,
                                        message,
                                        can_open_thread,
                                        pinned,
                                        pos,
                                        fresh: true,
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                    if force_bottom {
                        ui.scroll_to_cursor_animation(
                            Some(egui::Align::BOTTOM),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                });
            reached_latest = output.state.clamped_offset().y + output.inner_rect.height()
                >= output.content_size.y - 12.0;
        });
        self.state.thread.thread_scroll_anchor_post_id = None;

        if close || esc_pressed {
            self.profile_card = None;
            self.close_thread_view();
            self.focus_composer = true;
            return;
        }
        if let Some(file) = open_image {
            self.open_image_viewer(file);
        }
        if let Some((user_id, anchor, fallback_name)) = profile_request {
            self.open_user_profile(user_id, anchor, fallback_name);
        }
        if let Some(menu) = menu_request {
            self.thread_menu = Some(menu);
        }
        if let Some(file) = download_file {
            self.start_download(file);
        }
        if let Some((post_id, emoji_name, own)) = toggle_reaction {
            self.handle_action(Action::ToggleReaction {
                post_id,
                emoji_name,
                own,
            });
        }
        if let Some(post_id) = pick_reaction_for {
            self.open_emoji_picker(post_id);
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
        if send_reply && let Some(channel_id) = reply_channel {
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
        let mut open_thread = None;
        let mut open_image = None;
        let mut download_file = None;
        let mut menu_request = None;
        let mut profile_request = None;
        let mut load_older = false;
        let mut jump_to_latest = false;
        let mut reload_latest = false;
        let mut toggle_pinned = false;
        let mut reached_latest = false;
        let mut toggle_reaction = None;
        let mut pick_reaction_for = None;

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
        let busy = self.state.busy;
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
                ui.heading(&label);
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

            let key_scrolled = ui::keyboard_scroll(ui, ui.available_height());
            let output = egui::ScrollArea::vertical()
                .id_salt(("channel-message-history", channel_id))
                .auto_shrink([false, false])
                .stick_to_bottom(stick)
                .animated(!force_bottom && !key_scrolled)
                .show(ui, |ui| {
                    if posts_empty {
                        ui.label(if busy {
                            "Loading messages…"
                        } else {
                            "No messages in this channel yet"
                        });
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
                            current_user_id.as_deref(),
                            &mut caches,
                            load_images,
                            focus_post_id.as_deref() == Some(post.id.as_str()),
                            scroll_anchor.as_deref() == Some(post.id.as_str()),
                        );
                        match action {
                            MessageAction::OpenThread => open_thread = Some(post.id.to_string()),
                            MessageAction::ShowThreadMenu {
                                pos,
                                copy_text,
                                links,
                                message,
                                can_open_thread,
                                pinned,
                            } => {
                                menu_request = Some(ThreadMenu {
                                    post_id: post.id.to_string(),
                                    channel_id: channel_id.to_owned(),
                                    view_thread_id: None,
                                    copy_text,
                                    links,
                                    message,
                                    can_open_thread,
                                    pinned,
                                    pos,
                                    fresh: true,
                                });
                            }
                            MessageAction::OpenImage(file) => open_image = Some(file),
                            MessageAction::DownloadFile(file) => download_file = Some(file),
                            MessageAction::OpenUserProfile {
                                user_id,
                                anchor,
                                fallback_name,
                            } => profile_request = Some((user_id, anchor, fallback_name)),
                            MessageAction::ToggleReaction {
                                post_id,
                                emoji_name,
                                own,
                            } => toggle_reaction = Some((post_id, emoji_name, own)),
                            MessageAction::OpenReactionPicker { post_id } => {
                                pick_reaction_for = Some(post_id);
                            }
                            MessageAction::None => {}
                        }
                    }
                    if force_bottom {
                        ui.scroll_to_cursor_animation(
                            Some(egui::Align::BOTTOM),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                });
            reached_latest = output.state.clamped_offset().y + output.inner_rect.height()
                >= output.content_size.y - 12.0;
        });
        self.state.posts.scroll_anchor_post_id = None;

        if let Some(channel_id) = channel_id.clone()
            && toggle_pinned
        {
            self.handle_action(Action::TogglePinned { channel_id });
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
        if let Some(menu) = menu_request {
            self.thread_menu = Some(menu);
        }
        if let Some(file) = open_image {
            self.open_image_viewer(file);
        }
        if let Some((user_id, anchor, fallback_name)) = profile_request {
            self.open_user_profile(user_id, anchor, fallback_name);
        }
        if let Some(file) = download_file {
            self.start_download(file);
        }
        if let Some((post_id, emoji_name, own)) = toggle_reaction {
            self.handle_action(Action::ToggleReaction {
                post_id,
                emoji_name,
                own,
            });
        }
        if let Some(post_id) = pick_reaction_for {
            self.open_emoji_picker(post_id);
        }
        if let Some(post_id) = open_thread {
            self.profile_card = None;
            self.focus_composer = true;
            self.handle_action(Action::LoadThread(post_id));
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

    pub(super) fn show_thread_context_menu(&mut self, ctx: &egui::Context) {
        if self.thread_menu.as_ref().is_some_and(|menu| {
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
            self.thread_menu = None;
            return;
        }
        match thread_context_menu(ctx, &mut self.thread_menu) {
            Some(ThreadMenuAction::OpenThread(post_id)) => {
                self.handle_action(Action::LoadThread(post_id));
            }
            Some(ThreadMenuAction::AddReaction(post_id)) => {
                self.open_emoji_picker(post_id);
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
        self.profile_card = Some(ProfileCardState {
            user_id: user_id.clone(),
            anchor,
            fallback_name,
            opened_frame: self.events.ctx.cumulative_frame_nr(),
        });
        self.load_user_profile(user_id);
    }

    pub(super) fn open_direct_chat(&mut self, user_id: String, author_name: String) -> Option<u64> {
        self.direct_chat_request_id = self.direct_chat_request_id.wrapping_add(1);
        let request_id = self.direct_chat_request_id;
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
            self.profile_card = None;
            self.handle_action(Action::LoadPosts(channel_id));
            return None;
        }
        let api = self.state.api.clone()?;
        let events = self.sender();
        let requested_author_name = author_name.clone();
        self.spawn_task(TaskKind::DirectChat, async move {
            let result = api.direct_channel(&user_id).await;
            events.send(UiEvent::DirectChatOpened {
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

fn pasted_image_dir() -> std::path::PathBuf {
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        std::env::temp_dir().join(format!(
            "mmzero-{}-{:016x}",
            std::process::id(),
            random_token()
        ))
    })
    .clone()
}

fn random_token() -> u64 {
    use std::hash::{BuildHasher as _, Hasher as _};

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default(),
    );
    hasher.finish()
}

fn ensure_pasted_image_dir(dir: &std::path::Path) -> std::io::Result<()> {
    if let Ok(metadata) = std::fs::symlink_metadata(dir) {
        if metadata.file_type().is_dir() {
            return Ok(());
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "pasted-image path exists and is not a directory",
        ));
    }
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

pub(super) fn delete_pasted_image(path: &std::path::Path) {
    if path.starts_with(pasted_image_dir()) {
        let _ = std::fs::remove_file(path);
    }
}

fn encode_pasted_image(image: &egui::ColorImage) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;

    let width = image.size[0] as u32;
    let height = image.size[1] as u32;
    if width == 0 || height == 0 {
        return Err("the pasted image is empty".to_owned());
    }
    let rgba: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| format!("failed to encode the pasted image: {error}"))?;
    Ok(png)
}

fn save_pasted_image(image: &egui::ColorImage) -> Result<std::path::PathBuf, String> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let png = encode_pasted_image(image)?;
    let dir = pasted_image_dir();
    ensure_pasted_image_dir(&dir)
        .map_err(|error| format!("failed to create the attachment directory: {error}"))?;
    let path = dir.join(format!(
        "pasted-{}.png",
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(&path)
        .map_err(|error| format!("failed to create the pasted image: {error}"))?;
    file.write_all(&png)
        .map_err(|error| format!("failed to write the pasted image: {error}"))?;
    Ok(path)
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

#[cfg(test)]
mod attachment_tests {
    use super::*;

    static PASTE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn paste_guard() -> std::sync::MutexGuard<'static, ()> {
        PASTE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn tiny_image() -> egui::ColorImage {
        egui::ColorImage::new([1, 1], vec![egui::Color32::from_rgb(255, 0, 0)])
    }

    #[test]
    fn attachment_composer_keys_distinguish_channels_and_threads() {
        assert_eq!(channel_composer_key("channel"), "channel:channel");
        assert_eq!(
            thread_composer_key("channel", "root"),
            "thread:channel:root"
        );
        assert_ne!(
            channel_composer_key("channel"),
            thread_composer_key("channel", "root")
        );
    }

    #[test]
    fn removing_one_attachment_preserves_the_others() {
        let first = std::path::PathBuf::from("first.txt");
        let second = std::path::PathBuf::from("second.txt");
        let mut attachments = HashMap::from([(
            "channel:one".to_owned(),
            vec![first.clone(), second.clone()],
        )]);

        assert!(!remove_selected_files(
            &mut attachments,
            "channel:one",
            &[first]
        ));
        assert_eq!(attachments["channel:one"], vec![second.clone()]);

        assert!(remove_selected_files(
            &mut attachments,
            "channel:one",
            &[second]
        ));
        assert!(!attachments.contains_key("channel:one"));
    }

    #[test]
    fn merging_attachments_filters_non_files_dedupes_and_caps_the_list() {
        let dir = std::env::temp_dir().join(format!(
            "mmzero-attachment-test-{}-{:016x}",
            std::process::id(),
            random_token()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = (0..MAX_ATTACHMENTS + 2)
            .map(|index| {
                let path = dir.join(format!("file-{index}.txt"));
                std::fs::write(&path, b"x").unwrap();
                path
            })
            .collect::<Vec<_>>();

        let mut selected = Vec::new();
        let (added, skipped) = merge_attachments(&mut selected, &paths);
        assert_eq!(added, MAX_ATTACHMENTS);
        assert_eq!(skipped, 2);

        let (added, skipped) = merge_attachments(&mut selected, &[paths[0].clone(), dir.clone()]);
        assert_eq!(added, 0);
        assert_eq!(skipped, 1);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pasted_image_round_trips_through_png_encoding() {
        let image = egui::ColorImage::new(
            [2, 2],
            vec![
                egui::Color32::from_rgba_unmultiplied(255, 0, 0, 255),
                egui::Color32::from_rgba_unmultiplied(0, 255, 0, 255),
                egui::Color32::from_rgba_unmultiplied(0, 0, 255, 255),
                egui::Color32::TRANSPARENT,
            ],
        );
        let png = encode_pasted_image(&image).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (2, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 1).0, [0, 0, 0, 0]);
    }

    #[test]
    fn saving_a_pasted_image_uses_a_private_unique_file() {
        let _guard = paste_guard();
        let first = save_pasted_image(&tiny_image()).unwrap();
        let second = save_pasted_image(&tiny_image()).unwrap();

        assert!(first.starts_with(pasted_image_dir()));
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let dir_mode = std::fs::metadata(pasted_image_dir()).unwrap().mode() & 0o777;
            let file_mode = std::fs::metadata(&first).unwrap().mode() & 0o777;
            assert_eq!(dir_mode, 0o700, "pasted-image directory must be private");
            assert_eq!(file_mode, 0o600, "pasted image must be private");
        }

        delete_pasted_image(&first);
        delete_pasted_image(&second);
        assert!(!first.exists() && !second.exists());
        let _ = std::fs::remove_dir_all(pasted_image_dir());
    }

    #[test]
    fn deleting_a_pasted_image_only_removes_temp_files() {
        let _guard = paste_guard();
        let pasted = save_pasted_image(&tiny_image()).unwrap();

        let user_file =
            std::env::temp_dir().join(format!("mmzero-test-user-{}.txt", std::process::id()));
        std::fs::write(&user_file, b"keep").unwrap();

        delete_pasted_image(&pasted);
        delete_pasted_image(&user_file);

        assert!(!pasted.exists(), "pasted temp file should be deleted");
        assert!(user_file.exists(), "user file must not be deleted");

        std::fs::remove_file(&user_file).unwrap();
        let _ = std::fs::remove_dir_all(pasted_image_dir());
    }
}

pub(super) fn connection_dot(
    ui: &egui::Ui,
    ws_connected: bool,
    unread_initialized: bool,
) -> (&'static str, egui::Color32, &'static str) {
    if ws_connected {
        (
            "●",
            egui::Color32::from_rgb(48, 170, 115),
            if unread_initialized {
                "Connected"
            } else {
                "Connected; loading unread status"
            },
        )
    } else {
        (
            "○",
            ui.visuals().weak_text_color(),
            "Realtime connection lost; reconnecting",
        )
    }
}

fn connection_indicator_row(ui: &mut egui::Ui, ws_connected: bool, unread_initialized: bool) {
    ui.horizontal(|ui| {
        let (symbol, color, tooltip) = connection_dot(ui, ws_connected, unread_initialized);
        ui.add_sized(
            egui::vec2(18.0, 14.0),
            egui::Label::new(egui::RichText::new(symbol).color(color)),
        )
        .on_hover_text(tooltip);
        if !ws_connected {
            ui.weak(if unread_initialized {
                "Disconnected"
            } else {
                "Disconnected; unread status not received yet"
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn message_card(
    ui: &mut egui::Ui,
    post: &Post,
    can_open_thread: bool,
    is_own: bool,
    current_user_id: Option<&str>,
    images: &mut ImageCache,
    markdown: &mut MarkdownCache,
    emoji_textures: &mut EmojiTextures,
    custom_emoji: &CustomEmojiState,
    load_images: bool,
) -> MessageAction {
    let opens_thread = can_open_thread && post.root_id.is_empty();

    let secondary_click = context_secondary_click(ui.ctx());
    let mut action = MessageAction::None;
    let mut profile_request = None;
    let mut context_links = Vec::new();
    ui.push_id(&post.id, |ui| {
        let fill = if is_own {
            ui.visuals().selection.bg_fill.gamma_multiply(0.48)
        } else {
            ui.visuals().faint_bg_color
        };
        let author = if post.username.trim().is_empty() {
            crate::mattermost::UNKNOWN_USER
        } else {
            &post.username
        };
        let card = egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    avatar::user_avatar(
                        ui,
                        &post.user_id,
                        author,
                        avatar::MESSAGE_SIZE,
                        images,
                        load_images,
                    );
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let author_response = ui
                                .add(
                                    egui::Label::new(egui::RichText::new(author).strong())
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if !post.user_id.is_empty() && author_response.clicked() {
                                profile_request = Some((
                                    post.user_id.to_string(),
                                    author_global_rect(&author_response),
                                    author.to_owned(),
                                ));
                            }
                            ui.small(display::format_timestamp_local(post.create_at))
                                .on_hover_text(display::format_full_local(post.create_at));
                            if post.is_pinned {
                                ui.small("📌").on_hover_text("Pinned message");
                            }
                        });
                        context_links = markdown.render(ui, &post.message, custom_emoji);
                        for file in &post.metadata.files {
                            ui.add_space(4.0);
                            if file.is_displayable_image() {
                                if image_attachment(ui, file, images, load_images) {
                                    action = MessageAction::OpenImage(file.clone());
                                }
                            } else if attachment_row(ui, file) {
                                action = MessageAction::DownloadFile(file.clone());
                            }
                        }

                        if let Some(reaction_action) = reaction_row(
                            ui,
                            post,
                            current_user_id,
                            images,
                            emoji_textures,
                            custom_emoji,
                        ) {
                            action = reaction_action;
                        }

                        if opens_thread
                            && post.reply_count > 0
                            && ui
                                .button(display::reply_count_label(post.reply_count))
                                .clicked()
                        {
                            action = MessageAction::OpenThread;
                        }
                    });
                });
            });
        if let Some(pos) = secondary_click.filter(|pos| card.response.rect.contains(*pos)) {
            let copy_text =
                context_selection(ui.ctx()).filter(|text| post.message.contains(text.as_str()));
            action = MessageAction::ShowThreadMenu {
                pos,
                copy_text,
                links: context_links,
                message: post.message.to_string(),
                can_open_thread: opens_thread,
                pinned: post.is_pinned,
            };
        }
    });

    if matches!(action, MessageAction::None)
        && let Some((user_id, anchor, fallback_name)) = profile_request
    {
        action = MessageAction::OpenUserProfile {
            user_id,
            anchor,
            fallback_name,
        };
    }
    action
}

fn reaction_row(
    ui: &mut egui::Ui,
    post: &Post,
    current_user_id: Option<&str>,
    images: &mut ImageCache,
    textures: &mut EmojiTextures,
    custom_emoji: &CustomEmojiState,
) -> Option<MessageAction> {
    let groups = reactions::groups(&post.metadata.reactions, current_user_id);
    if groups.is_empty() {
        return None;
    }
    let mut action = None;
    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for group in groups {
            let emoji_name = group.emoji_name.to_owned();
            let count = if group.count > 1 {
                group.count.to_string()
            } else {
                String::new()
            };
            let tooltip = format!(
                ":{emoji_name}: {}",
                if group.count == 1 {
                    "reaction".to_owned()
                } else {
                    format!("{} reactions", group.count)
                }
            );
            let chip = match emoji::find_display(&emoji_name) {
                Some(entry) => textures
                    .texture(ui.ctx(), entry)
                    .map(|texture| reaction_chip(ui, &texture, &count, group.own)),
                None => custom_emoji.get(&emoji_name).and_then(|custom| {
                    let key = ImageKey::custom_emoji(custom.id.as_str());
                    images
                        .ready_or_request(&key)
                        .map(|texture| reaction_chip(ui, &texture, &count, group.own))
                }),
            };
            let response = match chip {
                Some(response) => {
                    let accessible = tooltip.clone();
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            accessible.clone(),
                        )
                    });
                    response
                }
                None => {
                    let label = if group.count > 1 {
                        format!(":{emoji_name}: {}", group.count)
                    } else {
                        format!(":{emoji_name}:")
                    };
                    ui.small_button(label)
                }
            };
            if response.on_hover_text(tooltip).clicked() {
                action = Some(MessageAction::ToggleReaction {
                    post_id: post.id.to_string(),
                    emoji_name,
                    own: group.own,
                });
            }
            if action.is_some() {
                break;
            }
        }
        if action.is_none() && ui.small_button("+").on_hover_text("Add reaction").clicked() {
            action = Some(MessageAction::OpenReactionPicker {
                post_id: post.id.to_string(),
            });
        }
    });
    action
}

fn reaction_chip(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    count: &str,
    own: bool,
) -> egui::Response {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(count.to_owned(), font, color);
    let size = egui::vec2(16.0 + 4.0 + galley.size().x + 12.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if own {
        ui.visuals().selection.bg_fill.gamma_multiply(0.6)
    } else if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        ui.visuals().faint_bg_color
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(8), fill);
    let natural = texture.size_vec2();
    let scale = (16.0 / natural.x.max(1.0)).min(16.0 / natural.y.max(1.0));
    let image_size = egui::vec2((natural.x * scale).max(1.0), (natural.y * scale).max(1.0));
    let image_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 6.0 + 8.0, rect.center().y),
        image_size,
    );
    painter.image(
        texture.id(),
        image_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    if !count.is_empty() {
        let text_pos = egui::pos2(
            rect.left() + 6.0 + 16.0 + 4.0,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, color);
    }
    if response.hovered() {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn layout_hash(post: &Post) -> u128 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    post.message.hash(&mut hasher);
    post.metadata.reactions.len().hash(&mut hasher);
    for reaction in &post.metadata.reactions {
        reaction.user_id.as_str().hash(&mut hasher);
        reaction.emoji_name.hash(&mut hasher);
    }
    u128::from(hasher.finish())
}

fn author_global_rect(response: &egui::Response) -> egui::Rect {
    response
        .ctx
        .layer_transform_to_global(response.layer_id)
        .map(|transform| transform * response.rect)
        .unwrap_or(response.rect)
}

pub(super) fn show_profile_card(app: &mut App, ctx: &egui::Context) {
    if app.profile_card.is_none() {
        return;
    }
    let esc = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if esc {
        app.profile_card = None;
        return;
    }

    let card_state = app.profile_card.as_ref().expect("checked above");
    let user_id = card_state.user_id.clone();
    let anchor = card_state.anchor;
    let fallback_name = card_state.fallback_name.clone();
    let opened_frame = card_state.opened_frame;
    let current_frame = ctx.cumulative_frame_nr();
    let entry = app.profiles.get(&user_id);
    let load_images = app.image_viewer.is_none();
    let images = &mut app.images;
    let close_clicked = std::cell::Cell::new(false);
    let open_direct_chat = std::cell::Cell::new(false);
    let root_id = ctx.viewport_id().root_ui_id();
    let layer_id = egui::LayerId::new(
        egui::Order::Foreground,
        root_id.with_salt(egui::IdSalt::new("profile-card-layer")),
    );
    let popup_id = root_id.with_salt(egui::IdSalt::new("author-profile-popup"));
    if let Some(popup) = egui::Popup::new(popup_id, ctx.clone(), anchor, layer_id)
        .open(true)
        .align(egui::RectAlign::TOP_START)
        .align_alternatives(&[egui::RectAlign::BOTTOM_START, egui::RectAlign::TOP_END])
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .width(360.0)
        .show(|ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        profile_card(ui, &user_id, entry, &fallback_name, images, load_images)
                    });
                ui.horizontal(|ui| {
                    if user_id != app.state.current_user_id().unwrap_or_default()
                        && ui.button("Direct chat").clicked()
                    {
                        open_direct_chat.set(true);
                    }
                    if ui.button("Close").clicked() {
                        close_clicked.set(true);
                    }
                });
            });
        })
    {
        if open_direct_chat.get() {
            app.profile_card = None;
            let author_name = match entry {
                Some(ProfileEntry::Loaded(profile)) => profile.author_name.clone(),
                _ => fallback_name,
            };
            app.open_direct_chat(user_id, author_name);
            return;
        }
        let pointer_clicked_outside = ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } if !popup.response.rect.contains(*pos)
                )
            })
        });
        if close_clicked.get() || (pointer_clicked_outside && current_frame > opened_frame) {
            app.profile_card = None;
        }
    } else {
        app.profile_card = None;
    }
}

fn profile_card(
    ui: &mut egui::Ui,
    user_id: &str,
    entry: Option<&ProfileEntry>,
    fallback_name: &str,
    images: &mut ImageCache,
    load_images: bool,
) {
    ui.set_max_width(360.0);
    match entry {
        Some(ProfileEntry::Loaded(profile)) => {
            profile_details(ui, profile, images, load_images);
        }
        Some(ProfileEntry::Failed { .. }) => {
            ui.horizontal_top(|ui| {
                avatar::user_avatar(
                    ui,
                    user_id,
                    fallback_name,
                    avatar::PROFILE_SIZE,
                    images,
                    load_images,
                );
                ui.vertical(|ui| {
                    ui.strong(fallback_name);
                    ui.colored_label(ui.visuals().error_fg_color, "Could not load profile");
                });
            });
        }
        Some(ProfileEntry::Loading) | None => {
            ui.horizontal_top(|ui| {
                avatar::user_avatar(
                    ui,
                    user_id,
                    fallback_name,
                    avatar::PROFILE_SIZE,
                    images,
                    load_images,
                );
                ui.vertical(|ui| {
                    ui.strong(fallback_name);
                    ui.weak("Loading profile…");
                });
            });
        }
    }
}

fn profile_details(
    ui: &mut egui::Ui,
    profile: &UserProfile,
    images: &mut ImageCache,
    load_images: bool,
) {
    ui.horizontal_top(|ui| {
        avatar::user_avatar(
            ui,
            &profile.id,
            &profile.author_name,
            avatar::PROFILE_SIZE,
            images,
            load_images,
        );
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(&profile.author_name)
                        .strong()
                        .size(16.0),
                );
                if !profile.username.is_empty() && profile.author_name != profile.username {
                    ui.label(egui::RichText::new(format!("@{}", profile.username)).weak());
                }
            });
            if profile.delete_at > 0 {
                ui.colored_label(ui.visuals().warn_fg_color, "Deactivated account");
            }
            if let Some(custom) = &profile.custom_status
                && custom_status_is_active(custom)
            {
                let text = custom_status_text(custom);
                if !text.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(text);
                        if let Some(expires) = custom_status_expiry(custom) {
                            ui.weak(format!("until {expires}"));
                        }
                    });
                }
            }
        });
    });
    ui.add_space(4.0);
    egui::Grid::new(ui.scope_id().with("user-profile-fields"))
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            if !profile.username.is_empty() {
                profile_field(ui, "Username", format!("@{}", profile.username));
            }
            let full_name = format!("{} {}", profile.first_name.trim(), profile.last_name.trim());
            if !full_name.trim().is_empty() {
                profile_field(ui, "Full name", full_name.trim());
            }
            if !profile.nickname.trim().is_empty() {
                profile_field(ui, "Nickname", profile.nickname.trim());
            }
            if !profile.position.trim().is_empty() {
                profile_field(ui, "Position", profile.position.trim());
            }
            if !profile.email.trim().is_empty() {
                profile_field(ui, "Email", profile.email.trim());
            }
            if let Some(roles) = role_label(&profile.roles) {
                profile_field(ui, "Roles", roles);
            }
            if !profile.timezone.trim().is_empty() {
                profile_field(ui, "Time zone", profile.timezone.trim());
            }
            if let Some(service) = auth_service_label(&profile.auth_service) {
                profile_field(ui, "Sign-in", service);
            }
            if let Some(status) = &profile.status
                && status.last_activity_at > 0
            {
                profile_field(
                    ui,
                    "Last activity",
                    display::format_full_local(status.last_activity_at),
                );
            }
        });
}

fn profile_field(ui: &mut egui::Ui, label: &str, value: impl Into<String>) {
    ui.label(egui::RichText::new(label).weak());
    ui.add(egui::Label::new(value.into()).wrap());
    ui.end_row();
}

fn role_label(roles: &str) -> Option<String> {
    let roles = roles.split_whitespace().collect::<Vec<_>>();
    if roles.is_empty() {
        return None;
    }
    let mut labels = Vec::new();
    if roles.contains(&"system_admin") {
        labels.push("System administrator");
    }
    if roles.contains(&"team_admin") {
        labels.push("Team administrator");
    }
    if labels.is_empty() {
        if roles.contains(&"system_user") {
            labels.push("Member");
        } else {
            return Some(roles.join(", "));
        }
    }
    Some(labels.join(", "))
}

fn auth_service_label(service: &str) -> Option<&str> {
    let service = service.trim();
    if service.is_empty() {
        return None;
    }
    Some(match service.to_ascii_lowercase().as_str() {
        "email" => "Email and password",
        "gitlab" => "GitLab",
        "ldap" => "LDAP",
        "saml" => "SAML",
        "openid" => "OpenID Connect",
        "oauth" => "OAuth",
        _ => service,
    })
}

fn custom_status_is_active(custom: &CustomStatus) -> bool {
    custom_status_expiry_at(custom).is_none_or(|expires_at| expires_at > chrono::Utc::now())
}

fn custom_status_expiry(custom: &CustomStatus) -> Option<String> {
    custom_status_expiry_at(custom)
        .map(|expires_at| display::format_full_local(expires_at.timestamp_millis()))
}

fn custom_status_expiry_at(custom: &CustomStatus) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let expires_at = custom.expires_at.trim();
    if expires_at.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(expires_at).ok()
}

fn custom_status_text(custom: &CustomStatus) -> String {
    let emoji = custom.emoji.trim();
    let emoji = if !emoji.is_empty()
        && emoji.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        }) {
        format!(":{emoji}:")
    } else {
        emoji.to_owned()
    };
    match (emoji.is_empty(), custom.text.trim().is_empty()) {
        (true, true) => String::new(),
        (true, false) => custom.text.trim().to_owned(),
        (false, true) => emoji,
        (false, false) => format!("{emoji} {}", custom.text.trim()),
    }
}

struct CardCaches<'a> {
    images: &'a mut ImageCache,
    markdown: &'a mut MarkdownCache,
    emoji_textures: &'a mut EmojiTextures,
    custom_emoji: &'a CustomEmojiState,
    heights: &'a mut HeightCache,
}

#[allow(clippy::too_many_arguments)]
fn draw_or_cull_card(
    ui: &mut egui::Ui,
    post: &Post,
    can_open_thread: bool,
    own: bool,
    current_user_id: Option<&str>,
    caches: &mut CardCaches<'_>,
    load_images: bool,
    focused: bool,
    scroll_anchor: bool,
) -> MessageAction {
    let has_image = post
        .metadata
        .files
        .iter()
        .any(FileAttachment::is_displayable_image);
    let hash = layout_hash(post);
    if !has_image
        && !scroll_anchor
        && let Some(height) = caches.heights.get(&post.id, hash)
    {
        let clip = ui.clip_rect().expand(ui.clip_rect().height());
        let top = ui.next_widget_position().y;
        if top > clip.max.y || top + height < clip.min.y {
            #[cfg(test)]
            crate::app::chat::cull_stats::culled_add();
            ui.allocate_space(egui::vec2(ui.available_width(), height));
            return MessageAction::None;
        }
    }
    let rendered = ui.scope(|ui| {
        message_card(
            ui,
            post,
            can_open_thread,
            own,
            current_user_id,
            caches.images,
            caches.markdown,
            caches.emoji_textures,
            caches.custom_emoji,
            load_images,
        )
    });
    #[cfg(test)]
    crate::app::chat::cull_stats::drawn_add();
    if focused {
        ui.painter().rect_stroke(
            rendered.response.rect.expand(1.0),
            egui::CornerRadius::same(10),
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    caches
        .heights
        .insert(post.id.to_string(), hash, rendered.response.rect.height());
    if scroll_anchor {
        rendered.response.scroll_to_me(Some(egui::Align::TOP));
    }
    rendered.inner
}

fn image_attachment(
    ui: &mut egui::Ui,
    file: &FileAttachment,
    images: &mut ImageCache,
    load_images: bool,
) -> bool {
    let key = ImageKey::preview(&file.id);
    let available_width = ui.available_width();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let placeholder_size = attachment_size(file, available_width, pixels_per_point);

    let placeholder_rect = egui::Rect::from_min_size(ui.next_widget_position(), placeholder_size);
    let visible = load_images && ui.clip_rect().intersects(placeholder_rect.expand(160.0));
    let mut request = false;
    let mut retry = false;
    let open;
    let slot = if visible {
        images.slot(&key)
    } else {
        images.peek(&key)
    };
    match slot {
        ImageSlot::Ready(texture) => {
            let [width, height] = texture.size();
            let size = fit_attachment_size(
                (width as u32, height as u32),
                available_width,
                pixels_per_point,
            );
            return ui
                .add(
                    egui::Image::new(egui::load::SizedTexture::new(texture.id(), size))
                        .corner_radius(egui::CornerRadius::same(8))
                        .sense(egui::Sense::click()),
                )
                .on_hover_text(file.display_name())
                .clicked();
        }
        ImageSlot::Failed => {
            open = image_placeholder(ui, placeholder_size, "Failed to load image")
                .on_hover_text(file.display_name())
                .clicked();
            retry = open;
        }
        ImageSlot::Loading => {
            open = image_placeholder(ui, placeholder_size, "Loading image…")
                .on_hover_text(file.display_name())
                .clicked();
        }
        ImageSlot::Missing => {
            let (rect, response) = ui.allocate_exact_size(placeholder_size, egui::Sense::click());
            draw_image_placeholder(ui, rect, "Image");
            open = response.on_hover_text(file.display_name()).clicked();
            request = visible;
        }
    }
    if retry {
        images.retry(&key);
        images.request(key);
    } else if request {
        images.request(key);
    }
    open
}

fn attachment_row(ui: &mut egui::Ui, file: &FileAttachment) -> bool {
    let mut download = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            download = ui
                .small_button("Download")
                .on_hover_text("Save the file to the downloads folder")
                .clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new("Attachment:").weak());
                let name = if file.name.trim().is_empty() {
                    "Unnamed"
                } else {
                    file.name.trim()
                };
                let size = display::format_file_size(file.size);
                let text = if size.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name} · {size}")
                };
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(name);
            });
        });
    });
    download
}

fn image_placeholder(ui: &mut egui::Ui, size: egui::Vec2, text: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    draw_image_placeholder(ui, rect, text);
    response
}

fn draw_image_placeholder(ui: &egui::Ui, rect: egui::Rect, text: &str) {
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(8),
        ui.visuals().faint_bg_color,
    );
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(8),
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(12.0),
        ui.visuals().weak_text_color(),
    );
}

fn thread_context_menu(
    ctx: &egui::Context,
    menu: &mut Option<ThreadMenu>,
) -> Option<ThreadMenuAction> {
    let current = menu.as_mut()?;
    let fresh = std::mem::replace(&mut current.fresh, false);
    let open_thread = std::cell::Cell::new(false);
    let add_reaction = std::cell::Cell::new(false);
    let copy_text = std::cell::Cell::new(false);
    let pin = std::cell::Cell::new(false);
    let mut copy_link = None;
    let area = egui::Area::new(egui::Id::unique("message-context-menu"))
        .kind(egui::UiKind::Menu)
        .order(egui::Order::Foreground)
        .fixed_pos(current.pos)
        .default_size([ctx.global_style().spacing.menu_width, 180.0])
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    if current.can_open_thread && ui.button("Open thread").clicked() {
                        open_thread.set(true);
                    }
                    if ui.button("Add reaction").clicked() {
                        add_reaction.set(true);
                    }
                    let copy_label = if current.copy_text.is_some() {
                        "Copy"
                    } else {
                        "Copy message"
                    };
                    if ui.button(copy_label).clicked() {
                        copy_text.set(true);
                    }
                    if current.links.len() == 1 {
                        if ui.button("Copy link").clicked() {
                            copy_link = current.links.first().cloned();
                        }
                    } else if !current.links.is_empty() {
                        ui.menu_button("Copy link", |ui| {
                            for link in &current.links {
                                if ui
                                    .button(link_menu_label(link))
                                    .on_hover_text(link)
                                    .clicked()
                                {
                                    copy_link = Some(link.clone());
                                    ui.close();
                                }
                            }
                        });
                    }
                    let pin_label = if current.pinned {
                        "Unpin message"
                    } else {
                        "Pin message"
                    };
                    if ui.button(pin_label).clicked() {
                        pin.set(true);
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
        .or_else(|| context_secondary_click(ctx));
    let clicked_outside = !fresh && click_pos.is_some_and(|pos| !area.response.rect.contains(pos));
    let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if open_thread.get() {
        return menu
            .take()
            .map(|menu| ThreadMenuAction::OpenThread(menu.post_id));
    }
    if add_reaction.get() {
        return menu
            .take()
            .map(|menu| ThreadMenuAction::AddReaction(menu.post_id));
    }
    if pin.get() {
        return menu.take().map(|menu| ThreadMenuAction::SetPinned {
            channel_id: menu.channel_id,
            post_id: menu.post_id,
            pinned: !menu.pinned,
        });
    }
    if let Some(link) = copy_link {
        ctx.copy_text(link);
        *menu = None;
        return None;
    }
    if copy_text.get() {
        if let Some(menu) = menu.take() {
            ctx.copy_text(menu.copy_text.unwrap_or(menu.message));
        }
        return None;
    }
    if clicked_outside || escaped {
        *menu = None;
    }
    None
}

fn link_menu_label(url: &str) -> String {
    const MAX_CHARS: usize = 64;
    if url.chars().count() <= MAX_CHARS {
        return url.to_owned();
    }
    let mut label = url.chars().take(MAX_CHARS - 1).collect::<String>();
    label.push('…');
    label
}

fn ctrl_enter_pressed(input: &egui::InputState) -> bool {
    input.key_pressed(egui::Key::Enter) && input.modifiers.command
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

fn pinned_preview(message: &str) -> String {
    const MAX_CHARS: usize = 2_000;
    let mut preview = message.chars().take(MAX_CHARS).collect::<String>();
    if message.chars().count() > MAX_CHARS {
        preview.push('…');
    }
    preview
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mattermost::{CustomEmoji, Reaction, UserPresence};
    use crate::ui::TestContextExt;

    fn sample_post(reply_count: i64) -> Post {
        Post {
            id: "post-1".to_owned().into(),
            user_id: "user-1".to_owned().into(),
            channel_id: "channel-1".to_owned().into(),
            message: "Hello".to_owned().into(),
            create_at: 1_700_000_000_000,
            root_id: String::new().into(),
            reply_count,
            is_pinned: false,
            file_ids: Vec::new(),
            metadata: crate::mattermost::PostMetadata::default(),
            post_type: String::new(),
            username: "Alice".to_owned().into(),
        }
    }

    fn sample_profile() -> UserProfile {
        UserProfile {
            id: "user-1".to_owned(),
            username: "alice".to_owned(),
            author_name: "Alice Example".to_owned(),
            first_name: "Alice".to_owned(),
            last_name: "Example".to_owned(),
            nickname: "Ali".to_owned(),
            position: "Engineer".to_owned(),
            email: "alice@example.org".to_owned(),
            locale: "en".to_owned(),
            roles: "system_user system_admin".to_owned(),
            auth_service: "ldap".to_owned(),
            create_at: 1_700_000_000_000,
            update_at: 1_700_000_100_000,
            delete_at: 0,
            timezone: "Europe/Berlin".to_owned(),
            status: Some(UserPresence {
                status: "online".to_owned(),
                manual: false,
                last_activity_at: 1_700_000_200_000,
                dnd_end_time: 0,
            }),
            custom_status: Some(CustomStatus {
                emoji: "calendar".to_owned(),
                text: "In a meeting".to_owned(),
                expires_at: "2999-01-01T00:00:00Z".to_owned(),
            }),
        }
    }

    #[test]
    fn message_author_uses_the_prepared_full_name() {
        let mut post = sample_post(0);
        post.username = "Alice Example".to_owned().into();
        let (texts, action, _) = message_frame(&egui::Context::default(), &post, true, Vec::new());

        assert_eq!(action, MessageAction::None);
        assert!(has_text(&texts, "Alice Example"));
        assert!(!has_text(&texts, "Alice"));
    }

    #[test]
    fn message_author_uses_fallback_username_when_full_name_is_unavailable() {
        let mut post = sample_post(0);
        post.username = "alice-login".to_owned().into();
        let (texts, _, _) = message_frame(&egui::Context::default(), &post, true, Vec::new());

        assert!(has_text(&texts, "alice-login"));
    }

    type RenderedText = (String, egui::Pos2, egui::Vec2);

    fn raw_input(events: Vec<egui::Event>) -> egui::RawInput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360.0, 220.0),
            )),
            ..Default::default()
        };
        input.events.extend(events);
        input
    }

    fn collect_texts(shape: &egui::epaint::Shape, texts: &mut Vec<RenderedText>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                texts.push((text.galley.text().to_owned(), text.pos, text.galley.size()))
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_texts(shape, texts);
                }
            }
            _ => {}
        }
    }

    fn rendered_texts(output: &egui::FullOutput) -> Vec<RenderedText> {
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        texts
    }

    fn copied_text(output: &egui::FullOutput) -> Option<String> {
        output
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
    }

    fn has_text(texts: &[RenderedText], needle: &str) -> bool {
        texts.iter().any(|(text, _, _)| text == needle)
    }

    fn text_rect(texts: &[RenderedText], needle: &str) -> egui::Rect {
        texts
            .iter()
            .find(|(text, _, _)| text == needle)
            .map(|(_, pos, size)| egui::Rect::from_min_size(*pos, *size))
            .unwrap_or_else(|| panic!("{needle:?} was not rendered: {texts:?}"))
    }

    fn primary(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn message_frame(
        ctx: &egui::Context,
        post: &Post,
        can_open_thread: bool,
        events: Vec<egui::Event>,
    ) -> (Vec<RenderedText>, MessageAction, Option<String>) {
        let mut images = ImageCache::default();
        message_frame_with_images(ctx, post, can_open_thread, events, &mut images, true)
    }

    fn message_frame_with_images(
        ctx: &egui::Context,
        post: &Post,
        can_open_thread: bool,
        events: Vec<egui::Event>,
        images: &mut ImageCache,
        load_images: bool,
    ) -> (Vec<RenderedText>, MessageAction, Option<String>) {
        message_frame_with_custom(
            ctx,
            post,
            can_open_thread,
            events,
            images,
            load_images,
            &CustomEmojiState::default(),
        )
    }

    fn message_frame_with_custom(
        ctx: &egui::Context,
        post: &Post,
        can_open_thread: bool,
        events: Vec<egui::Event>,
        images: &mut ImageCache,
        load_images: bool,
        custom_emoji: &CustomEmojiState,
    ) -> (Vec<RenderedText>, MessageAction, Option<String>) {
        ctx.add_plugin(SelectionCapture::new());
        let mut markdown = MarkdownCache::default();
        let mut emoji_textures = EmojiTextures::default();
        let action = std::cell::RefCell::new(MessageAction::None);
        let output = ctx.run_test_ui(raw_input(events), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                action.replace(message_card(
                    ui,
                    post,
                    can_open_thread,
                    false,
                    Some("me"),
                    images,
                    &mut markdown,
                    &mut emoji_textures,
                    custom_emoji,
                    load_images,
                ));
            });
        });
        (
            rendered_texts(&output),
            action.into_inner(),
            copied_text(&output),
        )
    }

    fn image_post() -> (Post, FileAttachment) {
        let mut post = sample_post(0);
        let file = FileAttachment {
            id: "file-1".to_owned(),
            name: "photo.jpg".to_owned(),
            extension: "jpg".to_owned(),
            mime_type: "image/jpeg".to_owned(),
            size: 2048,
            width: 800,
            height: 600,
            has_preview_image: true,
        };
        post.metadata.files.push(file.clone());
        (post, file)
    }

    #[test]
    fn only_clicking_the_author_requests_a_profile() {
        let ctx = egui::Context::default();
        let post = sample_post(0);
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let pos = text_rect(&texts, "Alice").center();

        let (_, hover_action, _) =
            message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
        assert_eq!(hover_action, MessageAction::None);
        let (_, action, _) = message_frame(
            &ctx,
            &post,
            true,
            vec![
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
            ],
        );
        assert!(
            matches!(action, MessageAction::OpenUserProfile { user_id, fallback_name, .. } if user_id == "user-1" && fallback_name == "Alice")
        );
    }

    #[test]
    fn profile_popup_remains_open_while_pointer_moves_away() {
        let ctx = egui::Context::default();
        let popup_id = ctx
            .viewport_id()
            .root_ui_id()
            .with_salt(egui::IdSalt::new("author-profile-popup"));
        let anchor = egui::Rect::from_min_size(egui::pos2(80.0, 80.0), egui::vec2(70.0, 20.0));
        let mut card = Some(ProfileCardState {
            user_id: "u1".to_owned(),
            anchor,
            fallback_name: "Alice".to_owned(),
            opened_frame: ctx.cumulative_frame_nr(),
        });
        let profiles = super::super::profiles::ProfileCache::default();
        let mut input = raw_input(Vec::new());
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(500.0, 700.0),
        ));
        ctx.run_test_ui(input, |ctx| {
            egui::Popup::open_id(ctx, popup_id);
            show_test_profile_popup(ctx, &mut card, &profiles);
        });
        assert!(card.is_some());

        let mut input = raw_input(vec![egui::Event::PointerMoved(egui::pos2(20.0, 20.0))]);
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(500.0, 700.0),
        ));
        ctx.run_test_ui(input, |ctx| {
            show_test_profile_popup(ctx, &mut card, &profiles)
        });
        assert!(card.is_some());
    }

    #[test]
    fn profile_popup_closes_on_escape() {
        let ctx = egui::Context::default();
        let popup_id = ctx
            .viewport_id()
            .root_ui_id()
            .with_salt(egui::IdSalt::new("author-profile-popup"));
        let anchor = egui::Rect::from_min_size(egui::pos2(80.0, 80.0), egui::vec2(70.0, 20.0));
        let mut card = Some(ProfileCardState {
            user_id: "u1".to_owned(),
            anchor,
            fallback_name: "Alice".to_owned(),
            opened_frame: ctx.cumulative_frame_nr(),
        });
        let profiles = super::super::profiles::ProfileCache::default();
        let mut input = raw_input(Vec::new());
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(500.0, 700.0),
        ));
        ctx.run_test_ui(input, |ctx| {
            egui::Popup::open_id(ctx, popup_id);
            show_test_profile_popup(ctx, &mut card, &profiles);
        });
        let mut input = raw_input(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(500.0, 700.0),
        ));
        ctx.run_test_ui(input, |ctx| {
            show_test_profile_popup(ctx, &mut card, &profiles)
        });
        assert!(card.is_none());
    }

    #[test]
    fn profile_popup_closes_on_outside_click() {
        let ctx = egui::Context::default();
        let popup_id = ctx
            .viewport_id()
            .root_ui_id()
            .with_salt(egui::IdSalt::new("author-profile-popup"));
        let anchor = egui::Rect::from_min_size(egui::pos2(80.0, 80.0), egui::vec2(70.0, 20.0));
        let mut card = Some(ProfileCardState {
            user_id: "u1".to_owned(),
            anchor,
            fallback_name: "Alice".to_owned(),
            opened_frame: ctx.cumulative_frame_nr(),
        });
        let profiles = super::super::profiles::ProfileCache::default();
        let pos = egui::pos2(20.0, 20.0);
        let mut input = raw_input(vec![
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
        ]);
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(500.0, 700.0),
        ));
        ctx.run_test_ui(input, |ctx| {
            egui::Popup::open_id(ctx, popup_id);
            show_test_profile_popup(ctx, &mut card, &profiles);
        });
        assert!(card.is_some());
        let mut input = raw_input(vec![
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
        ]);
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(500.0, 700.0),
        ));
        ctx.run_test_ui(input, |ctx| {
            show_test_profile_popup(ctx, &mut card, &profiles)
        });
        assert!(card.is_none());
    }

    fn show_test_profile_popup(
        ctx: &egui::Context,
        card: &mut Option<ProfileCardState>,
        profiles: &super::super::profiles::ProfileCache,
    ) {
        let Some(state) = card.as_ref() else {
            return;
        };
        let user_id = state.user_id.clone();
        let name = state.fallback_name.clone();
        let anchor = state.anchor;
        let opened_frame = state.opened_frame;
        let current_frame = ctx.cumulative_frame_nr();
        let root_id = ctx.viewport_id().root_ui_id();
        let layer_id = egui::LayerId::new(
            egui::Order::Foreground,
            root_id.with_salt(egui::IdSalt::new("profile-card-layer")),
        );
        let id = root_id.with_salt(egui::IdSalt::new("author-profile-popup"));
        let mut images = ImageCache::default();
        if let Some(popup) = egui::Popup::new(id, ctx.clone(), anchor, layer_id)
            .open(true)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .width(360.0)
            .show(|ui| {
                profile_card(
                    ui,
                    &user_id,
                    profiles.get(&user_id),
                    &name,
                    &mut images,
                    false,
                )
            })
        {
            if current_frame > opened_frame
                && ctx.input(|input| {
                    input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed: false,
                                ..
                            } if !popup.response.rect.contains(*pos)
                        )
                    })
                })
            {
                *card = None;
            }
        } else {
            *card = None;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            *card = None;
        }
    }

    #[test]
    fn profile_card_shows_selected_profile_fields_without_presence_or_metadata() {
        let ctx = egui::Context::default();
        let profile = sample_profile();
        let mut input = raw_input(Vec::new());
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(480.0, 700.0),
        ));
        let mut images = ImageCache::default();
        let output = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                profile_details(ui, &profile, &mut images, false);
            });
        });
        let texts = rendered_texts(&output);
        for expected in [
            "Alice Example",
            "@alice",
            ":calendar: In a meeting",
            "@alice",
            "Alice Example",
            "Ali",
            "Engineer",
            "alice@example.org",
            "System administrator",
            "Europe/Berlin",
            "LDAP",
        ] {
            assert!(
                has_text(&texts, expected),
                "{expected:?} missing: {texts:?}"
            );
        }
        for removed in [
            "Online",
            "Away",
            "Offline",
            "Do not disturb",
            "Language",
            "Account created",
            "Profile updated",
        ] {
            assert!(!has_text(&texts, removed), "{removed:?} should be hidden");
        }
    }

    #[test]
    fn an_image_attachment_reserves_a_placeholder() {
        let ctx = egui::Context::default();
        let (post, _) = image_post();
        let (texts, action, _) = message_frame(&ctx, &post, true, Vec::new());
        assert!(has_text(&texts, "Image"), "{texts:?}");
        assert_eq!(action, MessageAction::None);
    }

    #[test]
    fn a_covered_conversation_does_not_start_image_loads() {
        let ctx = egui::Context::default();
        let (post, file) = image_post();
        let mut images = ImageCache::default();
        let key = ImageKey::preview(&file.id);
        let (texts, action, _) =
            message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, false);
        assert!(has_text(&texts, "Image"), "{texts:?}");
        assert_eq!(action, MessageAction::None);
        assert!(
            matches!(images.peek(&key), ImageSlot::Missing),
            "an image behind the viewer was requested"
        );
    }

    #[test]
    fn clicking_an_unloaded_image_placeholder_opens_the_viewer() {
        let ctx = egui::Context::default();
        let (post, file) = image_post();
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let pos = text_rect(&texts, "Image").center();
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, true, vec![primary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(pos, false)]);
        assert_eq!(action, MessageAction::OpenImage(file));
    }

    #[test]
    fn clicking_a_loading_placeholder_opens_the_viewer() {
        let ctx = egui::Context::default();
        let (post, file) = image_post();
        let mut images = ImageCache::default();
        let key = ImageKey::preview(&file.id);
        assert!(images.request(key));
        let (texts, _, _) =
            message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, true);
        let pos = text_rect(&texts, "Loading image…").center();
        message_frame_with_images(
            &ctx,
            &post,
            true,
            vec![egui::Event::PointerMoved(pos)],
            &mut images,
            true,
        );
        message_frame_with_images(
            &ctx,
            &post,
            true,
            vec![primary(pos, true)],
            &mut images,
            true,
        );
        let (_, action, _) = message_frame_with_images(
            &ctx,
            &post,
            true,
            vec![primary(pos, false)],
            &mut images,
            true,
        );
        assert_eq!(action, MessageAction::OpenImage(file));
    }

    #[test]
    fn clicking_a_failed_placeholder_opens_the_viewer_and_retries() {
        let ctx = egui::Context::default();
        let (post, file) = image_post();
        let mut images = ImageCache::default();
        let key = ImageKey::preview(&file.id);
        assert!(images.request(key.clone()));
        images.fail(key.clone());
        let (texts, _, _) =
            message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, true);
        let pos = text_rect(&texts, "Failed to load image").center();
        message_frame_with_images(
            &ctx,
            &post,
            true,
            vec![egui::Event::PointerMoved(pos)],
            &mut images,
            true,
        );
        message_frame_with_images(
            &ctx,
            &post,
            true,
            vec![primary(pos, true)],
            &mut images,
            true,
        );
        let (_, action, _) = message_frame_with_images(
            &ctx,
            &post,
            true,
            vec![primary(pos, false)],
            &mut images,
            true,
        );
        assert_eq!(action, MessageAction::OpenImage(file));
        assert!(
            matches!(images.peek(&key), ImageSlot::Loading),
            "the failed preview was not retried"
        );
    }

    #[test]
    fn a_non_image_attachment_is_listed_with_its_size() {
        let ctx = egui::Context::default();
        let mut post = sample_post(0);
        post.metadata.files.push(FileAttachment {
            id: "file-1".to_owned(),
            name: "report.pdf".to_owned(),
            extension: "pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            size: 2048,
            ..FileAttachment::default()
        });
        let (texts, action, _) = message_frame(&ctx, &post, true, Vec::new());
        assert!(
            texts.iter().any(|(text, _, _)| text.contains("report.pdf")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|(text, _, _)| text.contains("2.0 KiB")),
            "{texts:?}"
        );
        assert_eq!(action, MessageAction::None);
    }

    #[test]
    fn clicking_download_requests_the_non_image_attachment() {
        let ctx = egui::Context::default();
        let mut post = sample_post(0);
        let file = FileAttachment {
            id: "file-1".to_owned(),
            name: "report.pdf".to_owned(),
            extension: "pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            size: 2048,
            ..FileAttachment::default()
        };
        post.metadata.files.push(file.clone());
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let pos = text_rect(&texts, "Download").center();
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, true, vec![primary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(pos, false)]);
        assert_eq!(action, MessageAction::DownloadFile(file));
    }

    #[test]
    fn forced_bottom_scroll_reaches_the_latest_content() {
        let ctx = egui::Context::default();
        for frame in 0..3 {
            let mut reached_latest = false;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let output = egui::ScrollArea::vertical()
                        .id_salt("forced-bottom-test")
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .animated(false)
                        .show(ui, |ui| {
                            for index in 0..200 {
                                ui.label(format!("message {index}"));
                            }
                            ui.scroll_to_cursor_animation(
                                Some(egui::Align::BOTTOM),
                                egui::style::ScrollAnimation::none(),
                            );
                        });
                    reached_latest = output.state.clamped_offset().y + output.inner_rect.height()
                        >= output.content_size.y - 12.0;
                });
            });
            assert!(
                reached_latest,
                "frame {frame}: scroll area did not reach the bottom"
            );
        }
    }

    #[test]
    fn thread_screen_composer_and_reply_controls_fit_first_frame() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));
        let mut composer_rect = None;
        let mut back_rect = None;
        let mut draft = String::new();
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::Panel::bottom("thread-screen-test-composer")
                .default_size(ui::composer_panel_height(ctx))
                .show(ctx, |ui| {
                    let _ =
                        ui::composer_row(ui, &mut draft, "Reply in thread…", "Reply", true, false);
                    composer_rect = Some(ui.min_rect());
                });
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    back_rect = Some(ui.button("← Back to channel").rect);
                });
                ui.separator();
                ui.add_space(240.0);
                let _ = ui.button("Show earlier replies");
            });
        });
        assert!(screen.contains_rect(composer_rect.unwrap()));
        assert!(screen.contains_rect(back_rect.unwrap()));
    }

    #[test]
    fn a_thread_with_replies_keeps_the_reply_count_button() {
        let ctx = egui::Context::default();
        let (texts, action, _) = message_frame(&ctx, &sample_post(3), true, Vec::new());
        assert!(has_text(&texts, "3 replies"), "{texts:?}");
        assert_eq!(action, MessageAction::None);
    }

    #[test]
    fn an_empty_thread_has_no_open_thread_button() {
        let ctx = egui::Context::default();
        let (texts, action, _) = message_frame(&ctx, &sample_post(0), true, Vec::new());
        assert!(!has_text(&texts, "Open thread"), "{texts:?}");
        assert_eq!(action, MessageAction::None);
    }

    #[test]
    fn right_clicking_the_message_text_requests_the_thread_menu() {
        let ctx = egui::Context::default();
        let post = sample_post(0);
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let pos = text_rect(&texts, "Hello").left_center();
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, true, vec![secondary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, true, vec![secondary(pos, false)]);
        assert_eq!(
            action,
            MessageAction::ShowThreadMenu {
                pos,
                copy_text: None,
                links: Vec::new(),
                message: "Hello".to_owned(),
                can_open_thread: true,
                pinned: false,
            }
        );
    }

    #[test]
    fn a_reply_card_does_not_offer_open_thread_from_the_channel_context_menu() {
        let ctx = egui::Context::default();
        let mut post = sample_post(0);
        post.root_id = "root-post".to_owned().into();
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let pos = text_rect(&texts, "Hello").center();
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, true, vec![secondary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, true, vec![secondary(pos, false)]);
        let MessageAction::ShowThreadMenu {
            can_open_thread, ..
        } = action
        else {
            panic!("expected a message context menu");
        };
        assert!(!can_open_thread);
    }

    #[test]
    fn right_click_without_selection_or_link_offers_copy_message_for_replies() {
        let ctx = egui::Context::default();
        let post = sample_post(0);
        let (texts, _, _) = message_frame(&ctx, &post, false, Vec::new());
        let pos = text_rect(&texts, "Hello").center();
        message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, false, vec![secondary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, false, vec![secondary(pos, false)]);
        assert_eq!(
            action,
            MessageAction::ShowThreadMenu {
                pos,
                copy_text: None,
                links: Vec::new(),
                message: "Hello".to_owned(),
                can_open_thread: false,
                pinned: false,
            }
        );
    }

    #[test]
    fn right_clicking_a_hyperlink_requests_a_link_copy_menu() {
        let ctx = egui::Context::default();
        let mut post = sample_post(0);
        post.message = "[Docs](https://example.com/docs)".to_owned().into();
        let (texts, _, _) = message_frame(&ctx, &post, false, Vec::new());
        let pos = text_rect(&texts, "Docs").center();
        message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, false, vec![secondary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, false, vec![secondary(pos, false)]);
        assert_eq!(
            action,
            MessageAction::ShowThreadMenu {
                pos,
                copy_text: None,
                links: vec!["https://example.com/docs".to_owned()],
                message: "[Docs](https://example.com/docs)".to_owned(),
                can_open_thread: false,
                pinned: false,
            }
        );
    }

    #[test]
    fn right_click_after_selecting_text_carries_only_that_selection() {
        let ctx = egui::Context::default();
        let post = sample_post(0);
        let (texts, _, _) = message_frame(&ctx, &post, false, Vec::new());
        let rect = text_rect(&texts, "Hello");
        let from = rect.left_center() + egui::vec2(1.0, 0.0);
        let to = rect.right_center() - egui::vec2(1.0, 0.0);
        message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(from)]);
        message_frame(&ctx, &post, false, vec![primary(from, true)]);
        message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(to)]);
        message_frame(&ctx, &post, false, vec![primary(to, false)]);
        message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(to)]);
        message_frame(&ctx, &post, false, vec![secondary(to, true)]);
        let (_, action, _) = message_frame(&ctx, &post, false, vec![secondary(to, false)]);
        assert_eq!(
            action,
            MessageAction::ShowThreadMenu {
                pos: to,
                copy_text: Some("Hello".to_owned()),
                links: Vec::new(),
                message: "Hello".to_owned(),
                can_open_thread: false,
                pinned: false,
            }
        );
        let (_, _, copied) = message_frame(&ctx, &post, false, vec![egui::Event::Copy]);
        assert_eq!(copied.as_deref(), Some("Hello"));
    }

    #[test]
    fn dragging_over_the_message_text_copies_the_selection() {
        let ctx = egui::Context::default();
        let post = sample_post(0);
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let rect = text_rect(&texts, "Hello");
        let from = rect.left_center() + egui::vec2(1.0, 0.0);
        let to = rect.right_center() - egui::vec2(1.0, 0.0);
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(from)]);
        message_frame(&ctx, &post, true, vec![primary(from, true)]);
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(to)]);
        message_frame(&ctx, &post, true, vec![primary(to, false)]);
        let (_, _, copied) = message_frame(&ctx, &post, true, vec![egui::Event::Copy]);
        assert_eq!(copied.as_deref(), Some("Hello"));
    }

    #[test]
    fn the_reply_count_button_opens_the_thread() {
        let ctx = egui::Context::default();
        let post = sample_post(3);
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        let center = text_rect(&texts, "3 replies").center();
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(center)]);
        message_frame(&ctx, &post, true, vec![primary(center, true)]);
        let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(center, false)]);
        assert_eq!(action, MessageAction::OpenThread);
    }

    fn sample_menu() -> Option<ThreadMenu> {
        Some(ThreadMenu {
            post_id: "post-1".to_owned(),
            channel_id: "channel-1".to_owned(),
            view_thread_id: None,
            copy_text: Some("Hello".to_owned()),
            links: Vec::new(),
            message: "Hello".to_owned(),
            can_open_thread: true,
            pinned: false,
            pos: egui::pos2(80.0, 80.0),
            fresh: true,
        })
    }

    fn menu_frame(
        ctx: &egui::Context,
        menu: &mut Option<ThreadMenu>,
        events: Vec<egui::Event>,
    ) -> (Vec<RenderedText>, Option<ThreadMenuAction>, Option<String>) {
        let mut opened = None;
        let output = ctx.run_test_ui(raw_input(events), |ctx| {
            opened = thread_context_menu(ctx, menu);
        });
        (rendered_texts(&output), opened, copied_text(&output))
    }

    fn open_menu(ctx: &egui::Context, menu: &mut Option<ThreadMenu>) -> Vec<RenderedText> {
        menu_frame(ctx, menu, Vec::new());
        menu_frame(ctx, menu, Vec::new()).0
    }

    #[test]
    fn reaction_chips_show_group_counts_and_toggle_the_users_own_reaction() {
        let ctx = egui::Context::default();
        let mut post = sample_post(0);
        post.metadata.reactions = vec![
            Reaction {
                user_id: "me".into(),
                post_id: "post-1".into(),
                emoji_name: "smile".to_owned(),
                create_at: 1,
            },
            Reaction {
                user_id: "u2".into(),
                post_id: "post-1".into(),
                emoji_name: "smile".to_owned(),
                create_at: 2,
            },
            Reaction {
                user_id: "u2".into(),
                post_id: "post-1".into(),
                emoji_name: "+1".to_owned(),
                create_at: 3,
            },
        ];
        let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
        assert!(has_text(&texts, "2"), "{texts:?}");
        let pos = text_rect(&texts, "2").center();
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
        message_frame(&ctx, &post, true, vec![primary(pos, true)]);
        let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(pos, false)]);
        assert_eq!(
            action,
            MessageAction::ToggleReaction {
                post_id: "post-1".to_owned(),
                emoji_name: "smile".to_owned(),
                own: true,
            }
        );
    }

    #[test]
    fn custom_emoji_reactions_fall_back_to_text_and_toggle() {
        let ctx = egui::Context::default();
        let mut post = sample_post(0);
        post.metadata.reactions = vec![Reaction {
            user_id: "me".into(),
            post_id: "post-1".into(),
            emoji_name: "party_parrot".to_owned(),
            create_at: 1,
        }];
        let mut custom = CustomEmojiState::default();
        custom.add(CustomEmoji {
            id: "emoji-1".into(),
            name: "party_parrot".to_owned(),
        });
        let mut images = ImageCache::default();
        let (texts, _, _) =
            message_frame_with_custom(&ctx, &post, true, Vec::new(), &mut images, true, &custom);
        assert!(has_text(&texts, ":party_parrot:"), "{texts:?}");

        let pos = text_rect(&texts, ":party_parrot:").center();
        message_frame_with_custom(
            &ctx,
            &post,
            true,
            vec![egui::Event::PointerMoved(pos)],
            &mut images,
            true,
            &custom,
        );
        message_frame_with_custom(
            &ctx,
            &post,
            true,
            vec![primary(pos, true)],
            &mut images,
            true,
            &custom,
        );
        let (_, action, _) = message_frame_with_custom(
            &ctx,
            &post,
            true,
            vec![primary(pos, false)],
            &mut images,
            true,
            &custom,
        );
        assert_eq!(
            action,
            MessageAction::ToggleReaction {
                post_id: "post-1".to_owned(),
                emoji_name: "party_parrot".to_owned(),
                own: true,
            }
        );
    }

    #[test]
    fn the_message_menu_opens_the_reaction_picker() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Add reaction"), "{texts:?}");

        let center = text_rect(&texts, "Add reaction").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert!(matches!(
            opened,
            Some(ThreadMenuAction::AddReaction(ref post_id)) if post_id == "post-1"
        ));
        assert!(menu.is_none(), "the menu must close after the click");
    }

    #[test]
    fn the_message_menu_opens_the_thread() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Open thread"), "{texts:?}");
        assert!(menu.is_some());

        let center = text_rect(&texts, "Open thread").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert!(matches!(
            opened,
            Some(ThreadMenuAction::OpenThread(ref post_id)) if post_id == "post-1"
        ));
        assert!(menu.is_none(), "the menu must close after the click");
    }

    #[test]
    fn the_message_menu_copies_only_the_selected_text() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        menu.as_mut().unwrap().copy_text = Some("Hello".to_owned());
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Copy"), "{texts:?}");

        let center = text_rect(&texts, "Copy").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, opened, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert!(opened.is_none(), "copying must not open the thread");
        assert_eq!(copied.as_deref(), Some("Hello"));
        assert!(menu.is_none(), "the menu must close after the click");
    }

    #[test]
    fn the_message_menu_pins_and_unpins_the_message() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Pin message"), "{texts:?}");
        let center = text_rect(&texts, "Pin message").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, action, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert!(matches!(
            action,
            Some(ThreadMenuAction::SetPinned {
                ref channel_id,
                ref post_id,
                pinned: true,
            }) if channel_id == "channel-1" && post_id == "post-1"
        ));
        assert!(menu.is_none());

        let mut menu = sample_menu();
        menu.as_mut().unwrap().pinned = true;
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Unpin message"), "{texts:?}");
        let center = text_rect(&texts, "Unpin message").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, action, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert!(matches!(
            action,
            Some(ThreadMenuAction::SetPinned { pinned: false, .. })
        ));
    }
    #[test]
    fn thread_message_menu_allows_copy_without_open_thread() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        menu.as_mut().unwrap().copy_text = None;
        menu.as_mut().unwrap().can_open_thread = false;
        let texts = open_menu(&ctx, &mut menu);
        assert!(!has_text(&texts, "Open thread"), "{texts:?}");
        assert!(has_text(&texts, "Copy message"), "{texts:?}");

        let center = text_rect(&texts, "Copy message").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, opened, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert!(opened.is_none());
        assert_eq!(copied.as_deref(), Some("Hello"));
        assert!(menu.is_none());
    }

    #[test]
    fn message_menu_labels_the_fallback_as_copy_message() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        menu.as_mut().unwrap().copy_text = None;
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Copy message"), "{texts:?}");
        assert!(menu.is_some());
    }

    #[test]
    fn message_menu_copies_a_single_link_instead_of_selected_text() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        menu.as_mut().unwrap().links = vec!["https://example.com/path".to_owned()];
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Copy link"), "{texts:?}");

        let center = text_rect(&texts, "Copy link").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (_, _, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        assert_eq!(copied.as_deref(), Some("https://example.com/path"));
    }

    #[test]
    fn message_menu_lists_multiple_links() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        let state = menu.as_mut().unwrap();
        state.copy_text = None;
        state.links = vec![
            "https://one.test/a".to_owned(),
            "https://two.test/b".to_owned(),
        ];
        let texts = open_menu(&ctx, &mut menu);
        assert!(has_text(&texts, "Copy link"), "{texts:?}");

        let center = text_rect(&texts, "Copy link").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
        menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
        let (texts, _, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
        let texts = if has_text(&texts, "https://one.test/a") {
            texts
        } else {
            menu_frame(&ctx, &mut menu, Vec::new()).0
        };
        assert!(has_text(&texts, "https://one.test/a"), "{texts:?}");
        assert!(has_text(&texts, "https://two.test/b"), "{texts:?}");

        let item = text_rect(&texts, "https://one.test/a").center();
        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(item)]);
        menu_frame(&ctx, &mut menu, vec![primary(item, true)]);
        let (_, _, copied) = menu_frame(&ctx, &mut menu, vec![primary(item, false)]);
        assert_eq!(copied.as_deref(), Some("https://one.test/a"));
    }

    #[test]
    fn the_message_menu_stays_open_until_it_is_dismissed() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        let texts = open_menu(&ctx, &mut menu);
        let outside = text_rect(&texts, "Open thread").left_top() - egui::vec2(40.0, 40.0);

        menu_frame(&ctx, &mut menu, Vec::new());
        assert!(menu.is_some());

        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(outside)]);
        menu_frame(&ctx, &mut menu, vec![primary(outside, true)]);
        menu_frame(&ctx, &mut menu, vec![primary(outside, false)]);
        assert!(menu.is_none(), "a click outside must close the menu");
    }

    #[test]
    fn the_message_menu_closes_on_secondary_click_outside() {
        let ctx = egui::Context::default();
        ctx.add_plugin(SelectionCapture::new());
        let mut menu = sample_menu();
        let texts = open_menu(&ctx, &mut menu);
        let outside = text_rect(&texts, "Open thread").left_top() - egui::vec2(40.0, 40.0);

        menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(outside)]);
        menu_frame(&ctx, &mut menu, vec![secondary(outside, true)]);
        menu_frame(&ctx, &mut menu, vec![secondary(outside, false)]);

        assert!(menu.is_none(), "a right click outside must close the menu");
    }

    #[test]
    fn a_thread_menu_is_dismissed_when_its_thread_is_closed() {
        let mut menu = sample_menu();
        menu.as_mut().unwrap().view_thread_id = Some("thread-1".to_owned());
        let current = menu.as_ref().unwrap();
        assert!(menu_matches_view(
            current,
            Some("channel-1"),
            Some("thread-1")
        ));

        if menu
            .as_ref()
            .is_some_and(|menu| !menu_matches_view(menu, Some("channel-1"), None))
        {
            menu = None;
        }
        assert!(menu.is_none());
    }

    #[test]
    fn the_message_menu_closes_on_escape() {
        let ctx = egui::Context::default();
        let mut menu = sample_menu();
        menu_frame(&ctx, &mut menu, Vec::new());
        let (_, opened, _) = menu_frame(
            &ctx,
            &mut menu,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(opened.is_none());
        assert!(menu.is_none(), "Escape must close the menu");
    }

    fn many_posts(count: usize) -> Vec<Post> {
        (0..count)
            .map(|i| {
                let mut post = sample_post(0);
                post.id = format!("post-{i}").into();
                post.message = format!("message {i}").into();
                post
            })
            .collect()
    }

    fn render_cull_frame(
        posts: &[Post],
        images: &mut ImageCache,
        markdown: &mut MarkdownCache,
        heights: &mut HeightCache,
        scroll_anchor: Option<&str>,
    ) -> (Vec<RenderedText>, f32) {
        let ctx = egui::Context::default();
        let content_height = std::cell::Cell::new(0.0);
        let mut emoji_textures = EmojiTextures::default();
        let custom_emoji = CustomEmojiState::default();
        let output = ctx.run_test_ui(raw_input(Vec::new()), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let output = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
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
                            emoji_textures: &mut emoji_textures,
                            custom_emoji: &custom_emoji,
                            heights,
                        };
                        for post in posts {
                            draw_or_cull_card(
                                ui,
                                post,
                                true,
                                false,
                                None,
                                &mut caches,
                                true,
                                false,
                                scroll_anchor == Some(post.id.as_str()),
                            );
                        }
                    });
                content_height.set(output.content_size.y);
            });
        });
        (rendered_texts(&output), content_height.get())
    }

    #[test]
    fn culling_preserves_content_height_and_hides_offscreen_cards() {
        let posts = many_posts(400);
        let mut images = ImageCache::default();
        let mut markdown = MarkdownCache::default();
        let mut heights = HeightCache::default();

        cull_stats::reset();
        let (_, first_height) =
            render_cull_frame(&posts, &mut images, &mut markdown, &mut heights, None);
        let first_drawn = cull_stats::drawn();
        assert!(
            first_drawn >= 400,
            "the first frame draws every card, drawn={first_drawn}"
        );

        cull_stats::reset();
        let (_, second_height) =
            render_cull_frame(&posts, &mut images, &mut markdown, &mut heights, None);
        let second_drawn = cull_stats::drawn();
        let second_culled = cull_stats::culled();
        assert!(
            second_drawn < first_drawn && second_culled > 0,
            "off-screen cards must be culled, drawn={second_drawn} culled={second_culled}"
        );
        assert!(
            (first_height - second_height).abs() < 0.5,
            "culling must not change the content height: {first_height} vs {second_height}"
        );
    }

    #[test]
    fn the_scroll_anchor_card_is_never_culled() {
        let posts = many_posts(400);
        let mut images = ImageCache::default();
        let mut markdown = MarkdownCache::default();
        let mut heights = HeightCache::default();

        render_cull_frame(&posts, &mut images, &mut markdown, &mut heights, None);

        cull_stats::reset();
        render_cull_frame(
            &posts,
            &mut images,
            &mut markdown,
            &mut heights,
            Some("post-399"),
        );
        let culled = cull_stats::culled();
        let drawn = cull_stats::drawn();
        assert!(culled > 0, "other off-screen cards are still culled");

        assert!(drawn >= 1, "the anchor card must be drawn, drawn={drawn}");
    }

    #[test]
    fn height_cache_invalidates_on_message_and_layout_change() {
        let mut heights = HeightCache::default();
        heights.prepare(400.0, 12.0, 1.0);
        heights.insert("p".to_owned(), 1, 40.0);
        assert_eq!(heights.get("p", 1), Some(40.0));
        assert_eq!(heights.get("p", 2), None, "an edited message re-measures");

        heights.prepare(401.0, 12.0, 1.0);
        assert_eq!(heights.get("p", 1), None);

        heights.insert("p".to_owned(), 1, 40.0);
        heights.prepare(401.0, 14.0, 1.0);
        assert_eq!(heights.get("p", 1), None);
    }
}
