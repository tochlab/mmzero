use super::*;

impl AppState {
    pub(crate) fn merge_refreshed_posts(&mut self, channel_id: &str, page: PostsPage) {
        let PostsPage {
            posts: refreshed,
            has_older,
        } = page;
        // Only root posts count towards the channel's recent-activity time;
        // thread replies live in threads and would otherwise reorder the
        // channel around activity that is not part of it.
        let newest_post = newest_post_at(&refreshed).filter(|timestamp| {
            refreshed
                .iter()
                .any(|post| post.root_id.is_empty() && post.create_at == *timestamp)
        });
        let newest_post_id = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .max_by_key(|post| post.create_at)
            .map(|post| post.id.clone());
        let refreshed_ids = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .map(|post| post.id.as_str())
            .collect::<HashSet<_>>();
        let window = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .map(|post| post.create_at)
            .fold(None, |window: Option<(i64, i64)>, create_at| {
                Some(match window {
                    Some((oldest, newest)) => (oldest.min(create_at), newest.max(create_at)),
                    None => (create_at, create_at),
                })
            });
        // The refresh contains the newest page. A post inside that page's time
        // window which is no longer returned was deleted on the server, so drop
        // it instead of keeping a phantom message until the channel is
        // reopened. When the page was not full the server returned the whole
        // history, so missing posts older than the window are gone too. Posts
        // newer than the window may have arrived while the request was in
        // flight and are never removed here.
        if let Some((oldest, newest)) = window {
            self.posts.posts.retain(|post| {
                post.create_at > newest
                    || refreshed_ids.contains(post.id.as_str())
                    || (has_older && post.create_at < oldest)
            });
        }

        for post in refreshed {
            if !post.root_id.is_empty() {
                continue;
            }
            if let Some(existing) = self
                .posts
                .posts
                .iter_mut()
                .find(|existing| existing.id == post.id)
            {
                // The server view is newer, but keep the list position until
                // the sort below runs. This also picks up reply counts.
                existing.message = post.message;
                existing.reply_count = post.reply_count;
                existing.username = post.username;
            } else {
                self.posts.posts.push(post);
            }
        }
        self.posts.posts.sort_by_key(|post| post.create_at);
        if self.posts.posts.len() > MAX_HISTORY_POSTS {
            let excess = self.posts.posts.len() - MAX_HISTORY_POSTS;
            self.posts.posts.drain(..excess);
            self.posts.can_load_older = false;
        }
        enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
        if let Some((timestamp, post_id)) = newest_post.zip(newest_post_id) {
            let newest_loaded_post_still_exists =
                self.posts.posts.iter().any(|post| post.id == post_id);
            if newest_loaded_post_still_exists {
                self.set_channel_latest_post_time(channel_id, Some(timestamp));
            }
        }
    }

    pub(crate) fn prepend_older_posts(&mut self, mut older_posts: Vec<Post>) {
        let returned = older_posts.len();
        let anchor = self.posts.posts.first().map(|post| post.id.to_string());
        older_posts.retain(|older| !self.posts.posts.iter().any(|loaded| loaded.id == older.id));
        let inserted = !older_posts.is_empty();
        older_posts.append(&mut self.posts.posts);
        self.posts.posts = older_posts;
        self.posts.posts.sort_by_key(|post| post.create_at);
        let overflow = self.posts.posts.len().saturating_sub(MAX_HISTORY_POSTS);
        if overflow > 0 {
            self.posts.posts.drain(..overflow);
            self.set_status("Local history limit reached");
        }
        enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
        self.posts.can_load_older =
            returned == PAGE_SIZE && self.posts.posts.len() < MAX_HISTORY_POSTS;
        if overflow == 0 {
            self.clear_status();
        }
        if inserted {
            self.posts.scroll_anchor_post_id = anchor;
        }
    }

