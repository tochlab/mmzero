use crate::markdown::block_disallowed_open_urls;
use crate::mattermost::{ApiError, MessagePermalink, Post};

use super::App;
use super::events::{AppEvent, TaskKind};

#[derive(Debug, Clone)]
pub(super) struct PendingPermalink {
    login_generation: u64,
    team_id: String,
    channel_id: String,
    post_id: String,
    root_id: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct PendingThreadFocus {
    pub(super) root_id: String,
    post_id: String,
    pages_remaining: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThreadFocusStep {
    Wait,
    Focus,
    LoadOlder,
    GiveUp,
}

impl PendingThreadFocus {
    fn step(
        &mut self,
        loading: bool,
        target_present: bool,
        loaded: bool,
        older_available: bool,
    ) -> ThreadFocusStep {
        if loading {
            return ThreadFocusStep::Wait;
        }
        if target_present {
            return ThreadFocusStep::Focus;
        }
        if !loaded {
            return ThreadFocusStep::Wait;
        }
        if self.pages_remaining == 0 || !older_available {
            return ThreadFocusStep::GiveUp;
        }
        self.pages_remaining -= 1;
        ThreadFocusStep::LoadOlder
    }
}

const MAX_THREAD_FOCUS_PAGES: usize = 40;

impl App {
    pub(super) fn copy_message_permalink(&mut self, post_id: String) {
        let link = {
            let Some(api) = self.state.api.as_ref() else {
                return;
            };
            let site_base = api.site_base();
            let team_id = self.active_tab_team_id();
            let team_name = team_id
                .as_deref()
                .and_then(|team_id| self.state.teams.iter().find(|team| team.id == team_id))
                .map(|team| team.name.as_str());
            crate::mattermost::build_message_permalink(&site_base, team_name, &post_id)
        };
        match link {
            Some(link) => {
                self.events.ctx.copy_text(link);
                self.events.ctx.request_repaint();
                self.state.set_status("Message link copied to clipboard");
            }
            None => self
                .state
                .set_error_status("Could not create a link to this message"),
        }
    }

    pub(super) fn handle_message_links(&mut self, ctx: &egui::Context) {
        if let Some(base) = self.state.api.as_ref().map(|api| api.site_base()) {
            let targets =
                ctx.output_mut(|output| take_message_permalinks(&mut output.commands, &base));
            for target in targets {
                self.start_permalink(target);
            }
        }
        block_disallowed_open_urls(ctx);
    }

    fn start_permalink(&mut self, target: MessagePermalink) {
        self.requests.permalink = self.requests.permalink.wrapping_add(1);
        let request_id = self.requests.permalink;
        self.cancel_task(TaskKind::Permalink);
        self.cancel_unread_window(false);
        self.pending_permalink = None;
        self.pending_thread_focus = None;
        let in_thread_tab = self.active_tab_is_thread();
        if !in_thread_tab
            && let Some(channel_id) = self.state.selected_channel.clone()
            && self
                .state
                .posts
                .posts
                .iter()
                .any(|post| post.id == target.post_id)
        {
            if self.state.thread.selected_thread.is_some() {
                self.close_thread_view();
            }
            self.state.focus_loaded_post(&channel_id, &target.post_id);
            self.focus_composer = false;
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        self.state.set_status("Opening message link…");
        let events = self.sender();
        self.spawn_task(TaskKind::Permalink, async move {
            let result = api.post(&target.post_id).await;
            events.send_app(AppEvent::PermalinkResolved {
                request_id,
                target,
                result,
            });
        });
    }

    pub(super) fn complete_permalink(
        &mut self,
        request_id: u64,
        target: MessagePermalink,
        result: Result<Post, ApiError>,
    ) {
        if request_id != self.requests.permalink {
            return;
        }
        match result {
            Ok(post) => self.open_resolved_permalink(target, post),
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
            }
            Err(error) => self
                .state
                .set_error_status(format!("Could not open the message link: {error}")),
        }
    }

    fn open_resolved_permalink(&mut self, target: MessagePermalink, post: Post) {
        let channel_id = post.channel_id.to_string();
        let root_id = (!post.root_id.is_empty()).then(|| post.root_id.to_string());
        let team_id = match target.team_name.as_deref() {
            Some(name) => self
                .state
                .teams
                .iter()
                .find(|team| team.name.eq_ignore_ascii_case(name))
                .map(|team| team.id.clone()),
            None => None,
        };
        if target.team_name.is_some() && team_id.is_none() {
            self.state
                .set_error_status("The message link points to a team you are not a member of");
            return;
        }
        let current_team = self.state.selected_team.clone();
        if let Some(team_id) = team_id.as_deref()
            && current_team.as_deref() != Some(team_id)
        {
            self.pending_permalink = Some(PendingPermalink {
                login_generation: self.state.login_generation,
                team_id: team_id.to_owned(),
                channel_id,
                post_id: target.post_id,
                root_id,
            });
            self.load_channels(team_id.to_owned());
            return;
        }
        if !self.state.is_known_channel(&channel_id) {
            let Some(team_id) = team_id.or(current_team) else {
                self.state
                    .set_error_status("The linked channel is not available");
                return;
            };
            self.pending_permalink = Some(PendingPermalink {
                login_generation: self.state.login_generation,
                team_id: team_id.clone(),
                channel_id,
                post_id: target.post_id,
                root_id,
            });
            if !self.state.channels_loading() {
                self.load_channels(team_id);
            }
            return;
        }
        self.open_channel_post(channel_id, target.post_id, root_id);
    }

    pub(super) fn run_pending_permalink(&mut self) {
        let Some(pending) = self.pending_permalink.take() else {
            return;
        };
        if pending.login_generation != self.state.login_generation {
            return;
        }
        if self.state.selected_team.as_deref() != Some(pending.team_id.as_str()) {
            if self.state.channels_loading() {
                self.pending_permalink = Some(pending);
            }
            return;
        }
        if self.state.channels_loading() || !self.state.is_known_channel(&pending.channel_id) {
            self.pending_permalink = Some(pending);
            return;
        }
        self.open_channel_post(pending.channel_id, pending.post_id, pending.root_id);
    }

    pub(super) fn open_pending_permalink_after_load(&mut self) {
        let Some(pending) = self.pending_permalink.take() else {
            return;
        };
        if pending.login_generation != self.state.login_generation
            || self.state.selected_team.as_deref() != Some(pending.team_id.as_str())
        {
            return;
        }
        if !self.state.is_known_channel(&pending.channel_id) {
            self.state
                .set_error_status("The linked channel is not available in the current team");
            return;
        }
        self.open_channel_post(pending.channel_id, pending.post_id, pending.root_id);
    }

    pub(super) fn focus_thread_reply(&mut self, root_id: String, post_id: String) {
        if self.settings.tabs_mode {
            let Some(channel_id) = self
                .state
                .thread
                .thread_channel_id
                .clone()
                .or_else(|| self.state.selected_channel.clone())
            else {
                return;
            };
            self.open_thread_tab(channel_id, root_id, None, Some(post_id));
            return;
        }
        self.schedule_thread_focus(root_id.clone(), post_id);
        self.load_thread(root_id);
    }

    pub(super) fn schedule_thread_focus(&mut self, root_id: String, post_id: String) {
        self.pending_thread_focus = Some(PendingThreadFocus {
            root_id,
            post_id,
            pages_remaining: MAX_THREAD_FOCUS_PAGES,
        });
    }

    fn open_channel_post(&mut self, channel_id: String, post_id: String, root_id: Option<String>) {
        if self.settings.tabs_mode {
            match root_id {
                Some(root_id) => {
                    self.open_thread_tab(channel_id, root_id, None, Some(post_id));
                }
                None => {
                    self.open_channel_at_post(channel_id, post_id);
                }
            }
            self.focus_composer = false;
            return;
        }
        let channel_changed = self.state.selected_channel.as_deref() != Some(channel_id.as_str());
        if channel_changed {
            self.preserve_hidden_tab_before_classic_navigation();
            self.load_posts(channel_id.clone());
        } else {
            self.preserve_active_tab_in_place();
        }
        self.cancel_unread_window(false);
        match root_id {
            Some(root_id) => self.focus_thread_reply(root_id, post_id),
            None => {
                if !channel_changed {
                    self.close_thread_view();
                }
                self.pending_thread_focus = None;
                self.jump_to_post(channel_id, post_id);
            }
        }
        self.focus_composer = false;
    }

    pub(super) fn run_pending_thread_focus(&mut self) {
        let Some(mut pending) = self.pending_thread_focus.take() else {
            return;
        };
        if self.state.thread.selected_thread.as_deref() != Some(pending.root_id.as_str()) {
            return;
        }
        self.state.thread.thread_open_at_unread = false;
        let target_present = self
            .state
            .thread
            .thread_posts
            .iter()
            .any(|post| post.id == pending.post_id);
        match pending.step(
            self.state.thread_loading(),
            target_present,
            self.state.thread.thread_loaded,
            self.state.older_thread_available(),
        ) {
            ThreadFocusStep::Wait => self.pending_thread_focus = Some(pending),
            ThreadFocusStep::Focus => {
                self.state.thread.thread_viewing_latest = false;
                self.state.thread.thread_jump_to_latest = false;
                self.state.thread.thread_scroll_anchor_post_id = Some(pending.post_id.clone());
                self.state.thread.thread_focus_post_id = Some(pending.post_id);
            }
            ThreadFocusStep::LoadOlder => {
                self.pending_thread_focus = Some(pending);
                self.load_older_thread();
            }
            ThreadFocusStep::GiveUp => {
                self.state
                    .set_error_status("The linked reply is outside the loaded thread history");
            }
        }
    }
}

fn take_message_permalinks(
    commands: &mut Vec<egui::OutputCommand>,
    site_base: &url::Url,
) -> Vec<MessagePermalink> {
    let mut targets = Vec::new();
    commands.retain(|command| {
        if let egui::OutputCommand::OpenUrl(open) = command
            && let Some(target) = crate::mattermost::parse_message_permalink(&open.url, site_base)
        {
            targets.push(target);
            return false;
        }
        true
    });
    targets
}

#[cfg(test)]
#[path = "../tests/app/permalinks.rs"]
mod tests;
