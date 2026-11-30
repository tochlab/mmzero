use super::*;

impl App {
    pub(in crate::app) fn show_composer_panel(&mut self, ui: &mut egui::Ui) {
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

    pub(in crate::app) fn current_composer_key(&self) -> Option<String> {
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
}
