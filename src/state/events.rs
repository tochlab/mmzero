use super::*;

pub enum UiEvent {
    LoggedIn {
        generation: u64,
        result: Result<LoginData, ApiError>,
    },
    ChannelsLoaded {
        generation: u64,
        result: Result<Vec<Channel>, ApiError>,
    },
    NavigationLoaded {
        generation: u64,
        result: Result<(Vec<Channel>, Vec<Channel>), ApiError>,
    },
    PostsLoaded {
        generation: u64,
        result: Result<PostsPage, ApiError>,
    },
    PostsRefreshed {
        data_generation: u64,
        refresh_generation: u64,
        result: Result<PostsPage, ApiError>,
    },
    PostSent(Result<Post, ApiError>, String, String, Vec<PathBuf>),
    ThreadLoaded {
        generation: u64,
        root_id: String,
        result: Result<ThreadPage, ApiError>,
    },
    OlderThreadLoaded {
        generation: u64,
        root_id: String,
        result: Result<ThreadPage, ApiError>,
    },
    OlderPostsLoaded {
        generation: u64,
        result: Result<Vec<Post>, ApiError>,
    },
    WebSocketConnected {
        reconnect: bool,
    },
    WebSocketDisconnected {
        message: String,
        unauthorized: bool,
    },
    RealtimeWarning {
        message: String,
    },
    WebSocketPost {
        post: Post,
        edited: bool,
    },
    ReactionChanged {
        reaction: Reaction,
        added: bool,
    },
    ReactionToggled {
        post_id: String,
        emoji_name: String,
        added: bool,
        result: Result<(), ApiError>,
    },
    CustomEmojiLoaded {
        generation: u64,
        result: Result<Vec<CustomEmoji>, ApiError>,
    },
    CustomEmojiAdded(CustomEmoji),
    CustomEmojiLookupFinished {
        name: String,
        result: Result<Option<CustomEmoji>, ApiError>,
    },
    RecentEmojiLoaded {
        generation: u64,
        result: Result<Vec<RecentEmoji>, ApiError>,
    },
    RecentEmojiSaved {
        result: Result<(), ApiError>,
    },
    PostDeleted {
        post_id: String,
        channel_id: String,
        root_id: Option<String>,
    },
    UserAdded {
        user_id: String,
    },
    UserRemoved {
        user_id: String,
    },
    UserStatusesLoaded {
        request_id: u64,
        result: Result<Vec<(String, crate::mattermost::PresenceStatus)>, ApiError>,
    },
    UserStatusChanged {
        user_id: String,
        status: crate::mattermost::PresenceStatus,
    },
    UserCustomStatusesLoaded {
        request_id: u64,
        result: Result<Vec<(String, Option<crate::mattermost::CustomStatus>)>, ApiError>,
    },
    UserCustomStatusChanged {
        user_id: String,
        custom_status: Option<crate::mattermost::CustomStatus>,
    },
    ReactorNamesLoaded {
        request_id: u64,
        result: Result<Vec<(String, Option<String>)>, ApiError>,
    },
    ChannelsChanged,
    ThreadsChanged,
    UnreadRefreshed {
        generation: u64,
        result: Result<UnreadSnapshot, ApiError>,
    },
    PinnedPostsLoaded {
        generation: u64,
        channel_id: String,
        result: Result<Vec<Post>, ApiError>,
    },
    MembersLoaded {
        generation: u64,
        channel_id: String,
        result: Result<Vec<MentionUser>, ApiError>,
    },
    PostPinUpdated {
        channel_id: String,
        post_id: String,
        pinned: bool,
        result: Result<(), ApiError>,
    },
    PostWindowLoaded {
        data_generation: u64,
        jump_generation: u64,
        channel_id: String,
        post_id: String,
        result: Result<PostWindow, ApiError>,
    },

