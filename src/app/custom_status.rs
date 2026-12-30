use crate::custom_status::{CustomStatusDisplay, is_active};
use crate::mattermost::CustomStatus;
use crate::state::CustomEmojiState;
use crate::status::{DND_DURATION_MINUTES, MAX_CUSTOM_STATUS_TEXT_CHARS, duration_label};
use crate::ui;

const CUSTOM_STATUS_MODAL_HEIGHT: f32 = 720.0;

use super::App;
use super::events::{AppEvent, TaskKind};
use super::reaction_picker::{
    CELL, PickerChoice, PickerTab, emoji_cell, initial_picker_choices, picker_built_key,
    picker_choices,
};

#[derive(Clone, PartialEq, Eq)]
enum CustomStatusExpiry {
    Never,
    Minutes(u32),
    Existing(String),
}

fn show_custom_status_emoji_row(
    ui: &mut egui::Ui,
    row: usize,
    columns: usize,
    modal: &mut CustomStatusModal,
    images: &mut crate::images::ImageCache,
    textures: &mut crate::emoji::EmojiTextures,
    custom: &CustomEmojiState,
) {
    ui.horizontal(|ui| {
        for column in 0..columns {
            let Some(choice) = modal.results.get(row * columns + column) else {
                break;
            };
            let name = choice.name().to_owned();
            let Some(response) = emoji_cell(ui, images, textures, custom, choice) else {
                ui.allocate_space(egui::vec2(CELL, CELL));
                continue;
            };
            let response = response.on_hover_text(format!(":{name}:"));
            if response.clicked() {
                modal.emoji = name;
                modal.edited = true;
            }
        }
    });
}

fn custom_status_modal_layout(screen: egui::Vec2) -> (f32, f32) {
    let width = ui::modal_width_for_screen(screen, 240.0, 720.0);
    let height = CUSTOM_STATUS_MODAL_HEIGHT.min((screen.y - 32.0).max(200.0));
    (width, height)
}

impl CustomStatusExpiry {
    fn from_status(current: Option<&CustomStatus>) -> Self {
        match current
            .map(|custom| custom.expires_at.trim())
            .filter(|expires_at| !expires_at.is_empty())
        {
            Some(expires_at) => Self::Existing(expires_at.to_owned()),
            None => Self::Never,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Never => "Never",
            Self::Minutes(minutes) => duration_label(*minutes),
            Self::Existing(_) => "Keep current expiry",
        }
    }

    fn expires_at(&self) -> Option<String> {
        match self {
            Self::Never => None,
            Self::Minutes(minutes) => {
                let expires_at = jiff::Timestamp::now()
                    .checked_add(jiff::Span::new().minutes(i64::from(*minutes)))
                    .ok()?;
                Some(expires_at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
            }
            Self::Existing(expires_at) => Some(expires_at.clone()),
        }
    }
}

fn status_form_values(
    current: Option<&CustomStatus>,
) -> (String, String, Option<String>, CustomStatusExpiry) {
    let current = current.filter(|custom| is_active(custom));
    let emoji = current
        .map(|custom| custom.emoji.trim().to_owned())
        .unwrap_or_default();
    let text = current
        .map(|custom| custom.text.trim().to_owned())
        .unwrap_or_default();
    let existing_expiry = current
        .map(|custom| custom.expires_at.trim())
        .filter(|expires_at| !expires_at.is_empty())
        .map(str::to_owned);
    let expiry = CustomStatusExpiry::from_status(current);
    (emoji, text, existing_expiry, expiry)
}

enum CustomStatusAction {
    Set {
        emoji: String,
        text: String,
        expires_at: Option<String>,
    },
    Clear,
}

pub(super) struct CustomStatusModal {
    emoji: String,
    text: String,
    expiry: CustomStatusExpiry,
    existing_expiry: Option<String>,
    emoji_query: String,
    tab: PickerTab,
    results: Vec<PickerChoice>,
    built: (String, PickerTab, usize, u64, bool),
    edited: bool,
    error: Option<String>,
}

impl CustomStatusModal {
    fn new(current: Option<&CustomStatus>) -> Self {
        let (emoji, text, existing_expiry, expiry) = status_form_values(current);
        Self {
            emoji,
            text,
            expiry,
            existing_expiry,
            emoji_query: String::new(),
            tab: PickerTab::System,
            results: initial_picker_choices(),
            built: (String::new(), PickerTab::System, 0, 0, false),
            edited: false,
            error: None,
        }
    }

    pub(super) fn set_error(&mut self, message: String) {
        self.error = Some(message);
    }

    pub(super) fn sync_from_loaded(&mut self, current: Option<&CustomStatus>) {
        if self.edited {
            return;
        }
        let (emoji, text, existing_expiry, expiry) = status_form_values(current);
        self.emoji = emoji;
        self.text = text;
        self.existing_expiry = existing_expiry;
        self.expiry = expiry;
    }

