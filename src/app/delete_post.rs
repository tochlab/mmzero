use crate::mattermost::ApiError;
use crate::state::UiEvent;
use crate::ui;

use super::App;
use super::events::{AppEvent, TaskKind};

pub(super) struct DeletePost {
    post_id: String,
    channel_id: String,
    root_id: Option<String>,
    request_id: u64,
    pending: bool,
    error: Option<String>,
}

impl DeletePost {
    pub(super) fn post_id(&self) -> &str {
        &self.post_id
    }

    pub(super) fn channel_id(&self) -> &str {
        &self.channel_id
    }

    pub(super) fn is_pending(&self) -> bool {
        self.pending
    }
}

impl App {
    pub(super) fn open_delete_post(&mut self, post_id: String, channel_id: String) {
        if self.state.current_user_id().is_none() {
            return;
        }
        self.cancel_task(TaskKind::DeletePost);
        self.requests.delete_post = self.requests.delete_post.wrapping_add(1);
        let root_id = self.state.post_root_id(&post_id);
        self.overlays.delete_post = Some(DeletePost {
            post_id,
            channel_id,
            root_id,
            request_id: self.requests.delete_post,
            pending: false,
            error: None,
        });
        self.overlays.thread_menu = None;
        self.events.ctx.request_repaint();
    }

    pub(super) fn show_delete_post_modal(&mut self, ctx: &egui::Context) {
        let Some(delete) = self.overlays.delete_post.as_ref() else {
            return;
        };
        let pending = delete.pending;
        let error = delete.error.clone();
        let mut open = true;
        let mut confirm = false;
        let width = ui::modal_width(ctx, 240.0, 420.0);
        let modal = ui::show_modal(ctx, "delete-post-modal", "Delete message", width, |ui| {
            ui.label("This message will be deleted for everyone. This cannot be undone.");
            if let Some(error) = error.as_deref() {
                ui.add(
                    egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color))
                        .truncate(),
                )
                .on_hover_text(error);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!pending, egui::Button::new("Delete"))
                    .clicked()
                {
                    confirm = true;
                }
                if ui
                    .add_enabled(!pending, egui::Button::new("Cancel"))
                    .clicked()
                {
                    open = false;
                }
                if pending {
                    ui.spinner();
                }
            });
        });
        if !pending && (!open || modal.is_dismissed()) {
            self.cancel_delete_post();
            return;
        }
        if confirm {
            self.submit_delete_post();
        }
    }

    fn submit_delete_post(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(delete) = self.overlays.delete_post.as_mut() else {
            return;
        };
        if delete.pending {
            return;
        }
        delete.pending = true;
        delete.error = None;
        let request_id = delete.request_id;
        let post_id = delete.post_id.clone();
        let channel_id = delete.channel_id.clone();
        let root_id = delete.root_id.clone();
        let events = self.sender();
        self.spawn_task(TaskKind::DeletePost, async move {
            let result = api.delete_post(&post_id).await;
            events.send_app(AppEvent::PostDeleteFinished {
                request_id,
                post_id,
                channel_id,
                root_id,
                result,
            });
        });
        self.events.ctx.request_repaint();
    }

    pub(super) fn finish_post_delete(
        &mut self,
        request_id: u64,
        post_id: String,
        channel_id: String,
        root_id: Option<String>,
        result: Result<(), ApiError>,
    ) {
        let matches = self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.request_id == request_id && delete.post_id == post_id);
        if !matches {
            return;
        }
        match result {
            Ok(()) => {
                self.overlays.delete_post = None;
                self.previews.remove_post(&channel_id, &post_id);
                if self
                    .edit_post
                    .as_ref()
                    .is_some_and(|edit| edit.post_id() == post_id)
                {
                    self.cancel_edit_post();
                    self.state
                        .set_status("The message was deleted before the edit was saved");
                }
                self.state.set_status("Message deleted");
                let deleted_post_id = post_id.clone();
                let deleted_root_id = root_id.clone();
                let actions = self.state.apply_event(UiEvent::PostDeleted {
                    post_id,
                    channel_id,
                    root_id,
                });
                if !self.tabs.is_empty() {
                    self.handle_post_deleted_across_tabs(
                        &deleted_post_id,
                        deleted_root_id.as_deref(),
                    );
                    self.tabs_on_post_deleted(&deleted_post_id);
                }
                self.handle_actions(actions);
            }
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
            }
            Err(error) => {
                if let Some(delete) = self.overlays.delete_post.as_mut() {
                    delete.pending = false;
                    delete.error = Some(error.to_string());
                }
            }
        }
        self.events.ctx.request_repaint();
    }

    pub(super) fn recover_delete_after_event_overflow(&mut self) {
        if let Some(delete) = self.overlays.delete_post.as_mut()
            && delete.pending
        {
            delete.pending = false;
            delete.error =
                Some("The delete result was lost; the message may already be deleted".to_owned());
        }
    }

    pub(super) fn discard_stale_delete_post(&mut self) {
        let stale = self.overlays.delete_post.as_ref().is_some_and(|delete| {
            !delete.pending
                && self.state.selected_channel.as_deref() != Some(delete.channel_id.as_str())
        });
        if stale {
            self.overlays.delete_post = None;
        }
    }

    pub(super) fn close_delete_post(&mut self) {
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.pending)
        {
            return;
        }
        self.cancel_delete_post();
    }

    pub(super) fn cancel_delete_post(&mut self) {
        self.cancel_task(TaskKind::DeletePost);
        self.overlays.delete_post = None;
    }
}
