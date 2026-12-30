use crate::mattermost::{ApiError, Post};
use crate::settings::SendShortcut;
use crate::ui;

use super::App;
use super::events::{AppEvent, TaskKind};

#[derive(Clone)]
pub(super) struct EditPost {
    post_id: String,
    channel_id: String,
    original: String,
    draft: String,
    request_id: u64,
    pending: bool,
    error: Option<String>,
    focus: bool,
}

impl EditPost {
    pub(super) fn post_id(&self) -> &str {
        &self.post_id
    }

    pub(super) fn channel_id(&self) -> &str {
        &self.channel_id
    }

    pub(super) fn draft(&self) -> &str {
        &self.draft
    }

    pub(super) fn request_focus(&mut self) {
        self.focus = true;
    }

    fn can_save(&self) -> bool {
        !self.pending && !self.draft.trim().is_empty() && self.draft != self.original
    }
}

#[derive(Default)]
pub(super) struct EditComposerOutcome {
    pub(super) save: bool,
    pub(super) cancel: bool,
    pub(super) mention_active: bool,
}

impl App {
    pub(super) fn open_edit_post(&mut self, post_id: String, channel_id: String, message: String) {
        if self.state.current_user_id().is_none() {
            return;
        }
        self.cancel_task(TaskKind::EditPost);
        self.requests.edit_post = self.requests.edit_post.wrapping_add(1);
        self.edit_post = Some(EditPost {
            post_id,
            channel_id: channel_id.clone(),
            original: message.clone(),
            draft: message,
            request_id: self.requests.edit_post,
            pending: false,
            error: None,
            focus: true,
        });
        self.overlays.thread_menu = None;
        self.overlays.composer_menu = None;
        self.mention_input = ui::MentionInputState::default();
        ui::clear_text_edit_state(&self.events.ctx, ui::edit_post_input_id());
        self.prepare_mention_channel(Some(&channel_id));
        ui::reset_composer_panel_height(&self.events.ctx);
        self.events.ctx.request_repaint();
    }