    fn rebuild_results(&mut self, custom: &CustomEmojiState) {
        self.results = picker_choices(&self.emoji_query, self.tab, custom);
    }
}

impl App {
    pub(super) fn open_custom_status(&mut self) {
        if self.overlays.delete_post_pending() {
            return;
        }
        self.close_transient_menus();
        self.overlays.settings_open = false;
        self.overlays.about_open = false;
        self.overlays.custom_status = Some(CustomStatusModal::new(
            self.state.own_status.custom_status.as_ref(),
        ));
        if !self.state.custom_emoji.load.loaded && !self.state.custom_emoji.load.loading {
            self.load_custom_emoji();
        }
        if !self.state.own_status.loading && !self.state.own_status.updating {
            self.load_own_status();
        }
    }

    pub(super) fn show_custom_status_modal(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.overlays.custom_status.take() else {
            return;
        };
        let updating = self.state.own_status.updating;
        let screen = ctx.content_rect().size();
        let (width, height) = custom_status_modal_layout(screen);
        let mut action = None;
        let mut images = std::mem::take(&mut self.images);
        let mut textures = std::mem::take(&mut self.emoji_textures);
        let custom = &self.state.custom_emoji;
        let modal_response = ui::show_modal_with_height(
            ctx,
            "custom-status-modal",
            "Set custom status",
            width,
            height,
            |ui| {
                let max_height = ui.available_height().max(120.0);
                let emoji_height = (max_height - 300.0).clamp(160.0, 560.0);
                egui::ScrollArea::vertical()
                    .id_salt("custom-status-modal-scroll")
                    .max_height(max_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let preview = CustomStatus {
                            emoji: modal.emoji.clone(),
                            text: modal.text.clone(),
                            expires_at: String::new(),
                        };
                        ui.horizontal(|ui| {
                            ui.label("Status");
                            if let Some(display) = CustomStatusDisplay::new(&preview, custom) {
                                let _ = display.emoji_response(ui, 20.0);
                            }
                            if modal.emoji.trim().is_empty() && modal.text.trim().is_empty() {
                                ui.weak("No status");
                            } else {
                                let text = modal.text.trim();
                                if !text.is_empty() {
                                    ui.label(text);
                                }
                            }
                            if !modal.emoji.trim().is_empty() && ui.button("Remove emoji").clicked()
                            {
                                modal.emoji.clear();
                                modal.edited = true;
                            }
                        });
                        ui.add_space(6.0);
                        ui.label("Emoji");
                        let search_response = ui.add(
                            egui::TextEdit::singleline(&mut modal.emoji_query)
                                .hint_text("Search emoji")
                                .desired_width(f32::INFINITY),
                        );
                        if modal.emoji_query.trim().is_empty() {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(modal.tab == PickerTab::System, "System")
                                    .clicked()
                                {
                                    modal.tab = PickerTab::System;
                                }
                                let label = if custom.load.loaded {
                                    format!("Custom ({})", custom.len())
                                } else {
                                    "Custom".to_owned()
                                };
                                if ui
                                    .selectable_label(modal.tab == PickerTab::Custom, label)
                                    .clicked()
                                {
                                    modal.tab = PickerTab::Custom;
                                }
                            });
                        }
                        let key = picker_built_key(&modal.emoji_query, modal.tab, custom);
                        if modal.built != key {
                            modal.rebuild_results(custom);
                            modal.built = key;
                        }
                        let enter = !modal.emoji_query.trim().is_empty()
                            && search_response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        if modal.results.is_empty() {
                            let message = match (modal.emoji_query.trim().is_empty(), modal.tab) {
                                (true, PickerTab::Custom)
                                    if !custom.load.loaded && custom.load.loading =>
                                {
                                    "Loading custom emoji…"
                                }
                                (true, PickerTab::Custom) if !custom.load.loaded => {
                                    "Custom emoji could not be loaded"
                                }
                                (true, PickerTab::Custom) => "No custom emoji on this server",
                                _ => "No matching emoji",
                            };
                            ui.weak(message);
                        } else {
                            let spacing = ui.spacing().item_spacing.x;
                            let columns = (((ui.available_width() + spacing) / (CELL + spacing))
                                .floor() as usize)
                                .max(1);
                            let rows = modal.results.len().div_ceil(columns);
                            let row_spacing = ui.spacing().item_spacing.y;
                            let content_height = rows as f32 * (CELL + row_spacing) - row_spacing;
                            if content_height <= emoji_height {
                                egui::ScrollArea::vertical()
                                    .id_salt("custom-status-emoji-scroll")
                                    .max_height(emoji_height)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        for row in 0..rows {
                                            show_custom_status_emoji_row(
                                                ui,
                                                row,
                                                columns,
                                                &mut modal,
                                                &mut images,
                                                &mut textures,
                                                custom,
                                            );
                                        }
                                    });
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("custom-status-emoji-scroll")
                                    .max_height(emoji_height)
                                    .auto_shrink([false, false])
                                    .show_rows(ui, CELL, rows, |ui, row_range| {
                                        for row in row_range {
                                            show_custom_status_emoji_row(
                                                ui,
                                                row,
                                                columns,
                                                &mut modal,
                                                &mut images,
                                                &mut textures,
                                                custom,
                                            );
                                        }
                                    });
                            }
                            if enter && let Some(choice) = modal.results.first() {
                                modal.emoji = choice.name().to_owned();
                                modal.edited = true;
                            }
                        }
                        ui.add_space(6.0);
                        ui.label("Status text");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut modal.text)
                                    .hint_text("What's your status?")
                                    .char_limit(MAX_CUSTOM_STATUS_TEXT_CHARS)
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            modal.edited = true;
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Clear after");
                            let previous_expiry = modal.expiry.clone();
                            let existing_expiry = modal
                                .existing_expiry
                                .as_ref()
                                .map(|expires_at| CustomStatusExpiry::Existing(expires_at.clone()));
                            egui::ComboBox::from_id_salt("custom-status-expiry")
                                .selected_text(modal.expiry.label())
                                .show_ui(ui, |ui| {
                                    if let Some(existing) = existing_expiry {
                                        ui.selectable_value(
                                            &mut modal.expiry,
                                            existing,
                                            "Keep current expiry",
                                        );
                                    }
                                    ui.selectable_value(
                                        &mut modal.expiry,
                                        CustomStatusExpiry::Never,
                                        "Never",
                                    );
                                    for minutes in DND_DURATION_MINUTES {
                                        ui.selectable_value(
                                            &mut modal.expiry,
                                            CustomStatusExpiry::Minutes(minutes),
                                            duration_label(minutes),
                                        );
                                    }
                                });
                            if modal.expiry != previous_expiry {
                                modal.edited = true;
                            }
                        });
                        if let Some(error) = modal.error.as_deref() {
                            ui.add_space(4.0);
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!updating, egui::Button::new("Set"))
                                .clicked()
                            {
                                let emoji = modal.emoji.trim().to_owned();
                                let text = modal.text.trim().to_owned();
                                if emoji.is_empty() && text.is_empty() {
                                    modal.error =
                                        Some("Choose an emoji or enter status text".to_owned());
                                } else {
                                    modal.error = None;
                                    action = Some(CustomStatusAction::Set {
                                        emoji,
                                        text,
                                        expires_at: modal.expiry.expires_at(),
                                    });
                                }
                            }
                            if ui
                                .add_enabled(!updating, egui::Button::new("Clear"))
                                .clicked()
                            {
                                modal.error = None;
                                action = Some(CustomStatusAction::Clear);
                            }
                            if updating {
                                ui.add(egui::Spinner::new().size(16.0));
                                ui.weak("Saving…");
                            }
                        });
                    });
            },
        );
        self.images = images;
        self.emoji_textures = textures;
        if let Some(action) = action {
            self.overlays.custom_status = Some(modal);
            match action {
                CustomStatusAction::Set {
                    emoji,
                    text,
                    expires_at,
                } => self.set_custom_status(emoji, text, expires_at),
                CustomStatusAction::Clear => self.clear_custom_status(),
            }
            return;
        }
        if updating {
            self.overlays.custom_status = Some(modal);
            return;
        }
        if modal_response.is_dismissed() {
            return;
        }
        self.overlays.custom_status = Some(modal);
    }

    fn set_custom_status(&mut self, emoji: String, text: String, expires_at: Option<String>) {
        let Some((request_id, api)) = self.begin_status_update() else {
            return;
        };
        let custom_status = Some(CustomStatus {
            emoji: emoji.clone(),
            text: text.clone(),
            expires_at: expires_at.clone().unwrap_or_default(),
        });
        let events = self.sender();
        self.spawn_task(TaskKind::OwnStatusUpdate, async move {
            let result = api
                .set_own_custom_status(&emoji, &text, expires_at.as_deref())
                .await;
            events.send_app(AppEvent::CustomStatusUpdated {
                request_id,
                custom_status,
                result,
            });
        });
    }

    fn clear_custom_status(&mut self) {
        let Some((request_id, api)) = self.begin_status_update() else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::OwnStatusUpdate, async move {
            let result = api.clear_own_custom_status().await;
            events.send_app(AppEvent::CustomStatusUpdated {
                request_id,
                custom_status: None,
                result,
            });
        });
    }
}

#[cfg(test)]
#[path = "../tests/app/custom_status.rs"]
mod tests;
