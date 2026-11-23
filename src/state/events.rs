use super::*;

pub enum UiEvent {
    CredentialsAccepted,
    LoggedIn {
        generation: u64,
        result: Result<LoginData, ApiError>,
    },
    ChannelsLoaded(Result<(u64, Vec<Channel>), ApiError>),
    NavigationLoaded(Result<(u64, Vec<Channel>, Vec<Channel>), ApiError>),
    MentionUsersLoaded {
        generation: u64,
        result: Result<Vec<MentionUser>, ApiError>,
    },
    UserProfileLoaded {
        user_id: String,
        result: Result<UserProfile, ApiError>,
    },
    DirectChatOpened {
        request_id: u64,
        author_name: String,
        result: Result<Channel, ApiError>,
    },
    PostsLoaded(Result<(u64, PostsPage), ApiError>),
    PostsRefreshed(Result<(u64, u64, PostsPage), ApiError>),
    PostSent(Result<Post, ApiError>, String, String, Vec<PathBuf>),
    FilesSelected {
        composer_key: String,
        result: Result<Vec<PathBuf>, String>,
    },
    AttachmentPickerClosed {
        composer_key: String,
    },
    ThreadLoaded(Result<(u64, String, ThreadPage), ApiError>),
    OlderThreadLoaded(Result<(u64, String, ThreadPage), ApiError>),
    OlderPostsLoaded(Result<(u64, Vec<Post>), ApiError>),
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
    PostDeleted {
        post_id: String,
        channel_id: String,
    },
    UserAdded {
        user_id: String,
    },
    UserRemoved {
        user_id: String,
    },
    ChannelsChanged,
    ThreadsChanged,
    UnreadRefreshed(Result<(u64, UnreadSnapshot), ApiError>),
    /// Result of the light "any followed thread is unread" poll. Carries the
    /// `tray_generation` it belongs to so a stale answer cannot clear a fresher
    /// one (see [`Self::apply_event`]).
    TrayThreadsUnread(Result<(u64, bool), ApiError>),
    ReadMarkSucceeded {
        channel_id: String,
        post_id: String,
        create_at: i64,
    },
    ReadMarkFailed {
        channel_id: String,
        post_id: String,
        error: ApiError,
    },
    ThreadsLoaded(Result<(u64, bool, ThreadsPage), ApiError>),
    ThreadMarkedRead {
        thread_id: String,
        timestamp: i64,
    },
    ThreadMarkFailed {
        thread_id: String,
        timestamp: i64,
        error: ApiError,
    },
    ImageLoaded {
        key: ImageKey,
        result: Result<DecodedImage, ApiError>,
    },
    FileDownloaded {
        file_id: String,
        file_name: String,
        result: Result<PathBuf, DownloadError>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    LoadChannels(String),
    LoadPosts(String),
    LoadThread(String),
    LoadOlderPosts,
    LoadOlderThread,
    RefreshPosts(String),
    RefreshUnread,
    RefreshTrayThreads,
    RefreshNavigation,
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
    RefreshThreads,
    LoadMoreThreads,
    MarkThreadRead {
        thread_id: String,
        timestamp: i64,
    },
    ExpireSession,
}

impl AppState {
    pub(crate) fn expire_session(&mut self) -> Vec<Action> {
        self.reset_session();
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
            UiEvent::CredentialsAccepted => {}
            UiEvent::LoggedIn { generation, result } => {
                if generation != self.login_generation {
                    return actions;
                }
                match result {
                    Ok(login) => {
                        self.password.zeroize();
                        self.api = Some(login.api);
                        self.teams = login.teams;
                        self.set_direct_channels(login.direct_channels);
                        self.unread.unread.clear();
                        self.unread.unread_initialized = false;
                        self.unread.last_read_post_by_channel.clear();
                        self.unread.pending_read_channels.clear();
                        self.unread.thread_read_adjustments.clear();
                        self.unread.pending_thread_read_adjustments.clear();
                        self.unread.thread_read_adjustments.clear();
                        self.threads.threads.clear();
                        self.threads.threads_total = 0;
                        self.threads.threads_has_more = false;
                        self.threads.threads_loaded = false;
                        self.threads.threads_load_failed = false;
                        self.threads.tray_signal = TraySignal::Unknown;
                        self.threads.thread_last_read_at.clear();
                        self.threads.pending_thread_reads.clear();
                        self.clear_status();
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
                    }
                    Err(ApiError::InvalidCredentials) => {
                        self.set_error_status("Invalid username or password");
                    }
                    Err(error) => self.set_error_status(error.to_string()),
                }
            }
            UiEvent::ChannelsLoaded(result) => match result {
                Ok((generation, channels)) if generation == self.data_generation => {
                    self.set_channels(channels);
                    self.unread_generation = self.unread_generation.wrapping_add(1);
                    self.unread.unread_initialized = false;
                    self.set_status(format!("Channels: {}", self.channels.len()));
                    actions.push(Action::RefreshUnread);
                    actions.push(Action::RefreshThreads);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::NavigationLoaded(result) => match result {
                Ok((generation, channels, direct_channels))
                    if generation == self.navigation_generation =>
                {
                    self.set_channels(channels);
                    self.set_direct_channels(direct_channels);
                    if let Some(selected) = self.selected_channel.clone()
                        && !self.is_known_channel(&selected)
                    {
                        self.close_thread();
                        self.posts.posts.clear();
                        self.selected_channel = None;
                        self.posts.can_load_older = false;
                    }
                    actions.push(Action::RefreshUnread);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::MentionUsersLoaded { .. } => {}
            // Profiles are cached by the app shell before the event reaches the
            // state machine; they do not affect the session state.
            UiEvent::UserProfileLoaded { .. } => {}
            UiEvent::DirectChatOpened { .. } => {}
            UiEvent::PostsLoaded(result) => match result {
                Ok((generation, page)) if generation == self.data_generation => {
                    let newest_post = newest_post_at(&page.posts);
                    self.posts.can_load_older = page.has_older;
                    self.posts.posts = page.posts;
                    enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
                    if let Some(channel_id) = self.selected_channel.clone() {
                        self.set_channel_latest_post_time(&channel_id, newest_post);
                        self.drop_membership_system_posts_from_unread(&channel_id);
                    }
                    self.set_status(format!("Messages: {}", self.posts.posts.len()));
                    if let Some(root_id) = self.thread.selected_thread.clone() {
                        actions.push(Action::LoadThread(root_id));
                    }
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::PostsRefreshed(result) => match result {
                Ok((generation, refresh_generation, page))
                    if generation == self.data_generation
                        && refresh_generation == self.refresh_generation =>
                {
                    if let Some(channel_id) = self.selected_channel.clone() {
                        self.merge_refreshed_posts(&channel_id, page);
                    }
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::PostSent(result, sent_message, ..) => match result {
                Ok(post) => {
                    // Clear only the text that was actually submitted. The user
                    // may have typed more while the request was in flight, and
                    // that new text must survive the response.
                    let submitted = |draft: &str| draft.trim() == sent_message;
                    // The draft belongs to the channel it was typed in. Clear
                    // that channel's saved draft even when the user switched
                    // away before the server answered.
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
                    self.apply_own_post(post);
                }
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::FilesSelected { .. } => {}
            UiEvent::AttachmentPickerClosed { .. } => {}
            UiEvent::ThreadLoaded(result) => match result {
                Ok((generation, root_id, page))
                    if generation == self.thread.thread_generation
                        && self.thread.selected_thread.as_deref() == Some(&root_id) =>
                {
                    let page = normalize_thread_page(&root_id, page);
                    self.thread.thread_posts = page.posts;
                    enforce_text_budget(&mut self.thread.thread_posts, MAX_THREAD_TEXT_BYTES);
                    self.thread.thread_last_reply_at = self.thread.thread_last_reply_at.max(
                        self.thread
                            .thread_posts
                            .last()
                            .map(|post| post.create_at)
                            .unwrap_or(0),
                    );
                    self.thread.can_load_older_thread = page.has_older;
                    self.thread.thread_viewing_latest = true;
                    self.thread.thread_jump_to_latest = true;
                    self.clear_status();
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::OlderThreadLoaded(result) => match result {
                Ok((generation, root_id, page))
                    if generation == self.thread.thread_generation
                        && self.thread.selected_thread.as_deref() == Some(&root_id) =>
                {
                    self.prepend_older_thread(&root_id, page);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::OlderPostsLoaded(result) => match result {
                Ok((generation, older_posts)) if generation == self.data_generation => {
                    self.prepend_older_posts(older_posts);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::WebSocketConnected { reconnect } => {
                self.ws_connected = true;
                if reconnect {
                    // Channel totals are only refreshed together with the
                    // navigation list. Re-reading unread counters from the old
                    // totals would hide messages that arrived while the socket
                    // was down, so reload the list first; it requests a fresh
                    // unread snapshot with the new totals.
                    if self.selected_team.is_some() {
                        actions.push(Action::RefreshNavigation);
                    } else {
                        actions.push(Action::RefreshUnread);
                    }
                    actions.push(Action::RefreshThreads);
                }
                if let Some(channel_id) = self.selected_channel.clone() {
                    if self.busy {
                        self.posts.pending_refresh_posts = Some(channel_id);
                    } else {
                        actions.push(Action::RefreshPosts(channel_id));
                    }
                }
            }
            UiEvent::WebSocketDisconnected {
                message,
                unauthorized,
            } => {
                self.ws_connected = false;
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
                self.apply_realtime_post(post, edited);
            }
            UiEvent::PostDeleted {
                post_id,
                channel_id,
            } => {
                self.remove_post(&post_id, &channel_id);
            }
            UiEvent::UserAdded { user_id } | UiEvent::UserRemoved { user_id } => {
                if self.current_user_id() == Some(user_id.as_str()) {
                    actions.push(Action::RefreshNavigation);
                }
            }
            UiEvent::ChannelsChanged => actions.push(Action::RefreshNavigation),
            UiEvent::ThreadsChanged => actions.push(Action::RefreshThreads),
            UiEvent::UnreadRefreshed(result) => match result {
                Ok((generation, snapshot)) if generation == self.unread_generation => {
                    let failed_count = snapshot.failed.len();
                    // The combined unread poll also returns the server's answer
                    // for "any followed thread is unread". Both it and the light
                    // tray poll (see `TrayThreadsUnread`) are server answers, so
                    // the last one to arrive wins. `None` means the thread
                    // requests all failed, so keep the previous signal.
                    let thread_unread = snapshot.thread_unread;
                    self.apply_unread_snapshot(snapshot);
                    self.unread.unread_initialized = true;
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
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::TrayThreadsUnread(result) => match result {
                Ok((generation, unread)) if generation == self.threads.tray_generation => {
                    self.threads.tray_signal = if unread {
                        TraySignal::Unread
                    } else {
                        TraySignal::Read
                    };
                }
                Ok(_) => {}
                Err(error) if error.is_unauthorized() => {
                    actions.extend(self.handle_api_error(&error));
                }
                // A transient failure keeps the previous signal; do not clear a
                // lit icon because one poll failed.
                Err(_) => {}
            },
            UiEvent::ReadMarkSucceeded {
                channel_id,
                post_id,
                create_at,
            } => {
                self.unread.pending_read_channels.remove(&channel_id);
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
                if !has_newer_post {
                    let unread = self.unread.unread.entry(channel_id.clone()).or_default();
                    unread.msg_count = 0;
                    unread.mention_count = 0;
                    unread.all_msg_count = 0;
                    unread.last_viewed_at = unread.last_viewed_at.max(create_at);
                    if self.window_active
                        && self.posts.viewing_latest_messages
                        && self.selected_channel.as_deref() == Some(&channel_id)
                    {
                        self.unread.unread.remove(&channel_id);
                    }
                }
            }
            UiEvent::ReadMarkFailed {
                channel_id,
                post_id,
                error,
            } => {
                self.unread.pending_read_channels.remove(&channel_id);
                // Do not retry the same post on every frame if the server
                // rejects the read mark; a newer message will try again.
                self.unread
                    .last_read_post_by_channel
                    .insert(channel_id, post_id);
                actions.extend(self.handle_api_error(&error));
            }
            UiEvent::ThreadsLoaded(result) => match result {
                Ok((generation, reset, page)) if generation == self.threads.threads_generation => {
                    let page_len = page.threads.len();
                    let mut incoming = page.threads;
                    // A read-marked thread may still arrive as unread in a
                    // server snapshot that predates the read commit (the list
                    // refresh races with the PUT). Re-apply the local watermark:
                    // once we have marked a thread read up to its last reply,
                    // the authoritative state is read even if this page reports
                    // it as unread.
                    for thread in &mut incoming {
                        if let Some(read_at) = self.threads.thread_last_read_at.get(&thread.id)
                            && *read_at >= thread.last_reply_at
                        {
                            thread.unread_replies = 0;
                            thread.unread_mentions = 0;
                            thread.last_viewed_at = thread.last_viewed_at.max(*read_at);
                        }
                    }
                    if reset {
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
                    self.threads.threads_total = page.total;
                    let loaded = self.threads.threads.len() as i64;
                    self.threads.threads_has_more = if page.total > 0 {
                        loaded < page.total
                    } else {
                        page_len == THREADS_PAGE_SIZE
                    };
                    self.threads.threads_loaded = true;
                    self.threads.threads_load_failed = false;
                    // The visible list is not the tray signal source: it covers
                    // only the current team's first page, while the icon comes
                    // from the combined unread poll across all teams. Local read
                    // marks never lift the signal; a fresh server poll does.
                }
                Ok(_) => {}
                Err(error) => {
                    self.threads.threads_loaded = true;
                    self.threads.threads_load_failed = true;
                    actions.extend(self.handle_api_error(&error));
                }
            },
            UiEvent::ThreadMarkedRead {
                thread_id,
                timestamp,
            } => {
                self.threads.pending_thread_reads.remove(&thread_id);
                self.threads
                    .thread_last_read_at
                    .insert(thread_id.clone(), timestamp);
                if let Some(thread) = self
                    .threads
                    .threads
                    .iter_mut()
                    .find(|thread| thread.id == thread_id)
                {
                    thread.unread_replies = 0;
                    thread.unread_mentions = 0;
                    thread.last_viewed_at = thread.last_viewed_at.max(timestamp);
                }
                if let Some(read) = self
                    .unread
                    .pending_thread_read_adjustments
                    .remove(&thread_id)
                {
                    let channel_id = read.channel_id;
                    let adjustment = self
                        .unread
                        .thread_read_adjustments
                        .entry(thread_id)
                        .or_insert_with(|| ThreadReadAdjustment {
                            channel_id: channel_id.clone(),
                            ..ThreadReadAdjustment::default()
                        });
                    if adjustment.channel_id == channel_id {
                        if timestamp > adjustment.read_at {
                            adjustment.replies = adjustment.replies.saturating_add(read.replies);
                            adjustment.mentions = adjustment.mentions.saturating_add(read.mentions);
                            adjustment.read_at = timestamp;
                        } else if timestamp == adjustment.read_at {
                            adjustment.replies = adjustment.replies.max(read.replies);
                            adjustment.mentions = adjustment.mentions.max(read.mentions);
                        }
                    }
                }
                // Marking a thread read does not flip the tray signal itself:
                // only a fresh server poll (the light tray poll, which the
                // server answers after this PUT committed) can move
                // `tray_signal`. The list entries are cleared here so badges
                // stop showing a count while the server confirms.
                actions.push(Action::RefreshTrayThreads);
            }
            UiEvent::ThreadMarkFailed {
                thread_id,
                timestamp,
                error,
            } => {
                self.threads.pending_thread_reads.remove(&thread_id);
                if let Some(read) = self
                    .unread
                    .pending_thread_read_adjustments
                    .remove(&thread_id)
                    && let Some(unread) = self.unread.unread.get_mut(&read.channel_id)
                {
                    unread.all_msg_count = unread.all_msg_count.saturating_add(read.replies);
                }
                // Do not retry the same timestamp on every frame.
                self.threads
                    .thread_last_read_at
                    .insert(thread_id, timestamp);
                actions.extend(self.handle_api_error(&error));
            }
            // Image cache updates are handled by the app shell before the event
            // reaches the state machine.
            UiEvent::ImageLoaded { .. } => {}
            // The app handles downloads: it needs the destination path and
            // may have to expire the session on an unauthorized response.
            UiEvent::FileDownloaded { .. } => {}
        }
        actions
    }

    pub(crate) fn set_channels(&mut self, mut channels: Vec<Channel>) {
        merge_navigation_times(&self.channels, &mut channels);
        self.channels = channels;
        self.rebuild_labels_and_sort();
    }

    pub(crate) fn set_direct_channels(&mut self, mut direct_channels: Vec<Channel>) {
        merge_navigation_times(&self.direct_channels, &mut direct_channels);
        self.direct_channels = direct_channels;
        self.rebuild_labels_and_sort();
    }

    /// Record the newest post from a freshly loaded latest-history page. The
    /// official client uses this only as a correction when it exceeds the
    /// server's `last_post_at`.
    pub(crate) fn set_channel_latest_post_time(
        &mut self,
        channel_id: &str,
        timestamp: Option<i64>,
    ) {
        let Some(timestamp) = timestamp else {
            return;
        };
        let mut order_changed = false;
        if let Some(channel) = self
            .channels
            .iter_mut()
            .chain(self.direct_channels.iter_mut())
            .find(|channel| channel.id == channel_id)
            && timestamp > channel.latest_post_at
        {
            order_changed = channel.latest_post_at.max(channel.last_post_at)
                != timestamp.max(channel.last_post_at);
            channel.latest_post_at = timestamp;
        }
        if order_changed {
            self.rebuild_labels_and_sort();
        }
    }

    pub(crate) fn rebuild_labels_and_sort(&mut self) {
        self.channel_labels.clear();
        for channel in self.channels.iter().chain(self.direct_channels.iter()) {
            self.channel_labels
                .insert(channel.id.clone(), display::channel_display_label(channel));
        }
        sort_channel_list(&mut self.channels, &self.channel_labels);
        sort_channel_list(&mut self.direct_channels, &self.channel_labels);
    }
}
