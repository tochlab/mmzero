use super::*;

impl AppState {
    fn has_unread(&self, channel_id: &str, include_replies: bool) -> bool {
        self.unread.unread.get(channel_id).is_some_and(|unread| {
            if include_replies {
                unread.has_unread_all()
            } else {
                unread.is_unread()
            }
        })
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
        (
            direct_unread,
            channel_unread || group_unread || thread_unread,
        )
    }

    #[cfg(test)]
    pub fn tray_has_unread(&self) -> bool {
        let (direct_unread, other_unread) = self.tray_unread_state();
        direct_unread || other_unread
    }

    pub fn unread_counts(&self) -> (usize, usize, usize) {
        let channels = self
            .channels
            .iter()
            .filter(|channel| self.has_unread(&channel.id, false))
            .count();
        let direct = self
            .direct_channels
            .iter()
            .filter(|channel| {
                matches!(channel.channel_type.as_str(), "D" | "G")
                    && self.has_unread(&channel.id, true)
            })
            .count();
        let threads = self
            .threads
            .threads
            .iter()
            .filter(|thread| self.is_thread_unread_visible(thread))
            .count();
        (channels, direct, threads)
    }

    pub fn favorites_unread_count(&self) -> usize {
        let channels = self
            .channels
            .iter()
            .filter(|channel| {
                self.is_favorite_channel(&channel.id) && self.has_unread(&channel.id, false)
            })
            .count();
        let direct = self
            .direct_channels
            .iter()
            .filter(|channel| {
                matches!(channel.channel_type.as_str(), "D" | "G")
                    && self.is_favorite_channel(&channel.id)
                    && self.has_unread(&channel.id, true)
            })
            .count();
        channels + direct
    }

    pub fn mark_current_channel_read(&mut self) -> Option<Action> {
        let channel_id = self.selected_channel.clone()?;
        let latest = self.posts.posts.last()?;
        let now = Instant::now();
        if !self.posts.viewing_latest_messages
            || !self.posts.latest_loaded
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
        if !self.window_active {
            return None;
        }
        let thread_id = self.thread.selected_thread.clone()?;

        self.thread.thread_channel_id.as_ref()?;
        if !self.thread.thread_viewing_latest {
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
            && self.thread.selected_thread.is_none()
            && let Some(channel_id) = self.selected_channel.as_deref()
        {
            self.unread.unread.remove(channel_id);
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
