use std::time::Instant;

use crate::mattermost::{ApiError, CustomStatus, OwnStatus, PresenceStatus};
use crate::status::{StatusChoice, format_until};

use super::App;
use super::events::{AppEvent, TaskKind};

impl App {
    pub(super) fn load_own_status(&mut self) {
        if self.state.api.is_none() || self.state.own_status.updating {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        self.requests.own_status = self.requests.own_status.wrapping_add(1);
        let request_id = self.requests.own_status;
        self.state.own_status.loading = true;
        let events = self.sender();
        self.spawn_task(TaskKind::OwnStatusLoad, async move {
            let result = api.own_status().await;
            events.send_app(AppEvent::OwnStatusLoaded { request_id, result });
        });
    }

    pub(super) fn complete_own_status_load(
        &mut self,
        request_id: u64,
        result: Result<OwnStatus, ApiError>,
    ) {
        if request_id != self.requests.own_status {
            return;
        }
        self.state.own_status.loading = false;
        match result {
            Ok(status) => {
                let user_id = self.state.current_user_id().unwrap_or_default().to_owned();
                if !user_id.is_empty() {
                    self.state
                        .presence
                        .apply_status(&user_id, status.presence, Instant::now());
                    self.state.custom_statuses.apply_status(
                        &user_id,
                        status.custom_status.clone(),
                        Instant::now(),
                    );
                }
                if let Some(modal) = self.overlays.custom_status.as_mut() {
                    modal.sync_from_loaded(status.custom_status.as_ref());
                }
                self.state.own_status.apply_loaded(status);
            }
            Err(error) if error.is_unauthorized() => {
                let actions = self.state.expire_session();
                self.handle_actions(actions);
            }
            Err(error) => {
                self.state
                    .set_error_status(format!("Could not load status: {error}"));
            }
        }
    }

    pub(super) fn begin_status_update(&mut self) -> Option<u64> {
        if self.state.api.is_none() || self.state.own_status.updating {
            return None;
        }
        self.cancel_task(TaskKind::OwnStatusLoad);
        self.requests.own_status = self.requests.own_status.wrapping_add(1);
        self.state.own_status.loading = false;
        self.state.own_status.updating = true;
        self.requests.status_update = self.requests.status_update.wrapping_add(1);
        Some(self.requests.status_update)
    }

    pub(super) fn apply_status_choice(&mut self, choice: StatusChoice) {
        let Some(request_id) = self.begin_status_update() else {
            return;
        };
        let Some(api) = self.state.api.clone() else {
            self.state.own_status.updating = false;
            return;
        };
        let now = chrono::Utc::now().timestamp();
        let dnd_end_time = choice.dnd_end_time(now);
        self.state.set_status("Updating status…");
        let events = self.sender();
        self.spawn_task(TaskKind::OwnStatusUpdate, async move {
            let result = api.set_own_status(choice.api_status(), dnd_end_time).await;
            events.send_app(AppEvent::PresenceUpdated {
                request_id,
                choice,
                result,
            });
        });
    }

    pub(super) fn complete_presence_update(
        &mut self,
        request_id: u64,
        choice: StatusChoice,
        result: Result<(PresenceStatus, i64), ApiError>,
    ) {
        if request_id != self.requests.status_update {
            return;
        }
        self.state.own_status.updating = false;
        match result {
            Ok((presence, dnd_end_time)) => {
                let user_id = self.state.current_user_id().unwrap_or_default().to_owned();
                if !user_id.is_empty() {
                    self.state
                        .presence
                        .apply_status(&user_id, presence, Instant::now());
                }
                self.state.own_status.apply_presence(presence, dnd_end_time);
                let message = if presence == PresenceStatus::Dnd && dnd_end_time > 0 {
                    format!("Do Not Disturb set ({})", format_until(dnd_end_time))
                } else {
                    choice.success_message().to_owned()
                };
                self.state.set_status(message);
            }
            Err(error) if error.is_unauthorized() => {
                let actions = self.state.expire_session();
                self.handle_actions(actions);
            }
            Err(error) => {
                self.state
                    .set_error_status(format!("Could not update status: {error}"));
            }
        }
    }

    pub(super) fn complete_custom_status_update(
        &mut self,
        request_id: u64,
        custom_status: Option<CustomStatus>,
        result: Result<(), ApiError>,
    ) {
        if request_id != self.requests.status_update {
            return;
        }
        self.state.own_status.updating = false;
        match result {
            Ok(()) => {
                let user_id = self.state.current_user_id().unwrap_or_default().to_owned();
                if !user_id.is_empty() {
                    self.state.custom_statuses.apply_status(
                        &user_id,
                        custom_status.clone(),
                        Instant::now(),
                    );
                }
                self.state
                    .own_status
                    .apply_custom_status(custom_status.clone());
                self.overlays.custom_status = None;
                self.state.set_status(if custom_status.is_some() {
                    "Custom status updated"
                } else {
                    "Custom status cleared"
                });
            }
            Err(error) if error.is_unauthorized() => {
                self.overlays.custom_status = None;
                let actions = self.state.expire_session();
                self.handle_actions(actions);
            }
            Err(error) => {
                let message = format!("Could not update custom status: {error}");
                if let Some(modal) = self.overlays.custom_status.as_mut() {
                    modal.set_error(message);
                } else {
                    self.state.set_error_status(message);
                }
            }
        }
    }
}