    pub(super) fn show_edit_composer_row(
        &mut self,
        ui: &mut egui::Ui,
        send_shortcut: SendShortcut,
        spellcheck_ranges: &[std::ops::Range<usize>],
    ) -> EditComposerOutcome {
        let mut outcome = EditComposerOutcome::default();
        let modal_open = self.has_modal();
        let Some(edit) = self.edit_post.as_mut() else {
            return outcome;
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Editing message").strong());
            if let Some(error) = edit.error.as_deref() {
                ui.add(
                    egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color))
                        .truncate(),
                )
                .on_hover_text(error);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Cancel").clicked() {
                    outcome.cancel = true;
                }
                if edit.pending {
                    ui.spinner();
                }
            });
        });
        let send_enabled = edit.can_save();
        let request_focus = edit.focus;
        let pending = edit.pending;
        let mention_input = &mut self.mention_input;
        let mention_users = self.mention_users.as_deref().unwrap_or_default();
        let mention_loading = self.mention_loading;
        let mention_error = self.mention_error.as_deref();
        let secondary_click = (!pending && !modal_open)
            .then(|| super::chat::context_secondary_click(ui.ctx()))
            .flatten();
        let row = ui::composer_row_with_mentions(
            ui,
            ui::ComposerRow {
                draft: &mut edit.draft,
                mention_state: mention_input,
                hint: "Edit message…",
                send_label: "Save",
                send_enabled,
                attach_enabled: false,
                enabled: !pending,
                show_attach: false,
                editor_id: Some(ui::edit_post_input_id()),
                send_shortcut,
                users: mention_users,
                loading: mention_loading,
                error: mention_error,
                request_focus,
                secondary_click,
                spellcheck_ranges,
            },
        );
        if !pending && !modal_open {
            super::chat::show_composer_context_menu(
                &mut self.overlays.composer_menu,
                ui.ctx(),
                row.editor_id,
                None,
                row.editor_rect,
                row.secondary_click,
                &mut edit.draft,
            );
        }
        outcome.save = row.send;
        outcome.mention_active = row.mention_active;
        if edit.focus
            && ui
                .ctx()
                .memory(|memory| memory.has_focus(ui::edit_post_input_id()))
        {
            edit.focus = false;
        }
        outcome
    }

    pub(super) fn submit_edit_post(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(edit) = self.edit_post.as_mut() else {
            return;
        };
        if !edit.can_save() {
            return;
        }
        self.requests.edit_post = self.requests.edit_post.wrapping_add(1);
        let request_id = self.requests.edit_post;
        edit.request_id = request_id;
        let post_id = edit.post_id.clone();
        let message = edit.draft.clone();
        edit.pending = true;
        edit.error = None;
        self.overlays.composer_menu = None;
        let events = self.sender();
        self.spawn_task(TaskKind::EditPost, async move {
            let result = api.patch_post(&post_id, &message).await;
            events.send_app(AppEvent::PostEditFinished {
                request_id,
                post_id,
                result,
            });
        });
        self.events.ctx.request_repaint();
    }

    pub(super) fn finish_post_edit(
        &mut self,
        request_id: u64,
        post_id: String,
        result: Result<Post, ApiError>,
    ) {
        if request_id != self.requests.edit_post {
            return;
        }
        let matches = self
            .edit_post
            .as_ref()
            .is_some_and(|edit| edit.request_id == request_id && edit.post_id == post_id);
        if self.state.is_post_deleted(&post_id) {
            if matches {
                self.discard_edit_post();
            }
            return;
        }
        match result {
            Ok(post) => {
                self.state.apply_post_edit(&post);
                if !self.tabs.is_empty() {
                    self.handle_post_edit_across_tabs(&post);
                }
                self.cache_preview(&post.channel_id, &post);
                if matches {
                    self.state.set_status("Message edited");
                    self.discard_edit_post();
                }
            }
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
            }
            Err(error) => {
                if matches {
                    if let Some(edit) = self.edit_post.as_mut() {
                        edit.pending = false;
                        edit.focus = true;
                        edit.error = Some(error.to_string());
                    }
                    self.events.ctx.request_repaint();
                }
            }
        }
    }

    pub(super) fn recover_edit_after_event_overflow(&mut self) {
        if let Some(edit) = self.edit_post.as_mut()
            && edit.pending
        {
            edit.pending = false;
            edit.focus = true;
            edit.error = Some("The edit result was lost; save the message again".to_owned());
        }
    }

    pub(super) fn suspend_edit_post_for_tab_switch(&mut self) {
        let pending = self.edit_post.as_ref().is_some_and(|edit| edit.pending);
        if !pending {
            return;
        }
        self.cancel_task(TaskKind::EditPost);
        self.requests.edit_post = self.requests.edit_post.wrapping_add(1);
        if let Some(edit) = self.edit_post.as_mut() {
            edit.pending = false;
            edit.focus = true;
            edit.error = Some("Edit was interrupted when switching tabs".to_owned());
        }
    }

    pub(super) fn resume_edit_post_after_tab_switch(&mut self) {
        if let Some(edit) = self.edit_post.as_mut() {
            edit.focus = true;
        }
    }

    pub(super) fn discard_stale_edit_post(&mut self) {
        let stale = self.edit_post.as_ref().is_some_and(|edit| {
            self.state.selected_channel.as_deref() != Some(edit.channel_id.as_str())
        });
        if stale {
            self.cancel_edit_post();
        }
    }

    pub(super) fn cancel_edit_post(&mut self) {
        self.cancel_task(TaskKind::EditPost);
        self.requests.edit_post = self.requests.edit_post.wrapping_add(1);
        self.discard_edit_post();
    }

    pub(super) fn discard_edit_post(&mut self) {
        if self.edit_post.take().is_none() {
            return;
        }
        self.overlays.composer_menu = None;
        self.mention_input = ui::MentionInputState::default();
        ui::clear_text_edit_state(&self.events.ctx, ui::edit_post_input_id());
        self.focus_composer = true;
        ui::reset_composer_panel_height(&self.events.ctx);
    }
}

#[cfg(test)]
#[path = "../tests/app/edit_post.rs"]
mod tests;
