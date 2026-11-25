use std::collections::HashMap;

use eframe::egui;

use crate::attachments::{delete_pasted_image, pasted_image_dir, save_pasted_image};
use crate::avatar;
use crate::display;
use crate::emoji::{self, EmojiTextures};
use crate::images::{ImageCache, ImageKey, ImageSlot, fit_attachment_size};
use crate::markdown::MarkdownCache;
use crate::mattermost::{CustomStatus, FileAttachment, Post, UserProfile};
use crate::reactions;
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
use self::message::{CardCaches, CardContext, draw_or_cull_card, message_card};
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
    can_edit: bool,
    pinned: bool,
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

impl App {
    pub(super) fn show_composer(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let editing = self.edit_post.is_some();
        let request_focus = !editing && self.focus_composer;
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
            && !self.state.sending()
            && (!self.state.draft.trim().is_empty() || !selected_files.is_empty());
        let attach_enabled = !self.state.sending() && self.state.selected_channel.is_some();
        let ctrl_enter = ctx.input(ctrl_enter_pressed);
        let mention_channel = self.state.selected_channel.clone();
        self.prepare_mention_channel(mention_channel.as_deref());
        let mut send = false;
        let mut attach = false;
        let mut mention_active = false;
        let mut remove_files = Vec::new();
        let mut edit_outcome = EditComposerOutcome::default();
        egui::Panel::bottom(ui::COMPOSER_PANEL_ID)
            .default_size(ui::composer_panel_height(&ctx))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        if editing {
                            edit_outcome = self.show_edit_composer_row(ui, ctrl_enter);
                        } else {
                            remove_files = attachment_chips(ui, &selected_files);
                            let outcome = ui::composer_row_with_mentions(
                                ui,
                                ui::ComposerRow {
                                    draft: &mut self.state.draft,
                                    mention_state: &mut self.mention_input,
                                    hint,
                                    send_label: "Send",
                                    send_enabled: enabled,
                                    attach_enabled,
                                    show_attach: true,
                                    editor_id: None,
                                    ctrl_enter,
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
        if editing {
            if ui::keyboard_available(ui) {
                let escaped = ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if edit_outcome.cancel || escaped {
                    self.cancel_edit_post();
                } else if edit_outcome.save {
                    self.submit_edit_post();
                } else if edit_outcome.mention_active
                    && let Some(channel_id) = self.state.selected_channel.clone()
                {
                    self.load_mention_users(channel_id);
                }
            }
            return;
        }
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
                                                if post.edit_at > 0 {
                                                    ui.small("(edited)").on_hover_text(format!(
                                                        "Edited {}",
                                                        display::format_full_local(post.edit_at)
                                                    ));
                                                }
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
        let can_load_older =
            self.state.thread.can_load_older_thread && !self.state.thread_loading();
        let stick =
            self.state.thread.thread_viewing_latest || self.state.thread.thread_jump_to_latest;
        let force_bottom = self.state.thread.thread_jump_to_latest;
        let composer_key = self.current_composer_key();
        let editing = self.edit_post.is_some();
        let request_focus = !editing && self.focus_composer;
        let selected_files = composer_key
            .as_ref()
            .and_then(|key| self.attachments.get(key))
            .cloned()
            .unwrap_or_default();
        let send_enabled = !self.state.sending()
            && (!self.state.thread.thread_draft.trim().is_empty() || !selected_files.is_empty());
        let attach_enabled = !self.state.sending() && reply_channel.is_some();
        let ctrl_enter = ctx.input(ctrl_enter_pressed);
        let mut close = false;
        let mut load_older = false;
        let mut send_reply = false;
        let mut attach = false;
        let mut mention_active = false;
        let mut remove_files = Vec::new();
        let mut edit_outcome = EditComposerOutcome::default();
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
            && self.edit_post.is_none()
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
                        if editing {
                            edit_outcome = self.show_edit_composer_row(ui, ctrl_enter);
                        } else {
                            remove_files = attachment_chips(ui, &selected_files);
                            let outcome = ui::composer_row_with_mentions(
                                ui,
                                ui::ComposerRow {
                                    draft: &mut self.state.thread.thread_draft,
                                    mention_state: &mut self.mention_input,
                                    hint: "Reply in thread…",
                                    send_label: "Reply",
                                    send_enabled,
                                    attach_enabled,
                                    show_attach: true,
                                    editor_id: None,
                                    ctrl_enter,
                                    users: self.mention_users.as_deref().unwrap_or_default(),
                                    loading: self.mention_loading,
                                    error: self.mention_error.as_deref(),
                                    request_focus,
                                },
                            );
                            send_reply = outcome.send;
                            attach = outcome.attach;
                            mention_active = outcome.mention_active;
                        }
                    });
            });
        let edit_actions_allowed = ui::keyboard_available(ui);
        let edit_escaped = editing
            && edit_actions_allowed
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if request_focus && ui::composer_input_has_focus(&ctx) {
            self.focus_composer = false;
        }
        if !editing {
            self.attach_pasted_image(&ctx, composer_key.as_deref());
            if mention_active && let Some(channel_id) = reply_channel.clone() {
                self.load_mention_users(channel_id);
            }
        }
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        let busy = self.state.thread_loading();
        let thread_posts = &self.state.thread.thread_posts;
        let custom_emoji = &self.state.custom_emoji;
        let load_images = self.image_viewer.is_none();
        let images = &mut self.images;
        let markdown = &mut self.markdown;
        let emoji_textures = &mut self.emoji_textures;
        let heights = &mut self.heights;
        let mut caches = CardCaches {
            images,
            markdown,
            emoji_textures,
            custom_emoji,
            heights,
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
                        match message_card(ui, root, false, own, &mut card_context) {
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
                                can_edit,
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
                                        can_edit,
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
                                can_edit,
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
                                        can_edit,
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
        if editing && edit_actions_allowed {
            if edit_outcome.cancel || edit_escaped {
                self.cancel_edit_post();
            } else if edit_outcome.save {
                self.submit_edit_post();
            } else if edit_outcome.mention_active
                && let Some(channel_id) = reply_channel.clone()
            {
                self.load_mention_users(channel_id);
            }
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
                let title_size = ui
                    .style()
                    .text_styles
                    .get(&egui::TextStyle::Body)
                    .map(|font| font.size)
                    .unwrap_or(DEFAULT_FONT_SIZE);
                ui.label(egui::RichText::new(&label).size(title_size));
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
                        match action {
                            MessageAction::OpenThread => open_thread = Some(post.id.to_string()),
                            MessageAction::ShowThreadMenu {
                                pos,
                                copy_text,
                                links,
                                message,
                                can_open_thread,
                                can_edit,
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
                                    can_edit,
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
