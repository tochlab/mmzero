use std::collections::HashSet;

use crate::images::ImageCache;
use crate::mattermost::{ApiError, MentionUser};
use crate::state::{Action, PresenceState};

use super::App;
use super::events::{AppEvent, TaskKind};
use super::user_directory::poll_directory_search;
use super::user_picker::{
    UserPicker, UserPickerAction, UserPickerConfig, UserPickerKeys, UserPickerRender,
    show_user_picker,
};

pub(super) struct AddMembersModal {
    channel_id: String,
    pub(super) picker: UserPicker,
    submitting: bool,
    request_id: Option<u64>,
    submit_error: Option<String>,
}

impl AddMembersModal {
    fn new(channel_id: String) -> Self {
        Self {
            channel_id,
            picker: UserPicker::new(),
            submitting: false,
            request_id: None,
            submit_error: None,
        }
    }
}

enum AddMembersAction {
    Close,
    Submit(Vec<MentionUser>),
}

impl App {
    pub(super) fn open_add_members(&mut self, channel_id: String) {
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.is_pending())
        {
            return;
        }
        if self.state.is_one_to_one_channel(&channel_id) {
            return;
        }
        let Some(team_id) = self.state.selected_team.clone() else {
            self.state
                .set_error_status("Select a team before adding channel members");
            return;
        };
        self.close_transient_menus();
        self.requests.directory = self.requests.directory.wrapping_add(1);
        let request_id = self.requests.directory;
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
        let mut modal = AddMembersModal::new(channel_id);
        modal.picker.search.generation = request_id;
        self.overlays.add_members = Some(modal);
        self.handle_action(Action::LoadUserDirectory {
            team_id,
            term: String::new(),
            request_id,
        });
    }

    pub(super) fn close_add_members(&mut self) {
        self.overlays.add_members = None;
        self.cancel_task(TaskKind::AddMembers);
        self.cancel_task(TaskKind::UserDirectory);
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
    }

    fn poll_add_members_search(&mut self, ctx: &egui::Context) {
        let selected_team = self.state.selected_team.clone();
        let request = {
            let Some(modal) = self.overlays.add_members.as_mut() else {
                return;
            };
            poll_directory_search(ctx, &mut modal.picker.search, selected_team)
        };
        let Some((team_id, term)) = request else {
            return;
        };
        self.requests.directory = self.requests.directory.wrapping_add(1);
        let request_id = self.requests.directory;
        if let Some(modal) = self.overlays.add_members.as_mut() {
            modal.picker.search.generation = request_id;
        }
        self.handle_action(Action::LoadUserDirectory {
            team_id,
            term,
            request_id,
        });
    }

    pub(super) fn show_add_members_modal(&mut self, ctx: &egui::Context) {
        if self.overlays.add_members.is_none() {
            return;
        }
        let channel_mismatch = self.overlays.add_members.as_ref().is_some_and(|modal| {
            self.state.selected_channel.as_deref() != Some(modal.channel_id.as_str())
        });
        if channel_mismatch {
            self.close_add_members();
            return;
        }
        self.poll_add_members_search(ctx);
        let escape =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let enter =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let Some(mut modal) = self.overlays.add_members.take() else {
            return;
        };
        let mut member_ids = self
            .state
            .members
            .members
            .iter()
            .map(|member| member.id.clone())
            .collect::<HashSet<_>>();
        if let Some(user_id) = self.state.current_user_id() {
            member_ids.insert(user_id.to_owned());
        }
        let load_images = self.image_viewer.is_none();
        let mut images = std::mem::take(&mut self.images);
        let mut presence = std::mem::take(&mut self.state.presence);
        let action = add_members_modal(
            ctx,
            &mut modal,
            &member_ids,
            &mut images,
            &mut presence,
            load_images,
            UserPickerKeys { escape, enter },
        );
        self.images = images;
        self.state.presence = presence;
        match action {
            None => self.overlays.add_members = Some(modal),
            Some(AddMembersAction::Close) => {
                if modal.submitting {
                    self.overlays.add_members = Some(modal);
                } else {
                    self.close_add_members();
                }
            }
            Some(AddMembersAction::Submit(users)) => self.submit_add_members(modal, users),
        }
    }

    fn submit_add_members(&mut self, mut modal: AddMembersModal, users: Vec<MentionUser>) {
        if modal.submitting || users.is_empty() {
            self.overlays.add_members = Some(modal);
            return;
        }
        let Some(api) = self.state.api.clone() else {
            self.overlays.add_members = Some(modal);
            return;
        };
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
        let request_id = self.requests.add_members;
        modal.submitting = true;
        modal.request_id = Some(request_id);
        modal.submit_error = None;
        let channel_id = modal.channel_id.clone();
        let user_ids = users.iter().map(|user| user.id.clone()).collect::<Vec<_>>();
        self.overlays.add_members = Some(modal);
        let events = self.sender();
        self.spawn_task(TaskKind::AddMembers, async move {
            let result = api.add_channel_members(&channel_id, &user_ids).await;
            events.send_app(AppEvent::MembersAdded {
                request_id,
                channel_id,
                users,
                result,
            });
        });
    }

    pub(super) fn complete_add_members(
        &mut self,
        request_id: u64,
        channel_id: String,
        users: Vec<MentionUser>,
        result: Result<(), ApiError>,
    ) {
        if request_id != self.requests.add_members {
            return;
        }
        let modal_matches = self.overlays.add_members.as_ref().is_some_and(|modal| {
            modal.channel_id == channel_id && modal.request_id == Some(request_id)
        });
        match result {
            Ok(()) => {
                self.overlays.add_members = None;
                self.requests.add_members = self.requests.add_members.wrapping_add(1);
                let count = users.len();
                let message = if count == 1 {
                    "Added 1 member to channel".to_owned()
                } else {
                    format!("Added {count} members to channel")
                };
                self.state.set_status(message);
                self.state.apply_added_members(&channel_id, users);
                if self.state.members.open
                    && self.state.members.channel_id.as_deref() == Some(channel_id.as_str())
                {
                    self.load_members(channel_id);
                }
            }
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
            }
            Err(error) => {
                if modal_matches && let Some(modal) = self.overlays.add_members.as_mut() {
                    modal.submitting = false;
                    modal.request_id = None;
                    modal.submit_error = Some(error.to_string());
                }
                self.events.ctx.request_repaint();
            }
        }
    }

    pub(super) fn recover_add_members_after_event_overflow(&mut self) {
        let mut cancel_task = false;
        if let Some(modal) = self.overlays.add_members.as_mut() {
            if modal.picker.search.loading {
                modal.picker.search.loading = false;
                modal.picker.search.pending_search = None;
                modal.picker.search.error =
                    Some("The people search result was lost; try again".to_owned());
            }
            if modal.submitting {
                modal.submitting = false;
                modal.request_id = None;
                modal.submit_error = Some("The add members result was lost; try again".to_owned());
                self.requests.add_members = self.requests.add_members.wrapping_add(1);
                cancel_task = true;
            }
        }
        if cancel_task {
            self.cancel_task(TaskKind::AddMembers);
        }
    }
}