    TrayThreadsUnread {
        generation: u64,
        result: Result<bool, ApiError>,
    },
    ChannelMuteUpdated {
        channel_id: String,
        muted: bool,
        result: Result<(), ApiError>,
    },
    ChannelLeft {
        channel_id: String,
        result: Result<(), ApiError>,
    },
    ReadMarkSucceeded {
        channel_id: String,
        post_id: String,
        create_at: i64,
    },
    ReadMarkFailed {
        channel_id: String,
        error: ApiError,
    },
    ThreadsLoaded {
        generation: u64,
        reset: bool,
        page: usize,
        result: Result<ThreadsPage, ApiError>,
    },
    FavoritesLoaded {
        generation: u64,
        team_id: String,
        result: Result<HashSet<String>, ApiError>,
    },
    FavoritesChanged,
    ChannelFavoriteUpdated {
        channel_id: String,
        favorite: bool,
        result: Result<(), ApiError>,
    },
    ThreadFollowUpdated {
        thread_id: String,
        following: bool,
        result: Result<(), ApiError>,
    },
    ThreadMarkedRead {
        thread_id: String,
        timestamp: i64,
    },
    ThreadMarkFailed {
        thread_id: String,
        timestamp: i64,
        error: ApiError,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    LoadChannels(String),
    LoadPosts(String),
    LoadLatestPosts(String),
    LoadThread(String),
    LoadOlderPosts,
    LoadOlderThread,
    RefreshPosts(String),
    RefreshUnread,
    RefreshTrayThreads,
    RefreshNavigation,
    LoadCustomEmoji,
    LoadRecentEmoji,
    LoadOwnStatus,
    MarkChannelRead {
        channel_id: String,
        previous_channel_id: Option<String>,
        post_id: String,
        create_at: i64,
    },
    SendPost {
        channel_id: String,
        root_id: Option<String>,
        message: String,
        composer_key: String,
        files: Vec<PathBuf>,
    },
    CreateChannel {
        request_id: u64,
        team_id: String,
        name: String,
        display_name: String,
        channel_type: String,
    },
    LoadUserDirectory {
        team_id: String,
        term: String,
        request_id: u64,
    },
    RefreshThreads,
    LoadMoreThreads,
    LoadFavorites,
    SetChannelFavorite {
        channel_id: String,
        favorite: bool,
    },
    SetChannelMuted {
        channel_id: String,
        muted: bool,
    },
    LeaveChannel {
        channel_id: String,
    },
    TogglePinned {
        channel_id: String,
    },
    LoadPinned {
        channel_id: String,
    },
    ToggleMembers {
        channel_id: String,
    },
    LoadMembers {
        channel_id: String,
    },
    JumpToPost {
        channel_id: String,
        post_id: String,
    },
    SetPostPinned {
        channel_id: String,
        post_id: String,
        pinned: bool,
    },
    ToggleReaction {
        post_id: String,
        emoji_name: String,
        own: bool,
    },
    MarkThreadRead {
        thread_id: String,
        timestamp: i64,
    },
    SetThreadFollowing {
        thread_id: String,
        following: bool,
    },
    ExpireSession,
}

impl AppState {
    pub(crate) fn expire_session(&mut self) -> Vec<Action> {
        self.set_error_status(SESSION_EXPIRED_MESSAGE);
        vec![Action::ExpireSession]
    }

    pub(crate) fn handle_api_error(&mut self, error: &ApiError) -> Vec<Action> {
        if error.is_unauthorized() {
            self.expire_session()
        } else {
            self.set_error_status(error.to_string());
            Vec::new()
        }
    }

