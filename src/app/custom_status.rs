use crate::custom_status::{CustomStatusDisplay, is_active};
use crate::emoji;
use crate::mattermost::CustomStatus;
use crate::state::CustomEmojiState;
use crate::status::{DND_DURATION_MINUTES, MAX_CUSTOM_STATUS_TEXT_CHARS, duration_label};
use crate::ui;

use super::App;
use super::events::{AppEvent, TaskKind};
use super::reaction_picker::{CELL, PickerChoice, PickerTab, emoji_cell};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CustomStatusExpiry {
    Never,
    Minutes(u32),
}

impl CustomStatusExpiry {
    fn label(self) -> &'static str {
        match self {
            Self::Never => "Never",
            Self::Minutes(minutes) => duration_label(minutes),
        }
    }

    fn expires_at(self) -> Option<String> {
        match self {
            Self::Never => None,
            Self::Minutes(minutes) => {
                let expires_at = chrono::Utc::now() + chrono::Duration::minutes(i64::from(minutes));
                Some(expires_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            }
        }
    }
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
    emoji_query: String,
    tab: PickerTab,
    results: Vec<PickerChoice>,
    built: (String, PickerTab, usize, u64, bool),
    edited: bool,
    error: Option<String>,
}

impl CustomStatusModal {
    fn new(current: Option<&CustomStatus>) -> Self {
        let current = current.filter(|custom| is_active(custom));
        Self {
            emoji: current
                .map(|custom| custom.emoji.trim().to_owned())
                .unwrap_or_default(),
            text: current
                .map(|custom| custom.text.trim().to_owned())
                .unwrap_or_default(),
            expiry: CustomStatusExpiry::Never,
            emoji_query: String::new(),
            tab: PickerTab::System,
            results: emoji::search("")
                .into_iter()
                .map(PickerChoice::System)
                .collect(),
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
        let current = current.filter(|custom| is_active(custom));
        self.emoji = current
            .map(|custom| custom.emoji.trim().to_owned())
            .unwrap_or_default();
        self.text = current
            .map(|custom| custom.text.trim().to_owned())
            .unwrap_or_default();
    }

    fn rebuild_results(&mut self, custom: &CustomEmojiState) {
        let mut results = Vec::new();
        let query = self.emoji_query.trim();
        if query.is_empty() {
            match self.tab {
                PickerTab::System => {
                    results.extend(emoji::search("").into_iter().map(PickerChoice::System));
                }
                PickerTab::Custom => {
                    results.extend(custom.names().iter().cloned().map(PickerChoice::Custom));
                }
            }
        } else {
            results.extend(emoji::search(query).into_iter().map(PickerChoice::System));
            if custom.load.loaded {
                results.extend(
                    custom
                        .search(query)
                        .into_iter()
                        .map(|name| PickerChoice::Custom(name.to_owned())),
                );
            }
        }
        self.results = results;
    }
}

impl App {
    pub(super) fn open_custom_status(&mut self) {
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.is_pending())
        {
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
        let width = (ctx.content_rect().width() - 48.0).clamp(320.0, 480.0);
        let mut action = None;
        let mut close = false;
        let mut images = std::mem::take(&mut self.images);
        let mut textures = std::mem::take(&mut self.emoji_textures);
        let custom = &self.state.custom_emoji;
        let modal_response =
            egui::Modal::new(egui::Id::unique("custom-status-modal")).show(ctx, |ui| {
                ui.set_min_width(width);
                ui.set_max_width(width);
                if ui::modal_header(ui, "Set custom status") {
                    close = true;
                }
                let max_height = (ctx.content_rect().height() - 96.0).max(120.0);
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
                        let search_focused = search_response.has_focus();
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
                        let key = (
                            modal.emoji_query.clone(),
                            modal.tab,
                            custom.len(),
                            custom.load.generation,
                            custom.load.loaded,
                        );
                        if modal.built != key {
                            modal.rebuild_results(custom);
                            modal.built = key;
                        }
                        let enter = search_focused
                            && !modal.emoji_query.trim().is_empty()
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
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
                            egui::ScrollArea::vertical()
                                .id_salt("custom-status-emoji-scroll")
                                .max_height(170.0)
                                .auto_shrink([false, false])
                                .show_rows(ui, CELL, rows, |ui, row_range| {
                                    for row in row_range {
                                        ui.horizontal(|ui| {
                                            for column in 0..columns {
                                                let Some(choice) =
                                                    modal.results.get(row * columns + column)
                                                else {
                                                    break;
                                                };
                                                let Some(response) = emoji_cell(
                                                    ui,
                                                    &mut images,
                                                    &mut textures,
                                                    custom,
                                                    choice,
                                                ) else {
                                                    ui.allocate_space(egui::vec2(CELL, CELL));
                                                    continue;
                                                };
                                                let response = response
                                                    .on_hover_text(format!(":{}:", choice.name()));
                                                if response.clicked() {
                                                    modal.emoji = choice.name().to_owned();
                                                    modal.edited = true;
                                                }
                                            }
                                        });
                                    }
                                });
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
                            let previous_expiry = modal.expiry;
                            egui::ComboBox::from_id_salt("custom-status-expiry")
                                .selected_text(modal.expiry.label())
                                .show_ui(ui, |ui| {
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
            });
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
        if close || modal_response.should_close() {
            return;
        }
        self.overlays.custom_status = Some(modal);
    }

    fn set_custom_status(&mut self, emoji: String, text: String, expires_at: Option<String>) {
        let Some(request_id) = self.begin_status_update() else {
            return;
        };
        let Some(api) = self.state.api.clone() else {
            self.state.own_status.updating = false;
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
        let Some(request_id) = self.begin_status_update() else {
            return;
        };
        let Some(api) = self.state.api.clone() else {
            self.state.own_status.updating = false;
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
mod tests {
    use super::*;

    #[test]
    fn expiry_presets_use_future_iso_timestamps_and_never_has_none() {
        assert_eq!(CustomStatusExpiry::Never.expires_at(), None);
        let expires_at = CustomStatusExpiry::Minutes(30).expires_at().unwrap();
        let parsed = chrono::DateTime::parse_from_rfc3339(&expires_at).unwrap();
        assert!(parsed > chrono::Utc::now());
        assert_eq!(CustomStatusExpiry::Minutes(60).label(), "1 hour");
        assert_eq!(CustomStatusExpiry::Minutes(480).label(), "8 hours");
    }

    #[test]
    fn modal_prefills_active_status_and_does_not_overwrite_user_edits() {
        let current = CustomStatus {
            emoji: "palm_tree".to_owned(),
            text: "On holiday".to_owned(),
            expires_at: "2999-01-01T00:00:00Z".to_owned(),
        };
        let mut modal = CustomStatusModal::new(Some(&current));
        assert_eq!(modal.emoji, "palm_tree");
        assert_eq!(modal.text, "On holiday");

        let updated = CustomStatus {
            emoji: "house".to_owned(),
            text: "Working from home".to_owned(),
            expires_at: String::new(),
        };
        modal.sync_from_loaded(Some(&updated));
        assert_eq!(modal.emoji, "house");
        assert_eq!(modal.text, "Working from home");

        modal.edited = true;
        modal.sync_from_loaded(Some(&current));
        assert_eq!(modal.emoji, "house");
        assert_eq!(modal.text, "Working from home");
    }
}