fn add_members_modal(
    ctx: &egui::Context,
    modal: &mut AddMembersModal,
    member_ids: &HashSet<String>,
    images: &mut ImageCache,
    presence: &mut PresenceState,
    load_images: bool,
    keys: UserPickerKeys,
) -> Option<AddMembersAction> {
    let config = UserPickerConfig {
        modal_id: "add-members-modal",
        list_id: "add-members-people",
        title: "Add members",
        description: "Search for teammates by username or name.",
        search_hint: "Search by username or name",
        min_width: 300.0,
        max_width: 520.0,
        submit_label: "Add",
        pending_label: "Adding…",
        multi: true,
        pending: modal.submitting,
        close_on_backdrop: true,
        disabled_label: Some("Already in channel"),
    };
    match show_user_picker(
        ctx,
        &mut modal.picker,
        UserPickerRender {
            images,
            presence,
            load_images,
        },
        Some(member_ids),
        &mut modal.submit_error,
        keys,
        &config,
    ) {
        Some(UserPickerAction::Submit) => {
            Some(AddMembersAction::Submit(modal.picker.selected.clone()))
        }
        Some(UserPickerAction::Close) => Some(AddMembersAction::Close),
        None => None,
    }
}

#[cfg(test)]
#[path = "../tests/app/add_members.rs"]
mod tests;
