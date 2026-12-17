use super::*;

fn is_direct_conversation(channel: &Channel) -> bool {
    matches!(channel.channel_type.as_str(), "D" | "G")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayStatus {
    pub badge_count: usize,
    pub other_unread: bool,
    pub muted: bool,
    pub conversations: usize,
    pub mentions: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayBadge {
    Dot,
    Number { value: u16, plus: bool },
}

impl TrayStatus {
    pub fn has_unread(self) -> bool {
        self.badge_count > 0 || self.other_unread || self.conversations > 0
    }

    pub fn badge(self) -> Option<TrayBadge> {
        if self.badge_count > 0 {
            Some(TrayBadge::Number {
                value: self.badge_count.min(99) as u16,
                plus: self.badge_count > 99,
            })
        } else if self.other_unread {
            Some(TrayBadge::Dot)
        } else {
            None
        }
    }

    pub fn tooltip(self) -> String {
        let conversations = self.conversations.max(usize::from(self.has_unread()));
        if conversations == 0 {
            return "mmzero".to_owned();
        }
        let mut tooltip = format!("mmzero ({conversations} unread");
        if self.mentions > 0 {
            tooltip.push_str(&format!(
                ", {} {}",
                self.mentions,
                if self.mentions == 1 {
                    "mention"
                } else {
                    "mentions"
                }
            ));
        }
        tooltip.push(')');
        tooltip
    }
}

impl AppState {
    pub fn tray_status(&self) -> TrayStatus {
        let mut status = TrayStatus::default();
        let mut unread_seen = false;
        let mut all_muted = true;
        let mut threads_counted = false;

        for channel in self.channels.iter().chain(self.direct_channels.iter()) {
            let Some(unread) = self.unread.unread.get(&channel.id) else {
                continue;
            };
            if !unread.is_unread() {
                continue;
            }
            unread_seen = true;
            all_muted &= self.is_channel_muted(&channel.id);
            status.conversations += 1;
            status.mentions += unread.mention_count.max(0) as usize;
            if is_direct_conversation(channel) {
                status.badge_count += unread.msg_count.max(unread.mention_count).max(0) as usize;
            } else {
                status.badge_count += unread.mention_count.max(0) as usize;
                if unread.msg_count > 0 {
                    status.other_unread = true;
                }
            }
        }

        if !matches!(self.threads.tray_signal, TraySignal::Read) {
            for thread in &self.threads.threads {
                if !self.is_thread_unread_visible(thread) {
                    continue;
                }
                threads_counted = true;
                unread_seen = true;
                all_muted &= self.is_channel_muted(&thread.post.channel_id);
                status.conversations += 1;
                status.mentions += thread.unread_mentions.max(0) as usize;
                if self.is_one_to_one_channel(&thread.post.channel_id) {
                    status.badge_count +=
                        thread.unread_replies.max(thread.unread_mentions).max(0) as usize;
                } else {
                    status.badge_count += thread.unread_mentions.max(0) as usize;
                    if thread.unread_replies > thread.unread_mentions {
                        status.other_unread = true;
                    }
                }
            }
        }
        if matches!(self.threads.tray_signal, TraySignal::Unread) && !threads_counted {
            unread_seen = true;
            all_muted = false;
            status.conversations += 1;
            status.other_unread = true;
        }

        status.muted = unread_seen && all_muted;
        if status.conversations == 0 && status.has_unread() {
            status.conversations = 1;
        }
        status
    }

    fn has_unread(&self, channel_id: &str) -> bool {
        self.unread
            .unread
            .get(channel_id)
            .is_some_and(|unread| unread.is_unread())
    }

    fn count_unread<'a>(
        &self,
        channels: impl Iterator<Item = &'a Channel>,
        keep: impl Fn(&Channel) -> bool,
    ) -> usize {
        channels
            .filter(|channel| keep(channel) && self.has_unread(&channel.id))
            .count()
    }

    #[cfg(test)]
    pub fn tray_unread_state(&self) -> (bool, bool) {
        let channel_unread = self
            .channels
            .iter()
            .any(|channel| self.has_unread(&channel.id));
        let direct_unread = self
            .direct_channels
            .iter()
            .any(|channel| channel.channel_type == "D" && self.has_unread(&channel.id));
        let group_unread = self
            .direct_channels
            .iter()
            .any(|channel| channel.channel_type == "G" && self.has_unread(&channel.id));
        let thread_unread = match self.threads.tray_signal {
            TraySignal::Unread => true,
            TraySignal::Read => false,
            TraySignal::Unknown => self
                .threads
                .threads
                .iter()
                .any(|thread| self.is_thread_unread_visible(thread)),
        };
        let personal_thread_unread = !matches!(self.threads.tray_signal, TraySignal::Read)
            && self.threads.threads.iter().any(|thread| {
                thread.unread_mentions > 0
                    || (self.is_thread_unread_visible(thread)
                        && self.is_one_to_one_channel(&thread.post.channel_id))
            });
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
            || personal_thread_unread;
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
        let channels = self.count_unread(self.channels.iter(), |_| true);
        let direct = self.count_unread(self.direct_channels.iter(), is_direct_conversation);
        let threads = self
            .threads
            .threads
            .iter()
            .filter(|thread| self.is_thread_unread_visible(thread))
            .count();
        (channels, direct, threads)
    }

    pub fn favorites_unread_count(&self) -> usize {
        let channels = self.count_unread(self.channels.iter(), |channel| {
            self.is_favorite_channel(&channel.id)
        });
        let direct = self.count_unread(self.direct_channels.iter(), |channel| {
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
        self.threads.pending_thread_reads.insert(thread_id.clone());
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
        self.unread.muted = snapshot
            .muted
            .into_iter()
            .filter(|channel_id| known.contains(channel_id.as_str()))
            .collect();
        self.unread
            .notification_levels
            .retain(|channel_id, _| known.contains(channel_id.as_str()));
        for (channel_id, desktop) in snapshot.desktop {
            if known.contains(channel_id.as_str()) {
                self.unread
                    .notification_levels
                    .insert(channel_id, NotificationLevel::from_desktop(&desktop));
            }
        }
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

    pub(crate) fn note_unread_post(
        &mut self,
        channel_id: &str,
        active_channel: bool,
        mentions_me: bool,
    ) {
        if active_channel
            && self.window_active
            && self.thread.selected_thread.is_none()
            && self.posts.viewing_latest_messages
            && self.posts.latest_loaded
            && !self.posts.open_at_unread
        {
            return;
        }
        if !self.is_known_channel(channel_id) {
            return;
        }
        let muted = self.is_channel_muted(channel_id);
        if muted && !mentions_me {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();

        if !muted {
            entry.msg_count = entry.msg_count.saturating_add(1);
        }
        if mentions_me {
            entry.mention_count = entry.mention_count.saturating_add(1);
        }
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

pub(crate) fn merge_navigation_times(existing: &[Channel], incoming: &mut [Channel]) {
    let previous: HashMap<_, _> = existing
        .iter()
        .map(|channel| (channel.id.as_str(), channel))
        .collect();
    for channel in incoming {
        let Some(previous) = previous.get(channel.id.as_str()) else {
            channel.latest_root_post_at = 0;
            channel.root_post_time_confirmed = false;
            continue;
        };
        channel.latest_root_post_at = channel
            .latest_root_post_at
            .max(previous.latest_root_post_at);
        let root_count_grew = match (previous.total_msg_count_root, channel.total_msg_count_root) {
            (Some(prev), Some(next)) => next > prev,
            _ => channel.last_post_at > previous.last_post_at,
        };
        channel.root_post_time_confirmed = previous.root_post_time_confirmed && !root_count_grew;
        if let Some(prev_root) = previous.server_root_post_at() {
            channel.last_root_post_at = Some(
                channel
                    .server_root_post_at()
                    .map_or(prev_root, |next_root| next_root.max(prev_root)),
            );
        }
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
            .root_activity_timestamp()
            .cmp(&left.root_activity_timestamp())
            .then_with(|| label(left).cmp(&label(right)))
    });
}
