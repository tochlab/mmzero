use super::*;

fn is_direct_conversation(channel: &Channel) -> bool {
    matches!(channel.channel_type.as_str(), "D" | "G")
}

impl AppState {
    fn has_unread(&self, channel_id: &str, include_replies: bool) -> bool {
        self.unread
            .unread
            .get(channel_id)
            .is_some_and(|unread| unread.is_unread_for(include_replies))
    }

    fn count_unread<'a>(
        &self,
        channels: impl Iterator<Item = &'a Channel>,
        include_replies: bool,
        keep: impl Fn(&Channel) -> bool,
    ) -> usize {
        channels
            .filter(|channel| keep(channel) && self.has_unread(&channel.id, include_replies))
            .count()
    }

    pub fn tray_unread_state(&self) -> (bool, bool) {
        let channel_unread = self
            .channels
            .iter()
            .any(|channel| self.has_unread(&channel.id, false));
        let direct_unread = self
            .direct_channels
            .iter()
            .any(|channel| channel.channel_type == "D" && self.has_unread(&channel.id, true));
        let group_unread = self
            .direct_channels
            .iter()
            .any(|channel| channel.channel_type == "G" && self.has_unread(&channel.id, true));
        let thread_unread = match self.threads.tray_signal {
            TraySignal::Unread => true,
            TraySignal::Read => false,
            TraySignal::Unknown => self
                .threads
                .threads
                .iter()
                .any(|thread| self.is_thread_unread_visible(thread)),
        };
        let personal_unread = direct_unread
            || self
                .channels
                .iter()
                .chain(self.direct_channels.iter())
                .any(|channel| {
                    self.unread
                        .unread
                        .get(&channel.id)
                        .is_some_and(|unread| unread.mention_count > 0)
                })
            || self
                .threads
                .threads
                .iter()
                .any(|thread| thread.unread_mentions > 0);
        (
            personal_unread,
            channel_unread || group_unread || thread_unread,
        )
    }

    #[cfg(test)]
    pub fn tray_has_unread(&self) -> bool {
        let (direct_unread, other_unread) = self.tray_unread_state();
        direct_unread || other_unread
    }

    pub fn unread_counts(&self) -> (usize, usize, usize) {
        let channels = self.count_unread(self.channels.iter(), false, |_| true);
        let direct = self.count_unread(self.direct_channels.iter(), true, is_direct_conversation);
        let threads = self
            .threads
            .threads
            .iter()
            .filter(|thread| self.is_thread_unread_visible(thread))
            .count();
        (channels, direct, threads)
    }

    pub fn favorites_unread_count(&self) -> usize {
        let channels = self.count_unread(self.channels.iter(), false, |channel| {
            self.is_favorite_channel(&channel.id)
        });
        let direct = self.count_unread(self.direct_channels.iter(), true, |channel| {
            is_direct_conversation(channel) && self.is_favorite_channel(&channel.id)
        });
        channels + direct
    }

    pub fn mark_current_channel_read(&mut self) -> Option<Action> {
        let channel_id = self.selected_channel.clone()?;
        let marker = self
            .unread
            .unread
            .get(&channel_id)
            .map(|unread| unread.last_viewed_at)
            .unwrap_or(0);
        self.mark_current_channel_read_at(marker)
    }

    pub fn mark_current_channel_read_at(&mut self, marker: i64) -> Option<Action> {
        let channel_id = self.selected_channel.clone()?;
        let latest = self.posts.posts.last()?;
        let now = Instant::now();
        if let Some(target) = self.last_unread_root_id(&channel_id, marker)
            && self.posts.seen_unread_id.as_deref() != Some(target.as_str())
        {
            return None;
        }
        if !self.posts.viewing_latest_messages
            || !self.posts.latest_loaded
            || self.posts.open_at_unread
            || !self.window_active
            || self.thread.selected_thread.is_some()
            || self
                .unread
                .last_read_post_by_channel
                .get(&channel_id)
                .is_some_and(|id| id == latest.id.as_str())
            || self.unread.pending_read_channels.contains(&channel_id)
            || self
                .unread
                .last_read_request_at
                .get(&channel_id)
                .is_some_and(|last| now.duration_since(*last) < READ_REQUEST_INTERVAL)
        {
            return None;
        }
        self.unread
            .last_read_request_at
            .insert(channel_id.clone(), now);
        self.unread.pending_read_channels.insert(channel_id.clone());
        Some(Action::MarkChannelRead {
            channel_id,
            previous_channel_id: self.previous_channel.take(),
            post_id: latest.id.to_string(),
            create_at: latest.create_at,
        })
    }

    pub fn mark_current_thread_read(&mut self) -> Option<Action> {
        if !self.window_active || self.thread.thread_open_at_unread {
            return None;
        }
        let thread_id = self.thread.selected_thread.clone()?;

        self.thread.thread_channel_id.as_ref()?;
        if !self.thread.thread_viewing_latest {
            return None;
        }
        if let Some(target) = self.last_unread_reply_id()
            && self.thread.thread_seen_unread_id.as_deref() != Some(target.as_str())
        {
            return None;
        }

        let maybe_followed = !self.threads.threads_loaded
            || self.threads.threads_load_failed
            || self.threads.threads_has_more
            || self
                .threads
                .threads
                .iter()
                .any(|thread| thread.id == thread_id);
        if !maybe_followed {
            return None;
        }
        let latest = self
            .thread
            .thread_posts
            .last()
            .map(|post| post.create_at)
            .unwrap_or(self.thread.thread_last_reply_at);
        if latest <= 0
            || self.threads.pending_thread_reads.contains(&thread_id)
            || self
                .threads
                .thread_last_read_at
                .get(&thread_id)
                .is_some_and(|timestamp| *timestamp >= latest)
        {
            return None;
        }
        let channel_id = self.thread.thread_channel_id.clone()?;
        let (unread_replies, unread_mentions) = self
            .threads
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .map(|thread| (thread.unread_replies, thread.unread_mentions))
            .unwrap_or_default();
        self.threads.pending_thread_reads.insert(thread_id.clone());
        if self.is_direct_channel(&channel_id) {
            self.unread.pending_thread_read_adjustments.insert(
                thread_id.clone(),
                ThreadReadAdjustment {
                    channel_id: channel_id.clone(),
                    read_at: latest,
                    replies: unread_replies.max(0),
                    mentions: unread_mentions.max(0),
                },
            );
            if let Some(unread) = self.unread.unread.get_mut(&channel_id) {
                unread.all_msg_count = unread.all_msg_count.saturating_sub(unread_replies.max(0));
                unread.mention_count = unread.mention_count.saturating_sub(unread_mentions.max(0));
            }
        }
        Some(Action::MarkThreadRead {
            thread_id,
            timestamp: latest,
        })
    }

    pub(crate) fn apply_unread_snapshot(&mut self, snapshot: UnreadSnapshot) {
        let known = self
            .channels
            .iter()
            .chain(self.direct_channels.iter())
            .map(|channel| channel.id.as_str())
            .collect::<HashSet<_>>();
        self.unread.muted = snapshot.muted;
        let previous = self.unread.unread.clone();
        self.unread
            .unread
            .retain(|channel_id, _| known.contains(channel_id.as_str()));
        for (channel_id, state) in snapshot.states {
            if known.contains(channel_id.as_str()) {
                self.unread.unread.insert(channel_id, state);
            }
        }

        for channel_id in snapshot.failed {
            if let Some(state) = previous.get(&channel_id) {
                self.unread.unread.insert(channel_id, *state);
            }
        }
        for channel_id in &self.unread.pending_read_channels {
            if self.selected_channel.as_deref() != Some(channel_id.as_str()) {
                self.unread.unread.remove(channel_id);
            }
        }
        self.unread.thread_read_adjustments.retain(|_, adjustment| {
            !self
                .unread
                .unread
                .get(&adjustment.channel_id)
                .is_some_and(|unread| unread.last_viewed_at >= adjustment.read_at)
        });
        for adjustment in self
            .unread
            .thread_read_adjustments
            .values()
            .chain(self.unread.pending_thread_read_adjustments.values())
        {
            if snapshot_has_read_watermark(
                &self.unread.unread,
                &adjustment.channel_id,
                adjustment.read_at,
            ) {
                continue;
            }
            if let Some(unread) = self.unread.unread.get_mut(&adjustment.channel_id) {
                unread.all_msg_count = unread.all_msg_count.saturating_sub(adjustment.replies);
                unread.mention_count = unread.mention_count.saturating_sub(adjustment.mentions);
            }
        }
        if self.window_active
            && self.posts.viewing_latest_messages
            && self.posts.latest_loaded
            && !self.posts.open_at_unread
            && self.thread.selected_thread.is_none()
            && let Some(channel_id) = self.selected_channel.clone()
        {
            let marker = self
                .unread
                .unread
                .get(&channel_id)
                .map(|unread| unread.last_viewed_at)
                .unwrap_or(0);
            let seen = match self.last_unread_root_id(&channel_id, marker) {
                Some(target) => self.posts.seen_unread_id.as_deref() == Some(target.as_str()),
                None => true,
            };
            if seen {
                self.unread.unread.remove(&channel_id);
            }
        }
    }

    pub(crate) fn resort_channels(&mut self) {
        sort_channel_list(&mut self.channels, &self.channel_labels);
        sort_channel_list(&mut self.direct_channels, &self.channel_labels);
    }

    pub(crate) fn note_unread_post(&mut self, channel_id: &str, active_channel: bool) {
        if active_channel
            && self.window_active
            && self.thread.selected_thread.is_none()
            && self.posts.viewing_latest_messages
            && self.posts.latest_loaded
            && !self.posts.open_at_unread
        {
            return;
        }
        if !self.is_known_channel(channel_id) || self.is_channel_muted(channel_id) {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();

        entry.msg_count = entry.msg_count.saturating_add(1);
        entry.all_msg_count = entry.all_msg_count.saturating_add(1);
    }

    pub(crate) fn note_direct_reply_unread(&mut self, channel_id: &str, root_id: &str) {
        if self.window_active
            && self.selected_channel.as_deref() == Some(channel_id)
            && self.thread.selected_thread.as_deref() == Some(root_id)
            && self.thread.thread_viewing_latest
        {
            return;
        }
        if !self.is_known_channel(channel_id)
            || !self.is_direct_channel(channel_id)
            || self.is_channel_muted(channel_id)
        {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();
        entry.all_msg_count = entry.all_msg_count.saturating_add(1);
    }

    pub fn last_unread_root_id(&self, channel_id: &str, marker: i64) -> Option<String> {
        let unread = self.unread.unread.get(channel_id)?;
        if !unread.is_unread() {
            return None;
        }
        let current_user_id = self.current_user_id().unwrap_or("");
        self.posts
            .posts
            .iter()
            .rev()
            .find(|post| {
                post.root_id.is_empty()
                    && post.create_at > marker
                    && post.user_id.as_str() != current_user_id
                    && !post.is_membership_system_post()
            })
            .map(|post| post.id.to_string())
    }

    pub fn last_unread_reply_id(&self) -> Option<String> {
        let marker = self.thread.thread_last_viewed_at;
        let current_user_id = self.current_user_id().unwrap_or("");
        self.thread
            .thread_posts
            .iter()
            .rev()
            .find(|post| {
                post.create_at > marker
                    && post.user_id.as_str() != current_user_id
                    && !post.is_membership_system_post()
            })
            .map(|post| post.id.to_string())
    }

    pub fn channel_unread_target(&self, marker: i64, hide_join_leave: bool) -> UnreadScrollTarget {
        let posts = &self.posts.posts;
        let Some(first) = posts.first() else {
            return UnreadScrollTarget::None;
        };
        if first.create_at > marker && self.posts.can_load_older {
            return UnreadScrollTarget::OlderHistory;
        }
        first_unread_post_id(posts, marker, true, hide_join_leave)
            .map(UnreadScrollTarget::Post)
            .unwrap_or(UnreadScrollTarget::None)
    }

    pub fn thread_unread_target(&self, marker: i64, hide_join_leave: bool) -> UnreadScrollTarget {
        let posts = &self.thread.thread_posts;
        let Some(first) = posts.first() else {
            return UnreadScrollTarget::None;
        };
        if first.create_at > marker && self.thread.can_load_older_thread {
            return UnreadScrollTarget::OlderHistory;
        }
        first_unread_post_id(posts, marker, false, hide_join_leave)
            .map(UnreadScrollTarget::Post)
            .unwrap_or(UnreadScrollTarget::None)
    }

    pub(crate) fn open_posts_at_unread(&mut self, post_id: String) {
        self.posts.open_at_unread = false;
        self.posts.viewing_latest_messages = false;
        self.posts.jump_to_latest = false;
        self.posts.scroll_anchor_post_id = Some(post_id);
    }

    pub(crate) fn clear_posts_open_at_unread(&mut self) {
        self.posts.open_at_unread = false;
    }

    pub(crate) fn begin_unread_window(&mut self) {
        self.posts.unread_window_loading = true;
        self.posts.unread_window_latest_at = self
            .posts
            .posts
            .last()
            .map(|post| post.create_at)
            .unwrap_or(0);
        self.posts.latest_loaded = false;
        self.posts.viewing_latest_messages = false;
        self.posts.jump_to_latest = false;
        self.posts.seen_unread_id = None;
    }

    pub(crate) fn cancel_unread_window(&mut self, jump_to_latest: bool) {
        self.posts.open_at_unread = false;
        if !self.posts.unread_window_loading {
            return;
        }
        self.posts.unread_window_loading = false;
        self.posts.latest_loaded = true;
        self.posts.viewing_latest_messages = jump_to_latest;
        self.posts.jump_to_latest = jump_to_latest;
        self.posts.unread_window_latest_at = 0;
    }

    pub(crate) fn apply_unread_window(
        &mut self,
        posts: Vec<Post>,
        marker: i64,
        hide_join_leave: bool,
    ) {
        let latest_at = self.posts.unread_window_latest_at;
        self.posts.posts = posts;
        enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
        let target = first_unread_post_id(&self.posts.posts, marker, true, hide_join_leave)
            .or_else(|| self.posts.posts.first().map(|post| post.id.to_string()));
        let latest = self
            .posts
            .posts
            .last()
            .is_some_and(|post| post.create_at >= latest_at);
        self.posts.can_load_older = true;
        self.posts.latest_loaded = latest;
        self.posts.unread_window_loading = false;
        self.posts.open_at_unread = false;
        self.posts.unread_window_latest_at = 0;
        self.posts.seen_unread_id = None;
        self.posts.viewing_latest_messages = false;
        self.posts.jump_to_latest = false;
        self.posts.focus_post_id = None;
        self.posts.scroll_anchor_post_id = target;
    }

    pub(crate) fn open_thread_at_unread(&mut self, post_id: String) {
        self.thread.thread_open_at_unread = false;
        self.thread.thread_viewing_latest = false;
        self.thread.thread_jump_to_latest = false;
        self.thread.thread_scroll_anchor_post_id = Some(post_id);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnreadScrollTarget {
    Post(String),
    OlderHistory,
    None,
}

fn first_unread_post_id(
    posts: &[Post],
    marker: i64,
    root_only: bool,
    hide_join_leave: bool,
) -> Option<String> {
    posts
        .iter()
        .find(|post| {
            (!root_only || post.root_id.is_empty())
                && post.create_at > marker
                && !(hide_join_leave && post.is_membership_system_post())
        })
        .map(|post| post.id.to_string())
}

fn snapshot_has_read_watermark(
    unread: &HashMap<String, ChannelUnread>,
    channel_id: &str,
    read_at: i64,
) -> bool {
    unread
        .get(channel_id)
        .is_some_and(|state| state.last_viewed_at >= read_at)
}

pub(crate) fn merge_navigation_times(existing: &[Channel], incoming: &mut [Channel]) {
    let previous: HashMap<_, _> = existing
        .iter()
        .map(|channel| (channel.id.as_str(), channel))
        .collect();
    for channel in incoming {
        let Some(previous) = previous.get(channel.id.as_str()) else {
            channel.latest_post_at = 0;
            continue;
        };
        channel.latest_post_at = channel.latest_post_at.max(previous.latest_post_at);
        channel.last_post_at = channel.last_post_at.max(previous.last_post_at);
    }
}

pub(crate) fn sort_channel_list(channels: &mut [Channel], labels: &HashMap<String, String>) {
    let label = |channel: &Channel| {
        labels
            .get(&channel.id)
            .map(|value| value.to_lowercase())
            .unwrap_or_default()
    };
    channels.sort_by(|left, right| {
        right
            .recent_activity_timestamp()
            .cmp(&left.recent_activity_timestamp())
            .then_with(|| label(left).cmp(&label(right)))
    });
}
