use std::collections::HashMap;
use std::time::Duration;

use crate::mattermost::{ApiClient, ApiError, Post, Reaction, THREADS_PAGE_SIZE, UserThread};
use crate::state::{LoginData, OperationKind, PostWindow, UiEvent, UnreadScrollTarget};

use crate::ui;

use super::App;
use super::chat;
use super::events::{
    AppEvent, JUMP_POST_TASK_KINDS, POST_VIEW_HISTORY_TASK_KINDS, POST_VIEW_SIDE_PANEL_TASK_KINDS,
    POST_VIEW_TASK_KINDS, TaskKind,
};

const THREADS_REFRESH_DEBOUNCE: Duration = Duration::from_millis(750);

const EXIT_LOGOUT_TIMEOUT: Duration = Duration::from_secs(2);

const MENTION_RETRY_COOLDOWN: Duration = Duration::from_secs(5);

const RECENT_EMOJI_SAVE_DELAY: Duration = Duration::from_millis(1500);

const UNREAD_WINDOW_BEFORE: usize = 60;

const MAX_THREAD_UNREAD_PAGES: usize = 20;

pub(super) const RECENT_EMOJI_RETRY_DELAY: Duration = Duration::from_secs(10);

enum LoginOutcome {
    Result(Box<Result<LoginData, ApiError>>),
    Certificate(Box<crate::certificates::UntrustedCertificate>),
}

fn login_failure(client: &ApiClient, error: ApiError) -> LoginOutcome {
    match client.take_untrusted_certificate() {
        Some(certificate) => LoginOutcome::Certificate(Box::new(certificate)),
        None => LoginOutcome::Result(Box::new(Err(error))),
    }
}

impl App {
    pub(super) fn prepare_mention_channel(&mut self, channel_id: Option<&str>) {
        if self.mention_channel.as_deref() == channel_id {
            return;
        }
        self.mention_channel = channel_id.map(str::to_owned);
        self.mention_users = None;
        self.mention_error = None;
        self.mention_error_at = None;
        self.mention_loading = false;
        self.requests.mention = self.requests.mention.wrapping_add(1);
        self.cancel_task(TaskKind::Mentions);
        self.mention_input = crate::ui::MentionInputState::default();
    }