    pub(crate) fn prepend_older_thread(&mut self, root_id: &str, page: ThreadPage) {
        self.thread.can_load_older_thread = page.has_older;
        let anchor = self
            .thread
            .thread_posts
            .first()
            .map(|post| post.id.to_string());
        let mut page = normalize_thread_page(root_id, page);
        page.posts.retain(|post| {
            !self
                .thread
                .thread_posts
                .iter()
                .any(|loaded| loaded.id == post.id)
        });
        let inserted = !page.posts.is_empty();
        page.posts.append(&mut self.thread.thread_posts);
        page.posts.sort_by_key(|post| post.create_at);
        let overflow = page.posts.len().saturating_sub(MAX_THREAD_POSTS);
        if overflow > 0 {
            page.posts.drain(..overflow);
            self.thread.can_load_older_thread = false;
            self.set_status("Local thread history limit reached");
        }
        enforce_text_budget(&mut page.posts, MAX_THREAD_TEXT_BYTES);
        self.thread.thread_posts = page.posts;
        if inserted {
            self.thread.thread_scroll_anchor_post_id = anchor;
        }
    }

    /// The server reports unread counts that include membership system
    /// messages. Such messages carry no real content, so once the channel
    /// history is loaded they are excluded from the local unread counters so
    /// they neither show a badge nor light up the tray icon. Snapshot filtering
    /// already did this for small unread windows; skip the subtraction then to
    /// avoid counting the same system posts twice.
    pub(crate) fn drop_membership_system_posts_from_unread(&mut self, channel_id: &str) {
        let Some(unread) = self.unread.unread.get(channel_id).copied() else {
            return;
        };
        if !unread.is_unread() || unread.membership_filtered {
            return;
        }
        let system = self
            .posts
            .posts
            .iter()
            .filter(|post| {
                post.create_at > unread.last_viewed_at && post.is_membership_system_post()
            })
            .count();
        if system == 0 {
            return;
        }
        if let Some(entry) = self.unread.unread.get_mut(channel_id) {
            entry.msg_count = entry.msg_count.saturating_sub(system as i64);
            entry.all_msg_count = entry.all_msg_count.saturating_sub(system as i64);
        }
    }

    pub(crate) fn apply_realtime_post(&mut self, post: Post, edited: bool) {
        let channel_id = post.channel_id.clone();
        let create_at = post.create_at;
        let root_id = post.root_id.clone();
        let is_root = root_id.is_empty();
        let is_own = self.current_user_id() == Some(post.user_id.as_str());
        let is_membership_system_post = post.is_membership_system_post();
        let active_channel = self.selected_channel.as_deref() == Some(channel_id.as_str());
        // The thread screen keeps its own copy of the root post, so edits have
        // to reach it even when the root is no longer in the channel history.
        if edited && is_root {
            if let Some(root) = self
                .thread
                .thread_root_post
                .as_mut()
                .filter(|root| root.id == post.id)
            {
                let reply_count = root.reply_count;
                *root = post.clone();
                root.reply_count = root.reply_count.max(reply_count);
            }
            if let Some(thread) = self
                .threads
                .threads
                .iter_mut()
                .find(|thread| thread.id == post.id)
            {
                thread.post = post.clone();
            }
        }
        if active_channel {
            if !post.root_id.is_empty() {
                if self.thread.selected_thread.as_deref() == Some(post.root_id.as_str()) {
                    if edited {
                        if let Some(existing) = self
                            .thread
                            .thread_posts
                            .iter_mut()
                            .find(|existing| existing.id == post.id)
                        {
                            *existing = post;
                        }
                    } else {
                        self.insert_reply(post);
                    }
                } else if !edited
                    && let Some(root) = self
                        .posts
                        .posts
                        .iter_mut()
                        .find(|root| root.id == post.root_id)
                {
                    root.reply_count += 1;
                }
            } else if edited {
                if let Some(existing) = self
                    .posts
                    .posts
                    .iter_mut()
                    .find(|existing| existing.id == post.id)
                {
                    let reply_count = existing.reply_count;
                    *existing = post;
                    existing.reply_count = existing.reply_count.max(reply_count);
                }
            } else {
                self.insert_root_post(post);
            }
        }
        let mut is_new_post = false;
        if let Some(channel) = self
            .channels
            .iter_mut()
            .chain(self.direct_channels.iter_mut())
            .find(|channel| channel.id == channel_id)
            && !edited
        {
            // A post that is not newer than the channel's last known post
            // is an echo of an existing message (for example a reaction
            // update), not a new message.
            is_new_post = create_at > channel.last_post_at.max(channel.latest_post_at);
            // A thread reply does not belong to a team channel: it lives in
            // the thread and must not move the channel's recent-activity
            // ordering. Direct conversations are the exception, where every
            // reply is still a message in that chat.
            if is_root || channel.channel_type == "D" {
                let previous_sort_time = channel.recent_activity_timestamp();
                channel.last_post_at = channel.last_post_at.max(create_at);
                // The official client's recent-activity sort considers
                // every top-level post, including system messages. Keep the
                // locally observed maximum because channel.last_post_at
                // from navigation refreshes can lag.
                if create_at > channel.latest_post_at {
                    channel.latest_post_at = create_at;
                }
                if previous_sort_time != channel.recent_activity_timestamp() {
                    self.rebuild_labels_and_sort();
                }
            }
        }
        // Only new root posts mark a channel unread, and the server does not
        // count the user's own posts as unread.
        // Replies belong to threads and are surfaced in the threads list, so a
        // reply in a thread the user does not follow must not light up the
        // whole channel. Direct messages are the exception: every message in a
        // DM, including a thread reply, is a message in that conversation.
        if !edited && !is_own && is_new_post && !is_membership_system_post {
            if is_root {
                self.note_unread_post(&channel_id, active_channel);
            } else if self.is_direct_channel(&channel_id) {
                self.note_direct_reply_unread(&channel_id, &root_id);
            }
        }
    }