    pub fn apply_event(&mut self, event: UiEvent) -> Vec<Action> {
        let mut actions = Vec::new();
        match event {
            UiEvent::LoggedIn { generation, result } => {
                if generation != self.login_generation {
                    return actions;
                }
                match result {
                    Ok(login) => {
                        self.password.zeroize();
                        self.clear_session_data();
                        self.api = Some(login.api);
                        self.teams = login.teams;
                        self.set_direct_channels(login.direct_channels);
                        self.notices.clear();
                        let preferred = self
                            .teams
                            .iter()
                            .find(|team| {
                                !self.preferred_team_id.is_empty()
                                    && team.id == self.preferred_team_id
                            })
                            .or_else(|| self.teams.first());
                        if let Some(team) = preferred {
                            actions.push(Action::LoadChannels(team.id.clone()));
                        } else {
                            self.set_error_status("The account is not a member of any team");
                        }
                        actions.push(Action::LoadCustomEmoji);
                        actions.push(Action::LoadRecentEmoji);
                        actions.push(Action::LoadOwnStatus);
                    }
                    Err(ApiError::InvalidCredentials) => {
                        self.set_error_status("Invalid username or password");
                    }
                    Err(error) => self.set_error_status(error.to_string()),
                }
            }
            UiEvent::ChannelsLoaded { generation, result } => {
                if generation != self.channels_generation {
                    return actions;
                }
                match result {
                    Ok(channels) => {
                        self.set_channels(channels);
                        self.unread_generation = self.unread_generation.wrapping_add(1);
                        self.clear_status();
                        actions.push(Action::RefreshUnread);
                        actions.push(Action::RefreshThreads);
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::NavigationLoaded { generation, result } => {
                if generation != self.navigation_generation {
                    return actions;
                }
                match result {
                    Ok((channels, direct_channels)) => {
                        self.set_channels(channels);
                        self.set_direct_channels(direct_channels);
                        if let Some(selected) = self.selected_channel.clone()
                            && !self.is_known_channel(&selected)
                        {
                            self.close_thread();
                            self.selected_channel = None;
                            if self.previous_channel.as_deref() == Some(selected.as_str()) {
                                self.previous_channel = None;
                            }
                            self.draft.clear();
                            self.drafts.remove(&selected);
                            self.posts = PostsState {
                                jump_generation: self.posts.jump_generation.wrapping_add(1),
                                ..PostsState::default()
                            };
                            self.data_generation = self.data_generation.wrapping_add(1);
                            self.refresh_generation = self.refresh_generation.wrapping_add(1);
                            self.reset_pinned();
                            self.reset_members();
                        }
                        actions.push(Action::RefreshUnread);
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::PostsLoaded { generation, result } => {
                if generation != self.data_generation {
                    return actions;
                }
                match result {
                    Ok(page) => {
                        let PostsPage {
                            mut posts,
                            has_older,
                        } = page;
                        let deleted = &self.posts.deleted_posts;
                        posts.retain(|post| !deleted.contains(post.id.as_str()));
                        for post in &posts {
                            self.remember_own_thread_post(post);
                        }
                        let newest_post = newest_root_post_at(&posts);
                        self.posts.can_load_older = has_older;
                        self.posts.posts = merge_loaded_posts(
                            std::mem::take(&mut self.posts.posts),
                            posts,
                            MAX_HISTORY_POSTS,
                            MAX_HISTORY_TEXT_BYTES,
                        );
                        self.posts.latest_loaded = true;
                        self.posts.focus_post_id = None;
                        self.posts.refresh_failed = false;
                        self.posts.refresh_floor = 0;
                        self.posts.refresh_pending = false;
                        if let Some(channel_id) = self.selected_channel.clone() {
                            self.set_channel_latest_root_post_time(&channel_id, newest_post);
                            self.drop_membership_system_posts_from_unread(&channel_id);
                        }
                        self.clear_status();
                        if let Some(root_id) = self.thread.selected_thread.clone()
                            && !self.thread.thread_loaded
                            && !self.thread_loading()
                        {
                            actions.push(Action::LoadThread(root_id));
                        }
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::PostsRefreshed {
                data_generation,
                refresh_generation,
                result,
            } => {
                if data_generation != self.data_generation
                    || refresh_generation != self.refresh_generation
                {
                    return actions;
                }
                match result {
                    Ok(page) => {
                        let PostsPage {
                            mut posts,
                            has_older,
                        } = page;
                        let deleted = &self.posts.deleted_posts;
                        posts.retain(|post| !deleted.contains(post.id.as_str()));
                        for post in &posts {
                            self.remember_own_thread_post(post);
                        }
                        self.posts.refresh_pending = false;
                        self.posts.refresh_failed = false;
                        if let Some(channel_id) = self.selected_channel.clone() {
                            self.merge_refreshed_posts(&channel_id, PostsPage { posts, has_older });
                            self.posts.can_load_older = has_older;
                            self.posts.latest_loaded = true;
                        }
                        self.posts.refresh_floor = 0;
                    }
                    Err(error) => {
                        let was_pending = self.posts.refresh_pending;
                        self.posts.refresh_pending = false;
                        if was_pending {
                            self.posts.refresh_failed = true;
                        }
                        self.posts.refresh_floor = 0;
                        actions.extend(self.handle_api_error(&error));
                    }
                }
            }
            UiEvent::PostSent(result, sent_message, ..) => match result {
                Ok(post) => {
                    let submitted = |draft: &str| draft.trim() == sent_message;

                    if post.root_id.is_empty()
                        && self
                            .drafts
                            .get(post.channel_id.as_str())
                            .is_some_and(|draft| submitted(draft))
                    {
                        self.drafts.remove(post.channel_id.as_str());
                    }
                    if self.selected_channel.as_deref() == Some(post.channel_id.as_str()) {
                        if post.root_id.is_empty() {
                            if submitted(&self.draft) {
                                self.draft.clear();
                            }
                        } else if self.thread.selected_thread.as_deref()
                            == Some(post.root_id.as_str())
                            && submitted(&self.thread.thread_draft)
                        {
                            self.thread.thread_draft.clear();
                        }
                    }
                    self.clear_status();
                    let reload_latest = post.root_id.is_empty()
                        && self.selected_channel.as_deref() == Some(post.channel_id.as_str())
                        && !self.posts.latest_loaded;
                    let channel_id = post.channel_id.to_string();
                    self.apply_own_post(post);
                    if reload_latest {
                        actions.push(Action::LoadLatestPosts(channel_id));
                    }
                }
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::ThreadLoaded {
                generation,
                root_id,
                result,
            } => {
                if generation != self.thread.thread_generation
                    || self.thread.selected_thread.as_deref() != Some(&root_id)
                {
                    return actions;
                }
                let refresh = self.thread.thread_refresh;
                self.thread.thread_refresh = false;
                match result {
                    Ok(page) => {
                        let ThreadPage {
                            mut posts,
                            has_older,
                        } = page;
                        let deleted = &self.posts.deleted_posts;
                        posts.retain(|post| !deleted.contains(post.id.as_str()));
                        for post in &posts {
                            self.remember_own_thread_post(post);
                        }
                        self.thread.thread_refresh_pending = false;
                        self.thread.thread_loaded = true;
                        if refresh {
                            self.retain_refreshed_thread_posts(&posts, has_older);
                        }
                        self.thread.thread_refresh_floor = 0;
                        self.thread.thread_posts = merge_loaded_posts(
                            std::mem::take(&mut self.thread.thread_posts),
                            posts,
                            MAX_THREAD_POSTS,
                            MAX_THREAD_TEXT_BYTES,
                        );
                        for post in &self.thread.thread_posts {
                            self.posts.counted_replies.remember(post.id.as_str());
                        }
                        let latest_post = self.thread.thread_posts.last().cloned();
                        let latest_reply =
                            latest_post.as_ref().map(|post| post.create_at).unwrap_or(0);
                        self.thread.thread_last_reply_at =
                            self.thread.thread_last_reply_at.max(latest_reply);
                        if latest_reply > 0
                            && let Some(thread) = self
                                .threads
                                .threads
                                .iter_mut()
                                .find(|thread| thread.id == root_id)
                        {
                            thread.last_reply_at = thread.last_reply_at.max(latest_reply);
                            if let Some(post) = latest_post
                                && thread
                                    .last_reply
                                    .as_ref()
                                    .is_none_or(|reply| post.create_at >= reply.create_at)
                            {
                                thread.last_reply = Some(post);
                            }
                        }
                        self.thread.can_load_older_thread =
                            self.thread.can_load_older_thread || has_older && refresh;
                        if !refresh {
                            self.thread.can_load_older_thread = has_older;
                            self.thread.thread_viewing_latest = true;
                            self.thread.thread_jump_to_latest = true;
                        }
                        self.clear_status();
                    }
                    Err(error) => {
                        self.thread.thread_refresh_pending = false;
                        self.thread.thread_refresh_floor = 0;
                        actions.extend(self.handle_api_error(&error));
                    }
                }
            }
            UiEvent::OlderThreadLoaded {
                generation,
                root_id,
                result,
            } => {
                if generation != self.thread.thread_generation
                    || self.thread.selected_thread.as_deref() != Some(&root_id)
                {
                    return actions;
                }
                match result {
                    Ok(page) => self.prepend_older_thread(page),
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::OlderPostsLoaded { generation, result } => {
                if generation != self.data_generation {
                    return actions;
                }
                match result {
                    Ok(older_posts) => self.prepend_older_posts(older_posts),
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::WebSocketConnected { reconnect } => {
                self.clear_status();
                if reconnect {
                    self.presence.invalidate(Instant::now());
                    self.custom_statuses.invalidate(Instant::now());
                    if self.selected_team.is_some() {
                        actions.push(Action::RefreshNavigation);
                    } else {
                        actions.push(Action::RefreshUnread);
                    }
                    actions.push(Action::RefreshThreads);
                    actions.push(Action::LoadCustomEmoji);
                    actions.push(Action::LoadRecentEmoji);
                    actions.push(Action::LoadOwnStatus);
                    if let Some(channel_id) = self.pinned.channel_id.clone() {
                        actions.push(Action::LoadPinned { channel_id });
                    }
                    if let Some(root_id) = self.thread.selected_thread.clone() {
                        actions.push(Action::LoadThread(root_id));
                    }
                }
                if let Some(channel_id) = self.selected_channel.clone() {
                    if self.posts_loading() {
                        self.posts.pending_refresh_posts = Some(channel_id);
                    } else {
                        actions.push(Action::RefreshPosts(channel_id));
                    }
                }
            }
            UiEvent::UserStatusesLoaded { request_id, result } => {
                if self
                    .presence
                    .complete_request(request_id, &result, Instant::now())
                    && let Err(error) = &result
                    && error.is_unauthorized()
                {
                    actions.extend(self.expire_session());
                }
            }
            UiEvent::UserStatusChanged { user_id, status } => {
                if self.current_user_id() == Some(user_id.as_str()) {
                    self.own_status.apply_realtime_presence(status);
                }
                self.presence.apply_status(&user_id, status, Instant::now());
            }
            UiEvent::UserCustomStatusesLoaded { request_id, result } => {
                if self
                    .custom_statuses
                    .complete_request(request_id, &result, Instant::now())
                    && let Err(error) = &result
                    && error.is_unauthorized()
                {
                    actions.extend(self.expire_session());
                }
            }
            UiEvent::UserCustomStatusChanged {
                user_id,
                custom_status,
            } => {
                if self.current_user_id() == Some(user_id.as_str()) {
                    self.own_status.apply_custom_status(custom_status.clone());
                }
                self.custom_statuses
                    .apply_status(&user_id, custom_status, Instant::now());
            }
            UiEvent::ReactorNamesLoaded { request_id, result } => {
                if self
                    .reactor_names
                    .complete_request(request_id, &result, Instant::now())
                    && let Err(error) = &result
                    && error.is_unauthorized()
                {
                    actions.extend(self.expire_session());
                }
            }
            UiEvent::WebSocketDisconnected {
                message,
                unauthorized,
            } => {
                if unauthorized {
                    actions.extend(self.expire_session());
                } else {
                    self.set_status(format!("Realtime disconnected; reconnecting: {message}"));
                }
            }
            UiEvent::RealtimeWarning { message } => {
                self.set_status(format!("Realtime: {message}"));
            }
            UiEvent::WebSocketPost { post, edited } => {
                let known_pinned = self.pinned.posts.iter().any(|pinned| pinned.id == post.id);
                let refresh_pinned = edited
                    && self.pinned.channel_id.as_deref() == Some(post.channel_id.as_str())
                    && (self.pinned.open || post.is_pinned != known_pinned);
                let channel_id = post.channel_id.to_string();
                self.apply_realtime_post(post, edited);
                if refresh_pinned {
                    actions.push(Action::LoadPinned { channel_id });
                }
            }
            UiEvent::ReactionChanged { reaction, added } => {
                self.apply_reaction(&reaction, added);
            }
            UiEvent::CustomEmojiLoaded { generation, result } => match result {
                Ok(emojis) => {
                    self.custom_emoji.loaded(generation, emojis);
                }
                Err(error) => {
                    if self.custom_emoji.failed(generation) {
                        if error.is_unauthorized() {
                            actions.extend(self.expire_session());
                        } else {
                            self.set_status(format!("Could not load custom emoji: {error}"));
                        }
                    }
                }
            },
            UiEvent::CustomEmojiAdded(emoji) => {
                self.custom_emoji.add(emoji);
            }
            UiEvent::CustomEmojiLookupFinished { name, result } => match result {
                Ok(Some(emoji)) => {
                    self.custom_emoji.lookup_succeeded_for(&name, emoji);
                }
                Ok(None) => self.custom_emoji.lookup_failed(&name),
                Err(error) => {
                    if error.is_unauthorized() {
                        actions.extend(self.expire_session());
                    } else {
                        self.custom_emoji.lookup_failed(&name);
                    }
                }
            },
            UiEvent::RecentEmojiLoaded { generation, result } => match result {
                Ok(entries) => {
                    self.recent_emoji.loaded(generation, entries);
                }
                Err(error) => {
                    if self.recent_emoji.failed(generation) {
                        if error.is_unauthorized() {
                            actions.extend(self.expire_session());
                        } else {
                            self.set_status(format!("Could not load recent emoji: {error}"));
                        }
                    }
                }
            },
            UiEvent::RecentEmojiSaved { result } => {
                if let Err(error) = result {
                    if error.is_unauthorized() {
                        actions.extend(self.expire_session());
                    } else {
                        self.recent_emoji.dirty = true;
                    }
                }
            }
            UiEvent::ReactionToggled {
                post_id,
                emoji_name,
                added,
                result,
            } => {
                if !self.finish_reaction_toggle(&post_id, &emoji_name) {
                    return actions;
                }
                if let Err(error) = result {
                    let user_id = self.current_user_id().unwrap_or_default().to_owned();
                    self.apply_reaction(
                        &Reaction {
                            user_id: user_id.into(),
                            post_id: post_id.clone().into(),
                            emoji_name: emoji_name.clone(),
                            create_at: 0,
                        },
                        !added,
                    );
                    actions.extend(self.handle_api_error(&error));
                }
            }
            UiEvent::PostDeleted {
                post_id,
                channel_id,
                root_id,
            } => {
                let refresh_pinned = self.pinned.channel_id.as_deref() == Some(channel_id.as_str())
                    && self.pinned.posts.iter().any(|post| post.id == post_id);
                self.remove_post(&post_id, root_id.as_deref());
                if refresh_pinned {
                    actions.push(Action::LoadPinned { channel_id });
                }
            }
            UiEvent::UserAdded { user_id } | UiEvent::UserRemoved { user_id } => {
                if self.current_user_id() == Some(user_id.as_str()) {
                    actions.push(Action::RefreshNavigation);
                }
            }
            UiEvent::ChannelsChanged => actions.push(Action::RefreshNavigation),
            UiEvent::ThreadsChanged => actions.push(Action::RefreshThreads),
            UiEvent::FavoritesChanged => actions.push(Action::LoadFavorites),
            UiEvent::ChannelFavoriteUpdated {
                channel_id,
                favorite,
                result,
            } => {
                if !self.apply_channel_favorite(&channel_id, favorite, result.is_ok()) {
                    return actions;
                }
                match result {
                    Ok(()) => {
                        self.set_status(if favorite {
                            "Added to Favorites"
                        } else {
                            "Removed from Favorites"
                        });
                        actions.push(Action::LoadFavorites);
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::FavoritesLoaded {
                generation,
                team_id,
                result,
            } => {
                actions.extend(self.apply_favorites_load(generation, &team_id, result));
            }
            UiEvent::UnreadRefreshed { generation, result } => {
                if generation != self.unread_generation {
                    return actions;
                }
                match result {
                    Ok(snapshot) => {
                        let failed_count = snapshot.failed.len();

                        let thread_unread = snapshot.thread_unread;
                        self.apply_unread_snapshot(snapshot);
                        self.threads.tray_signal = match thread_unread {
                            Some(true) => TraySignal::Unread,
                            Some(false) => TraySignal::Read,
                            None => self.threads.tray_signal,
                        };
                        if let Some(action) = self.mark_current_channel_read() {
                            actions.push(action);
                        }
                        if failed_count > 0 {
                            self.set_error_status(format!(
                                "Could not get unread status for {failed_count} channels"
                            ));
                        }
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::PinnedPostsLoaded {
                generation,
                channel_id,
                result,
            } => {
                actions.extend(self.apply_pinned_posts(generation, &channel_id, result));
            }
            UiEvent::MembersLoaded {
                generation,
                channel_id,
                result,
            } => {
                actions.extend(self.apply_members(generation, &channel_id, result));
            }
            UiEvent::PostPinUpdated {
                channel_id,
                post_id,
                pinned,
                result,
            } => {
                if !self.pinned.pending.remove(&post_id) {
                    return actions;
                }
                match result {
                    Ok(()) => {
                        self.set_post_pinned_local(&post_id, pinned);
                        self.set_status(if pinned {
                            "Message pinned"
                        } else {
                            "Message unpinned"
                        });
                        if self.pinned.channel_id.as_deref() == Some(channel_id.as_str()) {
                            actions.push(Action::LoadPinned { channel_id });
                        }
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::PostWindowLoaded {
                data_generation,
                jump_generation,
                channel_id,
                post_id,
                result,
            } => {
                actions.extend(self.apply_post_window(
                    data_generation,
                    jump_generation,
                    &channel_id,
                    &post_id,
                    result,
                ));
            }
            UiEvent::TrayThreadsUnread { generation, result } => {
                if generation != self.threads.tray_generation {
                    return actions;
                }
                match result {
                    Ok(unread) => {
                        self.threads.tray_signal = if unread {
                            TraySignal::Unread
                        } else {
                            TraySignal::Read
                        };
                    }
                    Err(error) if error.is_unauthorized() => {
                        actions.extend(self.handle_api_error(&error));
                    }
                    Err(_) => {}
                }
            }
            UiEvent::ChannelMuteUpdated {
                channel_id,
                muted,
                result,
            } => {
                if !self.unread.pending_mute.remove(&channel_id) {
                    return actions;
                }
                match result {
                    Ok(()) => {
                        if muted {
                            self.unread.muted.insert(channel_id.clone());
                            if let Some(unread) = self.unread.unread.get_mut(&channel_id) {
                                unread.msg_count = 0;
                            }
                        } else {
                            self.unread.muted.remove(&channel_id);
                        }
                        actions.push(Action::RefreshUnread);
                        actions.push(Action::RefreshThreads);
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::ChannelLeft { channel_id, result } => {
                if !self.apply_channel_left(&channel_id, result.is_ok()) {
                    return actions;
                }
                match result {
                    Ok(()) => {
                        actions.push(Action::RefreshUnread);
                        actions.push(Action::RefreshThreads);
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::ReadMarkSucceeded {
                channel_id,
                post_id,
                create_at,
            } => {
                self.unread.pending_read_channels.remove(&channel_id);
                if self.selected_channel.as_deref() == Some(channel_id.as_str()) {
                    self.posts.seen_unread_id = None;
                }
                self.unread
                    .last_read_post_by_channel
                    .insert(channel_id.clone(), post_id.clone());
                let has_newer_post =
                    self.posts
                        .posts
                        .iter()
                        .rposition(|post| post.channel_id == channel_id && post.id == post_id)
                        .map(|read_index| {
                            self.posts.posts.iter().skip(read_index + 1).any(|post| {
                                post.channel_id == channel_id && post.create_at >= create_at
                            })
                        })
                        .unwrap_or_else(|| {
                            self.posts.posts.iter().any(|post| {
                                post.channel_id == channel_id && post.create_at > create_at
                            })
                        });
                let still_viewing_latest = self.selected_channel.as_deref()
                    == Some(channel_id.as_str())
                    && self.viewing_latest_chat();
                let unread = self.unread.unread.entry(channel_id.clone()).or_default();
                unread.last_viewed_at = unread.last_viewed_at.max(create_at);
                if still_viewing_latest && !has_newer_post {
                    unread.msg_count = 0;
                    unread.mention_count = 0;
                    if self.window_active && self.posts.viewing_latest_messages {
                        self.unread.unread.remove(&channel_id);
                    }
                }
                actions.push(Action::RefreshUnread);
            }
            UiEvent::ReadMarkFailed { channel_id, error } => {
                self.unread.pending_read_channels.remove(&channel_id);
                self.unread.last_read_post_by_channel.remove(&channel_id);
                self.unread
                    .last_read_request_at
                    .insert(channel_id, Instant::now());
                actions.extend(self.handle_api_error(&error));
                actions.push(Action::RefreshUnread);
            }
            UiEvent::ThreadsLoaded {
                generation,
                reset,
                page,
                result,
            } => {
                if generation != self.threads.threads_generation {
                    return actions;
                }
                match result {
                    Ok(response) => {
                        let page_len = response.threads.len();
                        let previous_replies = self
                            .threads
                            .threads
                            .iter()
                            .filter_map(|thread| {
                                thread.last_reply.as_ref().map(|reply| {
                                    (thread.id.clone(), (thread.last_reply_at, reply.clone()))
                                })
                            })
                            .collect::<HashMap<_, _>>();
                        let mut incoming = response.threads;
                        let deleted = &self.posts.deleted_posts;
                        incoming.retain(|thread| {
                            !deleted.contains(thread.id.as_str())
                                && !deleted.contains(thread.post.id.as_str())
                        });
                        for thread in &mut incoming {
                            if thread
                                .last_reply
                                .as_ref()
                                .is_some_and(|reply| deleted.contains(reply.id.as_str()))
                            {
                                thread.last_reply = None;
                            }
                        }
                        for thread in &incoming {
                            self.remember_own_thread_post(&thread.post);
                            if let Some(reply) = &thread.last_reply {
                                self.remember_own_thread_post(reply);
                            }
                        }

                        for thread in &mut incoming {
                            let Some((known_at, known_reply)) = previous_replies.get(&thread.id)
                            else {
                                continue;
                            };
                            if *known_at < thread.last_reply_at {
                                continue;
                            }

                            let keep_known = *known_at > thread.last_reply_at
                                || (*known_at == thread.last_reply_at
                                    && thread.last_reply.is_none());
                            if keep_known {
                                thread.last_reply_at = thread.last_reply_at.max(*known_at);
                                thread.last_reply = Some(known_reply.clone());
                            }
                        }
                        for thread in &mut incoming {
                            if let Some(read_at) = self.threads.thread_last_read_at.get(&thread.id)
                                && *read_at >= thread.last_reply_at
                            {
                                thread.unread_replies = 0;
                                thread.unread_mentions = 0;
                                thread.last_viewed_at = thread.last_viewed_at.max(*read_at);
                            }
                        }
                        for thread in &incoming {
                            self.threads.followed_threads.insert(thread.id.clone());
                        }
                        if reset {
                            if let Some(selected_team) = self.selected_team.clone() {
                                self.threads.team_snapshots.remove(&selected_team);
                            }
                            self.threads.threads = incoming;
                        } else {
                            for thread in incoming {
                                if !self
                                    .threads
                                    .threads
                                    .iter()
                                    .any(|existing| existing.id == thread.id)
                                {
                                    self.threads.threads.push(thread);
                                }
                            }
                        }
                        self.threads.threads_page = page;
                        let loaded = self.threads.threads.len() as i64;
                        self.threads.threads_has_more = if response.total > 0 {
                            loaded < response.total
                        } else {
                            page_len == THREADS_PAGE_SIZE
                        };
                        if reset && !self.threads.threads_has_more {
                            let present = self
                                .threads
                                .threads
                                .iter()
                                .map(|thread| thread.id.clone())
                                .collect::<HashSet<_>>();
                            let pending = self
                                .threads
                                .pending_follows
                                .iter()
                                .filter(|(_, following)| **following)
                                .map(|(thread_id, _)| thread_id.clone())
                                .collect::<HashSet<_>>();
                            let known_elsewhere = self
                                .threads
                                .team_snapshots
                                .values()
                                .flat_map(|snapshot| snapshot.threads.iter())
                                .map(|thread| thread.id.clone())
                                .collect::<HashSet<_>>();
                            self.threads.followed_threads.retain(|thread_id| {
                                present.contains(thread_id)
                                    || pending.contains(thread_id)
                                    || known_elsewhere.contains(thread_id)
                            });
                        }
                        self.threads.threads_loaded = true;
                        self.threads.threads_load_failed = false;
                    }
                    Err(error) => {
                        self.threads.threads_loaded = true;
                        self.threads.threads_load_failed = true;
                        actions.extend(self.handle_api_error(&error));
                    }
                }
            }
            UiEvent::ThreadFollowUpdated {
                thread_id,
                following,
                result,
            } => {
                if !self.apply_thread_follow(&thread_id, following, result.is_ok()) {
                    return actions;
                }
                match result {
                    Ok(()) => {
                        self.set_status(if following {
                            "Following thread"
                        } else {
                            "Thread unfollowed"
                        });
                        actions.push(Action::RefreshThreads);
                    }
                    Err(error) => actions.extend(self.handle_api_error(&error)),
                }
            }
            UiEvent::ThreadMarkedRead {
                thread_id,
                timestamp,
            } => {
                self.threads.pending_thread_reads.remove(&thread_id);
                if self.thread.selected_thread.as_deref() == Some(thread_id.as_str()) {
                    self.thread.thread_seen_unread_id = None;
                    self.thread.thread_last_viewed_at =
                        self.thread.thread_last_viewed_at.max(timestamp);
                }
                self.threads.thread_read_suppressed.remove(&thread_id);
                self.threads
                    .thread_last_read_at
                    .insert(thread_id.clone(), timestamp);
                let newest_open_reply = self
                    .thread
                    .thread_posts
                    .last()
                    .filter(|_| self.thread.selected_thread.as_deref() == Some(thread_id.as_str()))
                    .map(|post| post.create_at)
                    .unwrap_or(0);
                if let Some(thread) = self
                    .threads
                    .threads
                    .iter_mut()
                    .find(|thread| thread.id == thread_id)
                    && thread.last_reply_at <= timestamp
                    && newest_open_reply <= timestamp
                {
                    thread.unread_replies = 0;
                    thread.unread_mentions = 0;
                    thread.last_viewed_at = thread.last_viewed_at.max(timestamp);
                }

                actions.push(Action::RefreshTrayThreads);
            }
            UiEvent::ThreadMarkFailed {
                thread_id,
                timestamp,
                error,
            } => {
                self.threads.pending_thread_reads.remove(&thread_id);

                self.threads
                    .thread_read_suppressed
                    .insert(thread_id, timestamp);
                actions.extend(self.handle_api_error(&error));
            }
        }
        actions
    }

    fn replace_channel_list(list: &mut Vec<Channel>, mut incoming: Vec<Channel>) {
        merge_navigation_times(list, &mut incoming);
        *list = incoming;
    }

    pub(crate) fn set_channels(&mut self, channels: Vec<Channel>) {
        Self::replace_channel_list(&mut self.channels, channels);
        for channel in &self.channels {
            if let Some(stored) = self.open_tab_channels.get_mut(&channel.id) {
                *stored = channel.clone();
            }
        }
        self.rebuild_labels_and_sort();
    }

    pub(crate) fn set_direct_channels(&mut self, direct_channels: Vec<Channel>) {
        Self::replace_channel_list(&mut self.direct_channels, direct_channels);
        for channel in &self.direct_channels {
            if let Some(stored) = self.open_tab_channels.get_mut(&channel.id) {
                *stored = channel.clone();
            }
        }
        self.rebuild_labels_and_sort();
    }

    pub(crate) fn set_channel_latest_root_post_time(
        &mut self,
        channel_id: &str,
        timestamp: Option<i64>,
    ) {
        let mut order_changed = false;
        self.for_each_channel_copy_mut(channel_id, |channel| {
            let previous_sort_time = channel.root_activity_timestamp();
            if let Some(timestamp) = timestamp
                && timestamp > channel.latest_root_post_at
            {
                channel.latest_root_post_at = timestamp;
            }
            channel.root_post_time_confirmed = true;
            order_changed |= previous_sort_time != channel.root_activity_timestamp();
        });
        if order_changed {
            self.resort_channels();
        }
    }

    pub(crate) fn rebuild_labels_and_sort(&mut self) {
        self.channel_labels.clear();
        for channel in self
            .open_tab_channels
            .values()
            .chain(self.channels.iter())
            .chain(self.direct_channels.iter())
        {
            self.channel_labels
                .insert(channel.id.clone(), display::channel_display_label(channel));
        }
        sort_channel_list(&mut self.channels, &self.channel_labels);
        sort_channel_list(&mut self.direct_channels, &self.channel_labels);
    }
}