    pub(super) fn load_mention_users(&mut self, channel_id: String) {
        if self.mention_users.is_some() || self.mention_loading {
            return;
        }

        if self.mention_error.is_some()
            && self
                .mention_error_at
                .is_some_and(|at| at.elapsed() < MENTION_RETRY_COOLDOWN)
        {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let peer_id = self.direct_peer_id(&channel_id);
        self.requests.mention = self.requests.mention.wrapping_add(1);
        let generation = self.requests.mention;
        self.mention_loading = true;
        self.mention_error = None;
        self.mention_error_at = None;
        self.events.ctx.request_repaint();
        let events = self.sender();
        self.spawn_task(TaskKind::Mentions, async move {
            let result = api.mention_users(&channel_id, peer_id.as_deref()).await;
            events.send_app(AppEvent::MentionUsersLoaded { generation, result });
        });
    }

    fn direct_peer_id(&self, channel_id: &str) -> Option<String> {
        self.state
            .direct_channels
            .iter()
            .find(|channel| channel.id == channel_id && channel.channel_type == "D")
            .and_then(|channel| {
                self.state
                    .current_user_id()
                    .and_then(|id| channel.peer_id(id))
            })
            .map(str::to_owned)
    }

    pub(super) fn load_user_profile(&mut self, user_id: String) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        if !self.profiles.begin_load(&user_id) {
            return;
        }
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::Profile, async move {
            let result = api.user_profile(&user_id).await.map(Box::new);
            events.send_app(AppEvent::UserProfileLoaded { user_id, result });
        });
    }

    pub(super) fn request_visible_custom_statuses(&mut self) {
        let Some(api) = self.state.api.clone() else {
            self.state.custom_statuses.discard_visible();
            return;
        };
        let Some((request_id, user_ids)) = self
            .state
            .custom_statuses
            .take_request(std::time::Instant::now())
        else {
            return;
        };
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::CustomStatuses, async move {
            let result = api.user_custom_statuses(&user_ids).await;
            events.send(UiEvent::UserCustomStatusesLoaded { request_id, result });
        });
    }

    pub(super) fn request_visible_presence(&mut self) {
        let Some(api) = self.state.api.clone() else {
            self.state.presence.discard_visible();
            return;
        };
        let Some((request_id, user_ids)) =
            self.state.presence.take_request(std::time::Instant::now())
        else {
            return;
        };
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::Presence, async move {
            let result = api.user_statuses(&user_ids).await;
            events.send(UiEvent::UserStatusesLoaded { request_id, result });
        });
    }

    pub(super) fn request_visible_reactor_names(&mut self) {
        let Some(api) = self.state.api.clone() else {
            self.state.reactor_names.discard_visible();
            return;
        };
        let Some((request_id, user_ids)) = self
            .state
            .reactor_names
            .take_request(std::time::Instant::now())
        else {
            return;
        };
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::ReactorNames, async move {
            let result = api.user_display_names(&user_ids).await.map(|users| {
                users
                    .into_iter()
                    .map(|(user_id, name)| (user_id, Some(name)))
                    .collect::<Vec<_>>()
            });
            events.send(UiEvent::ReactorNamesLoaded { request_id, result });
        });
    }

    pub(super) fn login(&mut self) {
        let url = self.state.server_url.clone();
        let username = self.state.username.clone();
        let trusted_certificates = self.settings.trusted_certificates.clone();

        let password = self.state.password.clone();
        self.overlays.untrusted_certificate = None;
        self.cancel_task(TaskKind::Login);
        let generation = self.state.begin_login();
        let events = self.sender();
        self.spawn_task(TaskKind::Login, async move {
            let outcome = async {
                let mut client =
                    match ApiClient::new_with_trusted_certificates(&url, &trusted_certificates) {
                        Ok(client) => client,
                        Err(error) => return LoginOutcome::Result(Box::new(Err(error))),
                    };
                if let Err(error) = client.login(&username, password.as_str()).await {
                    return login_failure(&client, error);
                }
                events.send_app(AppEvent::CredentialsAccepted);
                let teams = match client.teams().await {
                    Ok(teams) => teams,
                    Err(error) => return login_failure(&client, error),
                };
                let direct_channels = match client.direct_channels().await {
                    Ok(channels) => channels,
                    Err(error) => return login_failure(&client, error),
                };
                LoginOutcome::Result(Box::new(Ok(LoginData {
                    api: client,
                    teams,
                    direct_channels,
                })))
            }
            .await;
            match outcome {
                LoginOutcome::Result(result) => {
                    events.send(UiEvent::LoggedIn {
                        generation,
                        result: *result,
                    });
                }
                LoginOutcome::Certificate(certificate) => {
                    events.send_app(AppEvent::UntrustedCertificate(*certificate));
                }
            }
        });
    }

    pub(super) fn load_channels(&mut self, team_id: String) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        if self.settings.tabs_mode {
            self.switch_team_for_tabs(team_id);
            return;
        }
        self.preserve_hidden_tab_before_classic_navigation();
        self.close_create_chat();
        self.close_add_members();
        self.overlays.navigation_menu = None;
        self.overlays.conversation_menu = None;
        self.cancel_team_tasks();
        self.prepare_mention_channel(None);

        self.images.cancel_queued();
        self.cancel_edit_post();
        self.cancel_delete_post();
        self.clear_attachments();
        let generation = self.state.prepare_load_channels(team_id.clone());
        self.spawn_channels_load(api, team_id, generation);
    }

    pub(super) fn spawn_channels_load(&mut self, api: ApiClient, team_id: String, generation: u64) {
        self.state.preferred_team_id = team_id.clone();
        self.settings.team_id = team_id.clone();
        let events = self.sender();
        self.spawn_task(TaskKind::Channels, async move {
            let result = api.channels(&team_id).await;
            events.send(UiEvent::ChannelsLoaded { generation, result });
        });
        self.load_favorites();
    }

    pub(super) fn set_channel_favorite(&mut self, channel_id: String, favorite: bool) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        if !self.state.begin_channel_favorite(&channel_id) {
            return;
        }
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::FavoriteToggle, async move {
            let result = api.set_channel_favorite(&channel_id, favorite).await;
            events.send(UiEvent::ChannelFavoriteUpdated {
                channel_id,
                favorite,
                result,
            });
        });
    }

    pub(super) fn load_favorites(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(team_id) = self.state.selected_team.clone() else {
            return;
        };
        let generation = self.state.begin_favorites_load();
        let events = self.sender();
        self.spawn_task(TaskKind::Favorites, async move {
            let result = api.favorite_channel_ids(&team_id).await;
            events.send(UiEvent::FavoritesLoaded {
                generation,
                team_id,
                result,
            });
        });
    }

    pub(super) fn load_posts(&mut self, channel_id: String) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        self.cancel_edit_post();
        self.cancel_delete_post();
        self.requests.unread_window = self.requests.unread_window.wrapping_add(1);
        for kind in POST_VIEW_TASK_KINDS {
            self.cancel_task(kind);
        }
        self.requests.permalink = self.requests.permalink.wrapping_add(1);
        let channel_changed = self.state.selected_channel.as_deref() != Some(channel_id.as_str());
        if channel_changed {
            self.cancel_task(TaskKind::Members);
            self.focus_composer = true;
        }

        self.images.cancel_queued();
        let generation = self.state.prepare_load_posts(channel_id.clone());
        self.load_pinned(channel_id.clone());
        if channel_changed && self.state.members.open {
            self.load_members(channel_id.clone());
        }
        let events = self.sender();
        self.spawn_task(TaskKind::Posts, async move {
            let result = api.posts(&channel_id).await;
            events.send(UiEvent::PostsLoaded { generation, result });
        });
    }

    pub(super) fn load_latest_posts(&mut self, channel_id: String) {
        self.load_posts(channel_id);
        self.cancel_unread_window(true);
    }

    pub(super) fn cancel_unread_window(&mut self, jump_to_latest: bool) {
        self.requests.unread_window = self.requests.unread_window.wrapping_add(1);
        self.cancel_task(TaskKind::UnreadWindow);
        self.state.cancel_unread_window(jump_to_latest);
    }

    pub(super) fn run_pending_unread_scroll(&mut self) {
        self.resolve_channel_unread_scroll();
        self.resolve_thread_unread_scroll();
    }

    pub(super) fn unread_marker(&self, channel_id: &str) -> i64 {
        let snapshot = self
            .state
            .unread_for(channel_id)
            .map(|unread| unread.last_viewed_at)
            .unwrap_or(0);
        self.read_markers
            .get(channel_id)
            .copied()
            .unwrap_or(0)
            .max(snapshot)
    }

    fn resolve_channel_unread_scroll(&mut self) {
        if !self.state.posts.open_at_unread
            || self.state.posts.unread_window_loading
            || self.state.posts_loading()
            || self.state.thread.selected_thread.is_some()
        {
            return;
        }
        let Some(channel_id) = self.state.selected_channel.clone() else {
            self.state.clear_posts_open_at_unread();
            return;
        };
        let Some(unread) = self.state.unread_for(&channel_id) else {
            self.state.clear_posts_open_at_unread();
            return;
        };
        if !unread.is_unread() {
            self.state.clear_posts_open_at_unread();
            return;
        }
        let marker = self.unread_marker(&channel_id);
        match self
            .state
            .channel_unread_target(marker, self.settings.hide_join_leave)
        {
            UnreadScrollTarget::Post(post_id) => self.state.open_posts_at_unread(post_id),
            UnreadScrollTarget::OlderHistory => self.start_unread_window(channel_id, marker),
            UnreadScrollTarget::None => self.state.clear_posts_open_at_unread(),
        }
    }

    fn start_unread_window(&mut self, channel_id: String, marker: i64) {
        let Some(api) = self.state.api.clone() else {
            self.state.clear_posts_open_at_unread();
            return;
        };
        self.requests.unread_window = self.requests.unread_window.wrapping_add(1);
        let request_id = self.requests.unread_window;
        self.cancel_task(TaskKind::UnreadWindow);
        self.cancel_task(TaskKind::RefreshPosts);
        self.state.begin_unread_window();
        let before = if marker > 0 { UNREAD_WINDOW_BEFORE } else { 0 };
        let events = self.sender();
        self.spawn_task(TaskKind::UnreadWindow, async move {
            let result = api.unread_posts(&channel_id, before).await;
            events.send_app(AppEvent::UnreadWindowLoaded {
                request_id,
                channel_id,
                result,
            });
        });
    }

    pub(super) fn complete_unread_window(
        &mut self,
        request_id: u64,
        channel_id: String,
        result: Result<Vec<Post>, ApiError>,
    ) {
        if request_id != self.requests.unread_window {
            return;
        }
        if self.state.selected_channel.as_deref() != Some(channel_id.as_str()) {
            if self.state.posts.unread_window_loading {
                self.state.cancel_unread_window(false);
            }
            return;
        }
        if !self.state.posts.open_at_unread {
            self.state.cancel_unread_window(false);
            return;
        }
        match result {
            Ok(posts) if posts.is_empty() => {
                self.state.cancel_unread_window(true);
            }
            Ok(posts) => {
                let marker = self.unread_marker(&channel_id);
                self.state
                    .apply_unread_window(posts, marker, self.settings.hide_join_leave);
            }
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
            }
            Err(error) => {
                self.state.cancel_unread_window(true);
                self.state
                    .set_error_status(format!("Could not open the first unread message: {error}"));
            }
        }
    }

    fn resolve_thread_unread_scroll(&mut self) {
        if !self.state.thread.thread_open_at_unread || self.state.thread_loading() {
            return;
        }
        if self.pending_thread_focus.as_ref().is_some_and(|pending| {
            self.state.thread.selected_thread.as_deref() == Some(pending.root_id.as_str())
        }) {
            self.state.thread.thread_open_at_unread = false;
            return;
        }
        if self.state.thread.selected_thread.is_none() || !self.state.thread.thread_loaded {
            return;
        }
        let marker = self.state.thread.thread_last_viewed_at;
        match self
            .state
            .thread_unread_target(marker, self.settings.hide_join_leave)
        {
            UnreadScrollTarget::Post(post_id) => self.state.open_thread_at_unread(post_id),
            UnreadScrollTarget::OlderHistory => {
                if self.state.thread.thread_unread_pages >= MAX_THREAD_UNREAD_PAGES
                    || !self.state.older_thread_available()
                {
                    self.finish_thread_unread_scroll(marker);
                } else {
                    self.state.thread.thread_unread_pages += 1;
                    self.load_older_thread();
                }
            }
            UnreadScrollTarget::None => self.state.thread.thread_open_at_unread = false,
        }
    }

    fn finish_thread_unread_scroll(&mut self, marker: i64) {
        let hide_join_leave = self.settings.hide_join_leave;
        let target = self
            .state
            .thread
            .thread_posts
            .iter()
            .find(|post| {
                post.create_at > marker && !(hide_join_leave && post.is_membership_system_post())
            })
            .map(|post| post.id.to_string());
        match target {
            Some(post_id) => self.state.open_thread_at_unread(post_id),
            None => self.state.thread.thread_open_at_unread = false,
        }
    }

    pub(super) fn refresh_posts(&mut self, channel_id: String) {
        if self.state.selected_channel.as_deref() != Some(channel_id.as_str())
            || !self.state.posts.latest_loaded
            || self.active_tab_is_thread()
            || (self.state.thread.selected_thread.is_some() && self.state.posts.posts.is_empty())
        {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let (generation, refresh_generation) = self.state.begin_refresh_posts();
        let events = self.sender();
        self.spawn_task(TaskKind::RefreshPosts, async move {
            let result = api.posts(&channel_id).await;
            events.send(UiEvent::PostsRefreshed {
                data_generation: generation,
                refresh_generation,
                result,
            });
        });
    }

    pub(super) fn load_thread(&mut self, root_id: String) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let newly_opened = self.state.thread.selected_thread.as_deref() != Some(root_id.as_str());
        let refresh = !newly_opened && self.state.thread.thread_loaded;
        if refresh {
            self.state.thread.thread_refresh_pending = true;
            self.state.thread.thread_refresh = true;
        } else {
            self.cancel_edit_post();
            self.cancel_delete_post();
        }
        self.cancel_task(TaskKind::Thread);
        if newly_opened {
            self.focus_composer = true;
        }
        self.images.cancel_queued();
        let generation = self.state.prepare_load_thread(root_id.clone());
        let needs_root =
            self.state.thread.thread_root_post.is_none() || self.state.thread.thread_refresh;
        if newly_opened {
            let thread = self
                .state
                .threads
                .threads
                .iter()
                .find(|thread| thread.id == root_id)
                .map(|thread| (thread.last_viewed_at, thread.is_unread()));
            if let Some((last_viewed_at, unread)) = thread {
                self.state.thread.thread_last_viewed_at = last_viewed_at;
                self.state.thread.thread_open_at_unread = unread;
            }
        }
        let events = self.sender();
        if needs_root {
            let root_events = self.sender();
            let root_api = api.clone();
            let root_id = root_id.clone();
            self.spawn_task(TaskKind::ThreadRoot, async move {
                let result = root_api.post(&root_id).await;
                root_events.send_app(AppEvent::ThreadRootLoaded {
                    generation,
                    root_id,
                    result,
                });
            });
        }
        self.spawn_task(TaskKind::Thread, async move {
            let result = api.thread_posts(&root_id).await;
            events.send(UiEvent::ThreadLoaded {
                generation,
                root_id,
                result,
            });
        });
    }

    pub(super) fn load_older_posts(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };

        if !self.state.older_posts_available() {
            return;
        }
        self.cancel_task(TaskKind::OlderPosts);
        let Some((generation, channel_id, oldest)) = self.state.prepare_older_posts() else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::OlderPosts, async move {
            let result = api.older_posts(&channel_id, &oldest).await;
            events.send(UiEvent::OlderPostsLoaded { generation, result });
        });
    }

    pub(super) fn load_older_thread(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };

        if !self.state.older_thread_available() {
            return;
        }
        let Some((generation, root_id, oldest, oldest_create_at)) =
            self.state.prepare_older_thread()
        else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::Thread, async move {
            let result = api
                .older_thread_posts(&root_id, &oldest, oldest_create_at)
                .await;
            events.send(UiEvent::OlderThreadLoaded {
                generation,
                root_id,
                result,
            });
        });
    }

    pub(super) fn set_thread_following(&mut self, thread_id: String, following: bool) {
        let team_id = self.active_tab_team_id();
        self.set_thread_following_in_team(thread_id, following, team_id);
    }

    pub(super) fn set_thread_following_in_team(
        &mut self,
        thread_id: String,
        following: bool,
        team_id: Option<String>,
    ) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(team_id) = team_id.or_else(|| self.active_tab_team_id()) else {
            return;
        };
        if !self.state.begin_thread_follow(&thread_id, following) {
            return;
        }
        self.state
            .threads
            .pending_follow_teams
            .insert(thread_id.clone(), team_id.clone());
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::ThreadFollow, async move {
            let result = api
                .set_thread_following(&team_id, &thread_id, following)
                .await;
            events.send(UiEvent::ThreadFollowUpdated {
                thread_id,
                following,
                result,
            });
        });
    }

    pub(super) fn set_channel_muted(&mut self, channel_id: String, muted: bool) {
        if !self.state.begin_channel_mute(&channel_id) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            self.state.unread.pending_mute.remove(&channel_id);
            return;
        };
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::Mute, async move {
            let result = api.set_channel_muted(&channel_id, muted).await;
            events.send(UiEvent::ChannelMuteUpdated {
                channel_id,
                muted,
                result,
            });
        });
    }

    pub(super) fn leave_channel(&mut self, channel_id: String) {
        if !self.state.begin_channel_leave(&channel_id) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            self.state.abort_channel_leave(&channel_id);
            return;
        };
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::LeaveChannel, async move {
            let result = api.leave_channel(&channel_id).await;
            events.send(UiEvent::ChannelLeft { channel_id, result });
        });
    }

    pub(super) fn after_channel_left(
        &mut self,
        channel_id: &str,
        was_selected: bool,
        had_open_thread: bool,
    ) {
        self.read_markers.remove(channel_id);
        if self.highlighted_conversation.as_deref() == Some(channel_id) {
            self.highlighted_conversation = None;
        }
        if self
            .edit_post
            .as_ref()
            .is_some_and(|edit| edit.channel_id() == channel_id)
        {
            self.cancel_edit_post();
        }
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.channel_id() == channel_id)
        {
            self.cancel_delete_post();
        }
        self.remove_channel_attachments(channel_id);
        if self.attachment_picker.as_ref().is_some_and(|picker| {
            chat::composer_key_belongs_to_channel(&picker.composer_key, channel_id)
        }) {
            self.attachment_picker = None;
        }
        if self.mention_channel.as_deref() == Some(channel_id) {
            self.prepare_mention_channel(None);
        }
        if was_selected {
            for kind in POST_VIEW_HISTORY_TASK_KINDS
                .into_iter()
                .chain(POST_VIEW_SIDE_PANEL_TASK_KINDS)
            {
                self.cancel_task(kind);
            }
            self.requests.unread_window = self.requests.unread_window.wrapping_add(1);
            self.images.cancel_queued();
            self.close_image_viewer();
            self.heights.clear();
            self.markdown.clear();
            self.history_scroll_offset = None;
            self.thread_scroll_offset = None;
            self.expanded_channel_description = None;
            ui::reset_composer_panel_height(&self.events.ctx);
        }
        if was_selected || had_open_thread {
            self.close_thread_view();
        }
    }

    pub(super) fn toggle_pinned(&mut self, channel_id: String) {
        if self.state.pinned.open
            && self.state.pinned.channel_id.as_deref() == Some(channel_id.as_str())
        {
            self.state.hide_pinned();
            return;
        }
        let known = self.state.pinned.channel_id.as_deref() == Some(channel_id.as_str())
            && (self.state.pinned.loaded || self.state.pinned.loading);
        self.state.hide_members();
        self.state.open_pinned();
        if !known {
            self.load_pinned(channel_id);
        }
    }

    pub(super) fn load_pinned(&mut self, channel_id: String) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(generation) = self.state.begin_pinned_load(&channel_id) else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::Pinned, async move {
            let result = api.pinned_posts(&channel_id).await;
            events.send(UiEvent::PinnedPostsLoaded {
                generation,
                channel_id,
                result,
            });
        });
    }

    pub(super) fn toggle_members(&mut self, channel_id: String) {
        if self.state.is_one_to_one_channel(&channel_id) {
            return;
        }
        if self.state.members.open
            && self.state.members.channel_id.as_deref() == Some(channel_id.as_str())
        {
            self.state.hide_members();
            return;
        }
        let known = self.state.members.channel_id.as_deref() == Some(channel_id.as_str())
            && (self.state.members.loaded || self.state.members.loading);
        self.state.hide_pinned();
        self.state.open_members();
        if !known {
            self.load_members(channel_id);
        }
    }

    pub(super) fn load_members(&mut self, channel_id: String) {
        if self.state.is_one_to_one_channel(&channel_id) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(generation) = self.state.begin_members_load(&channel_id) else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::Members, async move {
            let result = api.mention_users(&channel_id, None).await;
            events.send(UiEvent::MembersLoaded {
                generation,
                channel_id,
                result,
            });
        });
    }

    pub(super) fn set_post_pinned(&mut self, channel_id: String, post_id: String, pinned: bool) {
        if !self.state.begin_post_pin(&post_id) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            self.state.pinned.pending.remove(&post_id);
            return;
        };
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::Pin, async move {
            let result = api.set_post_pinned(&post_id, pinned).await;
            events.send(UiEvent::PostPinUpdated {
                channel_id,
                post_id,
                pinned,
                result,
            });
        });
    }

    pub(super) fn toggle_reaction(&mut self, post_id: String, emoji_name: String, own: bool) {
        if !self.state.begin_reaction_toggle(&post_id, &emoji_name) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            self.state.finish_reaction_toggle(&post_id, &emoji_name);
            return;
        };
        let Some(user_id) = self.state.current_user_id().map(str::to_owned) else {
            self.state.finish_reaction_toggle(&post_id, &emoji_name);
            return;
        };
        let added = !own;
        let reaction = Reaction {
            user_id: user_id.into(),
            post_id: post_id.clone().into(),
            emoji_name: emoji_name.clone(),
            create_at: 0,
        };
        self.state.apply_reaction(&reaction, added);
        self.handle_reaction_across_tabs(&reaction, added);
        let events = self.sender();
        self.spawn_tracked_task(TaskKind::Reaction, async move {
            let result = if added {
                api.add_reaction(&post_id, &emoji_name).await.map(|_| ())
            } else {
                api.remove_reaction(&post_id, &emoji_name).await
            };
            events.send(UiEvent::ReactionToggled {
                post_id,
                emoji_name,
                added,
                result,
            });
        });
    }

    pub(super) fn load_custom_emoji(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(generation) = self.state.custom_emoji.begin_load() else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::CustomEmoji, async move {
            let result = api.custom_emoji_list().await;
            events.send(UiEvent::CustomEmojiLoaded { generation, result });
        });
    }

    pub(super) fn start_custom_emoji_lookups(&mut self) {
        let names = self.state.custom_emoji.take_lookup_requests();
        if names.is_empty() {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        for name in names {
            let api = api.clone();
            let events = self.sender();
            self.spawn_tracked_task(TaskKind::CustomEmojiLookup, async move {
                let result = api.custom_emoji_by_name(&name).await;
                events.send(UiEvent::CustomEmojiLookupFinished { name, result });
            });
        }
    }

    pub(super) fn load_recent_emoji(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(user_id) = self.state.current_user_id().map(str::to_owned) else {
            return;
        };
        let Some(generation) = self.state.recent_emoji.begin_load() else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::RecentEmojiLoad, async move {
            let result = api.recent_emoji(&user_id).await;
            events.send(UiEvent::RecentEmojiLoaded { generation, result });
        });
    }

    pub(super) fn save_recent_emoji(&mut self) {
        if !self.state.recent_emoji.dirty || self.recent_emoji_save_snapshot.is_some() {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(user_id) = self.state.current_user_id().map(str::to_owned) else {
            return;
        };
        let value = self.state.recent_emoji.value();
        self.recent_emoji_save_snapshot = Some(value.clone());
        let events = self.sender();
        self.spawn_task(TaskKind::RecentEmojiSave, async move {
            let result = api.save_recent_emoji(&user_id, &value).await;
            events.send(UiEvent::RecentEmojiSaved { result });
        });
    }

    pub(super) fn schedule_recent_emoji_save(&mut self) {
        self.schedule_recent_emoji_save_in(RECENT_EMOJI_SAVE_DELAY);
    }

    pub(super) fn schedule_recent_emoji_save_in(&mut self, delay: Duration) {
        self.recent_emoji_save_due = Some(std::time::Instant::now() + delay);
        self.events.request_repaint_after(delay);
    }

    pub(super) fn run_due_recent_emoji_save(&mut self) {
        let Some(due) = self.recent_emoji_save_due else {
            return;
        };
        let now = std::time::Instant::now();
        if now < due {
            self.events.request_repaint_after(due - now);
            return;
        }
        self.recent_emoji_save_due = None;
        self.save_recent_emoji();
        if self.state.recent_emoji.dirty {
            self.schedule_recent_emoji_save_in(RECENT_EMOJI_RETRY_DELAY);
        }
    }

    pub(super) fn jump_to_post(&mut self, channel_id: String, post_id: String) {
        self.cancel_unread_window(false);
        for kind in JUMP_POST_TASK_KINDS {
            self.cancel_task(kind);
        }
        self.state.posts.refresh_pending = false;
        if self.state.focus_loaded_post(&channel_id, &post_id) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some((data_generation, jump_generation)) = self.state.begin_jump_to_post(&channel_id)
        else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::JumpPost, async move {
            let result: Result<(String, Option<PostWindow>), ApiError> = async {
                let target = api.post(&post_id).await?;
                if !target.root_id.is_empty() {
                    return Ok((target.root_id.to_string(), None));
                }
                let newer = api.posts_after(&channel_id, &post_id).await?;
                Ok((post_id.clone(), Some(PostWindow { target, newer })))
            }
            .await;
            match result {
                Ok((root_id, None)) => {
                    events.send_app(AppEvent::JumpToReply {
                        data_generation,
                        jump_generation,
                        channel_id,
                        root_id,
                        reply_id: post_id,
                    });
                }
                Ok((target_id, Some(window))) => {
                    events.send(UiEvent::PostWindowLoaded {
                        data_generation,
                        jump_generation,
                        channel_id,
                        post_id: target_id,
                        result: Ok(window),
                    });
                }
                Err(error) => {
                    events.send(UiEvent::PostWindowLoaded {
                        data_generation,
                        jump_generation,
                        channel_id,
                        post_id,
                        result: Err(error),
                    });
                }
            }
        });
    }

    pub(super) fn refresh_unread(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let mut channels = self.state.channels.clone();
        channels.extend(self.state.direct_channels.clone());
        let mut seen: std::collections::HashSet<String> =
            channels.iter().map(|channel| channel.id.clone()).collect();
        for channel in self.state.open_tab_channels.values() {
            if seen.insert(channel.id.clone()) {
                channels.push(channel.clone());
            }
        }
        let team_id = self.state.selected_team.clone();

        let all_team_ids = self
            .state
            .teams
            .iter()
            .map(|team| team.id.clone())
            .collect::<Vec<_>>();
        let generation = self.state.begin_unread_refresh();
        let events = self.sender();
        self.spawn_task(TaskKind::Unread, async move {
            let result = api
                .unread_snapshot(&channels, team_id.as_deref(), &all_team_ids)
                .await;
            events.send(UiEvent::UnreadRefreshed { generation, result });
        });
    }

    pub(super) fn refresh_tray_threads(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let team_ids = self
            .state
            .teams
            .iter()
            .map(|team| team.id.clone())
            .collect::<Vec<_>>();
        let muted_channels = self.state.unread.muted.clone();
        let generation = self.state.begin_tray_threads_refresh();
        let events = self.sender();
        self.spawn_task(TaskKind::TrayThreads, async move {
            let result = api.has_unread_threads(&team_ids, &muted_channels).await;
            events.send(UiEvent::TrayThreadsUnread { generation, result });
        });
    }

    pub(super) fn refresh_navigation(&mut self) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(team_id) = self.state.selected_team.clone() else {
            return;
        };
        let generation = self.state.begin_navigation_refresh();
        let events = self.sender();
        self.spawn_task(TaskKind::Navigation, async move {
            let result = async {
                let channels = api.channels(&team_id).await?;
                let direct_channels = api.direct_channels().await?;
                Ok::<_, ApiError>((channels, direct_channels))
            }
            .await;
            events.send(UiEvent::NavigationLoaded { generation, result });
        });
    }

    pub(super) fn refresh_threads(&mut self, reset: bool) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(team_id) = self.state.selected_team.clone() else {
            return;
        };
        let Some((generation, page)) = self.state.begin_threads_load(reset) else {
            return;
        };
        let known_replies = self
            .state
            .threads
            .threads
            .iter()
            .filter_map(|thread| {
                thread
                    .last_reply
                    .as_ref()
                    .map(|_| (thread.id.clone(), thread.last_reply_at))
            })
            .collect::<HashMap<_, _>>();
        let events = self.sender();
        self.spawn_task(TaskKind::Threads, async move {
            let result = if known_replies.is_empty() {
                api.user_threads(&team_id, THREADS_PAGE_SIZE, page).await
            } else {
                api.user_threads_with_known_replies(
                    &team_id,
                    THREADS_PAGE_SIZE,
                    page,
                    &known_replies,
                )
                .await
            };
            events.send(UiEvent::ThreadsLoaded {
                generation,
                reset,
                page,
                result,
            });
        });
    }

    pub(super) fn schedule_threads_refresh(&mut self) {
        let now = std::time::Instant::now();
        if self
            .last_threads_refresh
            .is_some_and(|last| now.duration_since(last) < THREADS_REFRESH_DEBOUNCE)
        {
            self.threads_refresh_due = Some(now + THREADS_REFRESH_DEBOUNCE);
            self.events.request_repaint_after(THREADS_REFRESH_DEBOUNCE);
        } else {
            self.last_threads_refresh = Some(now);
            self.threads_refresh_due = None;
            self.refresh_threads(true);

            self.refresh_tray_threads();
        }
    }

    pub(super) fn run_due_threads_refresh(&mut self) {
        if self
            .threads_refresh_due
            .is_some_and(|due| std::time::Instant::now() >= due)
        {
            self.threads_refresh_due = None;
            self.last_threads_refresh = Some(std::time::Instant::now());
            self.refresh_threads(true);
            self.refresh_tray_threads();
        }
    }

    pub(super) fn mark_thread_read(&mut self, thread_id: String, timestamp: i64) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(team_id) = self.active_tab_team_id() else {
            return;
        };
        let events = self.sender();

        self.spawn_tracked_task(TaskKind::ThreadRead, async move {
            match api.mark_thread_read(&team_id, &thread_id, timestamp).await {
                Ok(()) => events.send(UiEvent::ThreadMarkedRead {
                    thread_id,
                    timestamp,
                }),

                Err(error) if error.is_not_found() => events.send(UiEvent::ThreadMarkedRead {
                    thread_id,
                    timestamp,
                }),
                Err(error) => events.send(UiEvent::ThreadMarkFailed {
                    thread_id,
                    timestamp,
                    error,
                }),
            }
        });
    }

    pub(super) fn open_thread(&mut self, thread: UserThread) {
        self.overlays.profile_card = None;
        let root_id = thread.id.clone();
        let channel_id = thread.post.channel_id.to_string();
        if self.settings.tabs_mode {
            self.focus_composer = true;
            self.open_thread_tab(channel_id, root_id, Some(thread), None);
            return;
        }
        if self.state.selected_channel.as_deref() != Some(channel_id.as_str()) {
            self.preserve_hidden_tab_before_classic_navigation();
            self.load_posts(channel_id);
        } else {
            self.preserve_active_tab_in_place();
        }
        self.state.select_thread(thread);
        self.load_thread(root_id);
    }

    pub(super) fn close_thread_view(&mut self) {
        self.cancel_edit_post();
        self.cancel_delete_post();
        self.cancel_task(TaskKind::Thread);
        self.cancel_task(TaskKind::ThreadRoot);
        self.state.close_thread();
        self.overlays.thread_menu = None;

        self.images.cancel_queued();
    }

    pub(super) fn mark_channel_read(
        &mut self,
        channel_id: String,
        previous_channel_id: Option<String>,
        post_id: String,
        create_at: i64,
    ) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let events = self.sender();

        self.spawn_tracked_task(TaskKind::ChannelRead, async move {
            match api
                .mark_channel_viewed(&channel_id, previous_channel_id.as_deref())
                .await
            {
                Ok(()) => events.send(UiEvent::ReadMarkSucceeded {
                    channel_id,
                    post_id,
                    create_at,
                }),
                Err(error) => events.send(UiEvent::ReadMarkFailed { channel_id, error }),
            }
        });

        self.events.request_repaint_after(Duration::from_secs(1));
    }

    pub(super) fn create_channel(
        &mut self,
        request_id: u64,
        team_id: String,
        name: String,
        display_name: String,
        channel_type: String,
    ) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let events = self.sender();
        self.spawn_task(TaskKind::CreateChannel, async move {
            let result = api
                .create_channel(&team_id, &name, &display_name, &channel_type)
                .await;
            events.send_app(AppEvent::ChannelCreated {
                request_id,
                team_id,
                result,
            });
        });
    }

    pub(super) fn load_user_directory(&mut self, team_id: String, term: String, request_id: u64) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let term = term.trim().trim_start_matches('@').to_owned();
        let events = self.sender();
        self.spawn_task(TaskKind::UserDirectory, async move {
            let result = if term.is_empty() {
                api.team_users_page(&team_id, 0, super::user_directory::DIRECTORY_PAGE_SIZE + 1)
                    .await
            } else {
                api.search_users_by_name(&term, &team_id, super::user_directory::SEARCH_LIMIT + 1)
                    .await
            };
            events.send_app(AppEvent::UserDirectoryLoaded {
                request_id,
                term,
                result,
            });
        });
    }

    pub(super) fn send_post(
        &mut self,
        channel_id: String,
        root_id: Option<String>,
        message: String,
        composer_key: String,
        files: Vec<std::path::PathBuf>,
    ) {
        let message = message.trim().to_owned();
        if message.is_empty() && files.is_empty() {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        self.cancel_task(TaskKind::SendPost);
        self.pending_send = Some(super::PendingSend {
            composer_key: composer_key.clone(),
            files: files.clone(),
        });
        self.state.begin_operation(OperationKind::SendPost);
        let events = self.sender();
        self.spawn_task(TaskKind::SendPost, async move {
            let result = async {
                let file_ids = api.upload_files(&channel_id, &files).await?;
                match root_id.as_deref() {
                    Some(root_id) => {
                        api.reply_to_post_with_files(&channel_id, root_id, &message, &file_ids)
                            .await
                    }
                    None => {
                        api.create_post_with_files(&channel_id, &message, &file_ids)
                            .await
                    }
                }
            }
            .await;
            events.send(UiEvent::PostSent(result, message, composer_key, files));
        });
    }

    pub(super) fn reset_session_ui(&mut self) {
        self.read_markers.clear();
        if let Some(pending) = self.pending_send.take() {
            for sent in &pending.files {
                crate::attachments::delete_pasted_image(sent);
            }
        }
        self.clear_attachments();
        self.mention_channel = None;
        self.mention_users = None;
        self.mention_loading = false;
        self.mention_error = None;
        self.mention_error_at = None;
        self.requests.mention = self.requests.mention.wrapping_add(1);
        self.mention_input = crate::ui::MentionInputState::default();
        self.requests.direct_chat = self.requests.direct_chat.wrapping_add(1);
        self.profiles.clear();
        self.overlays.profile_card = None;
        self.previews.clear();
        self.close_image_viewer();
        self.images.clear();
        self.markdown.clear();
        self.heights.clear();
        self.reactions.clear();
        crate::ui::clear_text_edit_state(
            &self.events.ctx,
            egui::Id::unique(crate::ui::LOGIN_PASSWORD_ID),
        );

        for (_, handle) in self.downloads_in_flight.drain() {
            handle.abort();
        }
        self.navigation_filter = super::navigation::NavigationFilter::All;
        self.navigation_search.clear();
        self.highlighted_conversation = None;
        self.focus_search = false;
        self.focus_composer = false;
        self.edit_post = None;
        self.requests.edit_post = self.requests.edit_post.wrapping_add(1);
        self.requests.unread_window = self.requests.unread_window.wrapping_add(1);
        self.overlays.delete_post = None;
        self.overlays.untrusted_certificate = None;
        self.requests.delete_post = self.requests.delete_post.wrapping_add(1);
        self.pending_menu_action = None;
        self.pending_status_refresh = false;
        self.requests.own_status = self.requests.own_status.wrapping_add(1);
        self.requests.status_update = self.requests.status_update.wrapping_add(1);
        self.pending_permalink = None;
        self.pending_thread_focus = None;
        self.history_scroll_offset = None;
        self.thread_scroll_offset = None;
        self.expanded_channel_description = None;
        self.overlays.settings_open = false;
        self.overlays.about_open = false;
        self.overlays.thread_menu = None;
        self.overlays.composer_menu = None;
        self.overlays.conversation_menu = None;
        self.overlays.navigation_menu = None;
        self.overlays.create_chat = None;
        self.overlays.add_members = None;
        self.overlays.emoji_picker = None;
        self.overlays.custom_status = None;
        self.emoji_textures.clear();
        self.emoji_loader.set_api(None);
        self.emoji_loader.clear();
        self.requests.create_chat = self.requests.create_chat.wrapping_add(1);
        self.requests.directory = self.requests.directory.wrapping_add(1);
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
        self.threads_refresh_due = None;
        self.last_threads_refresh = None;
        self.recent_emoji_save_due = None;
        self.recent_emoji_save_snapshot = None;
        self.clear_tabs();
    }

    pub(super) fn end_session(&mut self, end: super::SessionEnd) {
        let _ = self.realtime_stop.send(true);
        self.tasks.abort_all();
        self.reset_session_ui();
        self.state.reset_session();
        self.state.clear_pending_notifications();
        if let Some(worker) = self.notifications.as_ref() {
            worker.clear();
        }
        self.attention_requested = false;
        match end {
            super::SessionEnd::Expired => {
                self.state
                    .set_error_status(crate::state::SESSION_EXPIRED_MESSAGE);
            }
            super::SessionEnd::SignedOut => {
                self.state.set_status("Signed out of Mattermost");
            }
            super::SessionEnd::CertificateRejected => {
                self.state
                    .set_error_status("The server certificate was not accepted");
            }
            super::SessionEnd::Exit => {}
        }
    }

    pub(super) fn logout(&mut self) {
        let api = self.state.api.clone();
        self.end_session(super::SessionEnd::SignedOut);
        if let Some(api) = api {
            self.spawn_tracked_task(TaskKind::Logout, async move {
                let _ = api.logout().await;
            });
        }
    }

    pub(super) fn logout_on_exit(&mut self) {
        let api = self.state.api.clone();
        self.end_session(super::SessionEnd::Exit);
        let Some(api) = api else {
            return;
        };

        let _ = self
            .runtime
            .block_on(async { tokio::time::timeout(EXIT_LOGOUT_TIMEOUT, api.logout()).await });
    }
}