    pub(crate) fn note_unread_post(&mut self, channel_id: &str, active_channel: bool) {
        // An open thread replaces the channel view, so a root message in the
        // selected channel is still unread even if the channel was scrolled to
        // the bottom before the thread was opened.
        if active_channel
            && self.window_active
            && self.thread.selected_thread.is_none()
            && self.posts.viewing_latest_messages
        {
            return;
        }
        if !self.is_known_channel(channel_id) {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();
        // The exact counters are reconciled by the next unread refresh. Until
        // then a local increment is enough to show the indicator.
        entry.msg_count = entry.msg_count.saturating_add(1);
        entry.all_msg_count = entry.all_msg_count.saturating_add(1);
    }

    /// A reply in a direct conversation is still a message in that chat. The
    /// channel badge stays root-only, but the tray icon counts it. Viewing the
    /// same thread at its latest reply means the message was already seen.
    pub(crate) fn note_direct_reply_unread(&mut self, channel_id: &str, root_id: &str) {
        if self.window_active
            && self.selected_channel.as_deref() == Some(channel_id)
            && self.thread.selected_thread.as_deref() == Some(root_id)
            && self.thread.thread_viewing_latest
        {
            return;
        }
        if !self.is_known_channel(channel_id) || !self.is_direct_channel(channel_id) {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();
        entry.all_msg_count = entry.all_msg_count.saturating_add(1);
    }

    pub(crate) fn insert_root_post(&mut self, post: Post) {
        if self
            .posts
            .posts
            .iter()
            .any(|existing| existing.id == post.id)
        {
            return;
        }
        self.posts.posts.push(post);
        self.posts.posts.sort_by_key(|post| post.create_at);
        if self.posts.posts.len() > MAX_HISTORY_POSTS {
            self.posts.posts.remove(0);
        }
        enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
    }

    pub(crate) fn insert_reply(&mut self, post: Post) {
        if self
            .thread
            .thread_posts
            .iter()
            .any(|existing| existing.id == post.id)
        {
            return;
        }
        let root_id = post.root_id.clone();
        self.thread.thread_posts.push(post);
        self.thread.thread_posts.sort_by_key(|post| post.create_at);
        if self.thread.thread_posts.len() > MAX_THREAD_POSTS {
            self.thread.thread_posts.remove(0);
        }
        enforce_text_budget(&mut self.thread.thread_posts, MAX_THREAD_TEXT_BYTES);
        if let Some(root) = self.posts.posts.iter_mut().find(|root| root.id == root_id) {
            root.reply_count += 1;
        }
        if let Some(root) = self
            .thread
            .thread_root_post
            .as_mut()
            .filter(|root| root.id == root_id)
        {
            root.reply_count += 1;
        }
    }

    pub(crate) fn apply_own_post(&mut self, post: Post) {
        let channel_id = post.channel_id.clone();
        let create_at = post.create_at;
        let is_root = post.root_id.is_empty();
        if !is_root {
            if self.selected_channel.as_deref() == Some(channel_id.as_str())
                && self.thread.selected_thread.as_deref() == Some(post.root_id.as_str())
            {
                self.insert_reply(post);
            }
        } else if self.selected_channel.as_deref() == Some(channel_id.as_str()) {
            self.insert_root_post(post);
            self.posts.jump_to_latest = true;
        }
        let mut order_changed = false;
        if let Some(channel) = self
            .channels
            .iter_mut()
            .chain(self.direct_channels.iter_mut())
            .find(|channel| channel.id == channel_id)
        {
            // A thread reply does not move a team channel's recent-activity
            // ordering; direct conversations still treat every reply as part.
            if is_root || channel.channel_type == "D" {
                let previous_sort_time = channel.recent_activity_timestamp();
                channel.last_post_at = channel.last_post_at.max(create_at);
                if create_at > channel.latest_post_at {
                    channel.latest_post_at = create_at;
                }
                order_changed = previous_sort_time != channel.recent_activity_timestamp();
            }
        }
        if order_changed {
            self.rebuild_labels_and_sort();
        }
    }

    pub(crate) fn remove_post(&mut self, post_id: &str, _channel_id: &str) {
        let root_id = self
            .thread
            .thread_posts
            .iter()
            .find(|post| post.id == post_id)
            .map(|post| post.root_id.clone());
        self.posts.posts.retain(|post| post.id != post_id);
        self.thread.thread_posts.retain(|post| post.id != post_id);
        // A deleted root also deletes its thread; otherwise the list keeps a
        // row that cannot be opened any more.
        let removed_thread = self
            .threads
            .threads
            .iter()
            .any(|thread| thread.id == post_id);
        if removed_thread {
            self.threads.threads.retain(|thread| thread.id != post_id);
            self.threads.threads_total = self.threads.threads_total.saturating_sub(1);
        }
        if self.thread.selected_thread.as_deref() == Some(post_id) {
            self.close_thread();
        }
        if let Some(root_id) = root_id {
            if let Some(root) = self.posts.posts.iter_mut().find(|post| post.id == root_id) {
                root.reply_count = root.reply_count.saturating_sub(1);
            }
            if let Some(root) = self
                .thread
                .thread_root_post
                .as_mut()
                .filter(|post| post.id == root_id)
            {
                root.reply_count = root.reply_count.saturating_sub(1);
            }
        }
    }
}

/// Drops the oldest posts until the combined `message` text fits `budget`.
/// Posts are sorted oldest-first, so trimming from the front keeps the newest
/// messages visible. Called after history grows so a handful of huge messages
/// cannot make rendering or copying unpredictable.
pub(crate) fn enforce_text_budget(posts: &mut Vec<Post>, budget: usize) {
    let mut total: usize = posts.iter().map(|post| post.message.len()).sum();
    while total > budget && !posts.is_empty() {
        total -= posts[0].message.len();
        posts.remove(0);
    }
}

pub fn normalize_thread_page(root_id: &str, page: ThreadPage) -> ThreadPage {
    let mut posts = page
        .posts
        .into_iter()
        .filter(|post| post.root_id == root_id && post.id != root_id)
        .collect::<Vec<_>>();
    posts.sort_by_key(|post| post.create_at);
    ThreadPage {
        posts,
        has_older: page.has_older,
    }
}
