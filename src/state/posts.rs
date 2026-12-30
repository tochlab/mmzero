use super::*;

fn retain_refreshed_window<'a>(
    existing: &mut Vec<Post>,
    refreshed: impl Iterator<Item = &'a Post>,
    has_older: bool,
    floor: i64,
) {
    let refreshed = refreshed.collect::<Vec<_>>();
    let refreshed_ids = refreshed
        .iter()
        .map(|post| post.id.as_str())
        .collect::<HashSet<_>>();
    let window = refreshed.iter().map(|post| post.create_at).fold(
        None,
        |window: Option<(i64, i64)>, create_at| {
            Some(match window {
                Some((oldest, newest)) => (oldest.min(create_at), newest.max(create_at)),
                None => (create_at, create_at),
            })
        },
    );
    if let Some((oldest, newest)) = window {
        existing.retain(|post| {
            post.create_at > newest
                || refreshed_ids.contains(post.id.as_str())
                || (has_older && post.create_at < oldest)
        });
    } else {
        existing.retain(|post| post.create_at > floor);
    }
}

impl PostsState {
    pub(crate) fn remember_deleted(&mut self, post_id: &str) -> bool {
        self.deleted_posts.remember(post_id)
    }

    pub(crate) fn remember_counted_reply(&mut self, post_id: &str) -> bool {
        self.counted_replies.remember(post_id)
    }
}

impl AppState {
    pub(crate) fn is_post_deleted(&self, post_id: &str) -> bool {
        self.posts.deleted_posts.contains(post_id)
    }

    pub(crate) fn retain_refreshed_thread_posts(&mut self, refreshed: &[Post], has_older: bool) {
        let floor = self.thread.thread_refresh_floor;
        retain_refreshed_window(
            &mut self.thread.thread_posts,
            refreshed.iter(),
            has_older,
            floor,
        );
    }

    pub(crate) fn merge_refreshed_posts(&mut self, channel_id: &str, page: PostsPage) {
        let floor = self.posts.refresh_floor;
        let PostsPage {
            posts: mut refreshed,
            has_older,
        } = page;
        let deleted = &self.posts.deleted_posts;
        refreshed.retain(|post| !deleted.contains(post.id.as_str()));

        let newest_post = newest_root_post_at(&refreshed);
        let newest_post_id = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .max_by_key(|post| post.create_at)
            .map(|post| post.id.clone());
        if refreshed.is_empty() || refreshed.iter().any(|post| post.root_id.is_empty()) {
            retain_refreshed_window(
                &mut self.posts.posts,
                refreshed.iter().filter(|post| post.root_id.is_empty()),
                has_older,
                floor,
            );
        }

        let reactions_are_stable = self.pending_reactions.is_empty();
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
                existing.message = post.message;
                existing.edit_at = post.edit_at;
                existing.reply_count = post.reply_count;
                existing.is_pinned = post.is_pinned;
                existing.username = post.username;
                existing.props = post.props;
                if !post.metadata.files.is_empty() {
                    existing.metadata.files = post.metadata.files;
                }
                if reactions_are_stable {
                    existing.metadata.reactions = post.metadata.reactions;
                }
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
                self.set_channel_latest_root_post_time(channel_id, Some(timestamp));
            }
        }
    }

    pub(crate) fn prepend_older_posts(&mut self, mut older_posts: Vec<Post>) {
        let deleted = &self.posts.deleted_posts;
        older_posts.retain(|post| !deleted.contains(post.id.as_str()));
        let anchor = self.posts.posts.first().map(|post| post.id.to_string());
        let merged = merge_older(
            &mut self.posts.posts,
            older_posts,
            MAX_HISTORY_POSTS,
            MAX_HISTORY_TEXT_BYTES,
        );
        if merged.overflow > 0 {
            self.set_status("Local history limit reached");
        }
        self.posts.can_load_older = merged.returned == PAGE_SIZE
            && merged.inserted
            && self.posts.posts.len() < MAX_HISTORY_POSTS;
        if merged.overflow == 0 {
            self.clear_status();
        }
        if merged.inserted {
            self.posts.scroll_anchor_post_id = anchor;
        }
    }

    pub(crate) fn prepend_older_thread(&mut self, mut page: ThreadPage) {
        let deleted = &self.posts.deleted_posts;
        page.posts
            .retain(|post| !deleted.contains(post.id.as_str()));
        let anchor = self
            .thread
            .thread_posts
            .first()
            .map(|post| post.id.to_string());
        let merged = merge_older(
            &mut self.thread.thread_posts,
            page.posts,
            MAX_THREAD_POSTS,
            MAX_THREAD_TEXT_BYTES,
        );
        for post in &self.thread.thread_posts {
            self.posts.counted_replies.remember(post.id.as_str());
        }
        self.thread.can_load_older_thread =
            page.has_older && merged.overflow == 0 && merged.inserted;
        if merged.overflow > 0 {
            self.set_status("Local thread history limit reached");
        }
        if merged.inserted {
            self.thread.thread_scroll_anchor_post_id = anchor;
        }
    }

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
            entry.membership_filtered = true;
        }
    }

    pub(crate) fn apply_realtime_post(&mut self, post: Post, edited: bool) {
        if self.posts.deleted_posts.contains(post.id.as_str()) {
            return;
        }
        self.remember_own_thread_post(&post);
        let channel_id = post.channel_id.clone();
        let create_at = post.create_at;
        let root_id = post.root_id.clone();
        let is_root = root_id.is_empty();
        let is_own = self.current_user_id() == Some(post.user_id.as_str());
        let is_membership_system_post = post.is_membership_system_post();
        let active_channel = self.selected_channel.as_deref() == Some(channel_id.as_str());
        let already_known = self.post_copy(post.id.as_str()).is_some();
        let reply_timestamp = if is_root {
            0
        } else {
            self.thread_notification_timestamp(&root_id)
        };
        let mentions_me = !edited
            && !is_own
            && !post.is_system_post()
            && is_root
            && self.post_mentions_me(&post, root_id.as_str());
        let notification_candidate =
            (self.notification_prefs.enabled && !edited && !is_own && !post.is_system_post())
                .then(|| self.build_notification_candidate(&post, is_root));

        if !edited && !is_root {
            self.note_thread_reply_activity(&root_id, &post);
        }
        if edited {
            self.apply_post_edit(&post);
        } else if active_channel {
            if !post.root_id.is_empty() {
                if self.thread.selected_thread.as_deref() == Some(post.root_id.as_str()) {
                    self.insert_reply(post);
                } else if !already_known {
                    self.add_reply_to_root(post.id.as_str(), post.root_id.as_str());
                }
            } else if self.posts.latest_loaded {
                self.insert_root_post(post);
            }
        }
        let is_new_post = if edited {
            false
        } else {
            self.note_channel_activity(&channel_id, create_at, is_root)
        };

        if !edited && !is_own && is_new_post && !is_membership_system_post && is_root {
            self.note_unread_post(&channel_id, active_channel, mentions_me);
        }
        if let Some(candidate) = notification_candidate {
            let new_for_notification = !already_known
                && if is_root {
                    is_new_post
                } else {
                    create_at > reply_timestamp
                };
            self.enqueue_notification(candidate, new_for_notification);
        }
    }

    pub(crate) fn insert_root_post(&mut self, post: Post) {
        if self.posts.deleted_posts.contains(post.id.as_str()) {
            return;
        }
        insert_post_sorted(
            &mut self.posts.posts,
            post,
            MAX_HISTORY_POSTS,
            MAX_HISTORY_TEXT_BYTES,
        );
    }

    pub(crate) fn insert_reply(&mut self, post: Post) {
        if self.posts.deleted_posts.contains(post.id.as_str()) {
            return;
        }
        let post_id = post.id.to_string();
        let root_id = post.root_id.to_string();
        if insert_post_sorted(
            &mut self.thread.thread_posts,
            post,
            MAX_THREAD_POSTS,
            MAX_THREAD_TEXT_BYTES,
        ) {
            self.add_reply_to_root(&post_id, &root_id);
        }
    }

    fn add_reply_to_root(&mut self, post_id: &str, root_id: &str) {
        if !self.posts.counted_replies.remember(post_id) {
            return;
        }
        self.for_each_post_copy_mut(root_id, |root| root.reply_count += 1);
    }

    pub(crate) fn apply_own_post(&mut self, post: Post) {
        if self.posts.deleted_posts.contains(post.id.as_str()) {
            return;
        }
        self.remember_own_thread_post(&post);
        let channel_id = post.channel_id.clone();
        let create_at = post.create_at;
        let root_id = post.root_id.clone();
        let is_root = root_id.is_empty();
        let thread_id = if is_root {
            post.id.to_string()
        } else {
            root_id.to_string()
        };
        self.threads.followed_threads.insert(thread_id);
        if !is_root {
            self.note_thread_reply_activity(&root_id, &post);
            if self.selected_channel.as_deref() == Some(channel_id.as_str())
                && self.thread.selected_thread.as_deref() == Some(root_id.as_str())
            {
                self.insert_reply(post);
            } else {
                self.add_reply_to_root(post.id.as_str(), &root_id);
            }
        } else if self.selected_channel.as_deref() == Some(channel_id.as_str())
            && self.posts.latest_loaded
        {
            self.insert_root_post(post);
            self.posts.jump_to_latest = true;
        }
        self.note_channel_activity(&channel_id, create_at, is_root);
    }

    fn note_thread_reply_activity(&mut self, root_id: &str, post: &Post) {
        let create_at = post.create_at;
        if self.thread.selected_thread.as_deref() == Some(root_id) {
            self.thread.thread_last_reply_at = self.thread.thread_last_reply_at.max(create_at);
        }
        if let Some(thread) = self
            .threads
            .threads
            .iter_mut()
            .find(|thread| thread.id == root_id)
        {
            thread.last_reply_at = thread.last_reply_at.max(create_at);
            if thread
                .last_reply
                .as_ref()
                .is_none_or(|reply| post.create_at >= reply.create_at)
            {
                thread.last_reply = Some(post.clone());
            }
        }
    }

    fn note_channel_activity(&mut self, channel_id: &str, create_at: i64, is_root: bool) -> bool {
        if !is_root {
            return false;
        }
        let previous_sort_time = self
            .channels
            .iter()
            .chain(self.direct_channels.iter())
            .chain(self.open_tab_channels.values())
            .filter(|channel| channel.id == channel_id)
            .map(Channel::root_activity_timestamp)
            .max();
        let mut order_changed = false;
        self.for_each_channel_copy_mut(channel_id, |channel| {
            let before = channel.root_activity_timestamp();
            channel.last_post_at = channel.last_post_at.max(create_at);
            if create_at > channel.latest_root_post_at {
                channel.latest_root_post_at = create_at;
            }
            order_changed |= before != channel.root_activity_timestamp();
        });
        if order_changed {
            self.resort_channels();
        }
        previous_sort_time.is_some_and(|previous| create_at > previous)
    }

    pub(crate) fn has_own_reaction(&self, post_id: &str, emoji_name: &str) -> bool {
        let Some(user_id) = self.current_user_id() else {
            return false;
        };
        self.any_post_copy(post_id, |post| {
            post.metadata
                .reactions
                .iter()
                .any(|reaction| reaction.user_id == user_id && reaction.emoji_name == emoji_name)
        })
    }

    pub(crate) fn for_each_post_copy_mut(
        &mut self,
        post_id: &str,
        mut apply: impl FnMut(&mut Post),
    ) {
        for post in self
            .posts
            .posts
            .iter_mut()
            .filter(|post| post.id == post_id)
        {
            apply(post);
        }
        for post in self
            .thread
            .thread_posts
            .iter_mut()
            .filter(|post| post.id == post_id)
        {
            apply(post);
        }
        if let Some(root) = self
            .thread
            .thread_root_post
            .as_mut()
            .filter(|post| post.id == post_id)
        {
            apply(root);
        }
        for post in self
            .pinned
            .posts
            .iter_mut()
            .filter(|post| post.id == post_id)
        {
            apply(post);
        }
        for thread in self
            .threads
            .threads
            .iter_mut()
            .filter(|thread| thread.post.id == post_id)
        {
            apply(&mut thread.post);
        }
        for thread in &mut self.threads.threads {
            if let Some(reply) = thread
                .last_reply
                .as_mut()
                .filter(|reply| reply.id == post_id)
            {
                apply(reply);
            }
        }
    }

    pub(crate) fn any_post_copy(&self, post_id: &str, predicate: impl Fn(&Post) -> bool) -> bool {
        self.posts
            .posts
            .iter()
            .filter(|post| post.id == post_id)
            .any(&predicate)
            || self
                .thread
                .thread_posts
                .iter()
                .filter(|post| post.id == post_id)
                .any(&predicate)
            || self
                .thread
                .thread_root_post
                .as_ref()
                .filter(|post| post.id == post_id)
                .is_some_and(&predicate)
            || self
                .pinned
                .posts
                .iter()
                .filter(|post| post.id == post_id)
                .any(&predicate)
            || self
                .threads
                .threads
                .iter()
                .filter(|thread| thread.post.id == post_id)
                .any(|thread| predicate(&thread.post))
            || self.threads.threads.iter().any(|thread| {
                thread
                    .last_reply
                    .as_ref()
                    .filter(|reply| reply.id == post_id)
                    .is_some_and(&predicate)
            })
    }

    pub(crate) fn post_copy(&self, post_id: &str) -> Option<&Post> {
        self.thread
            .thread_root_post
            .as_ref()
            .filter(|post| post.id == post_id)
            .or_else(|| self.posts.posts.iter().find(|post| post.id == post_id))
            .or_else(|| {
                self.thread
                    .thread_posts
                    .iter()
                    .find(|post| post.id == post_id)
            })
            .or_else(|| self.pinned.posts.iter().find(|post| post.id == post_id))
            .or_else(|| {
                self.threads
                    .threads
                    .iter()
                    .find(|thread| thread.post.id == post_id)
                    .map(|thread| &thread.post)
            })
            .or_else(|| {
                self.threads.threads.iter().find_map(|thread| {
                    thread
                        .last_reply
                        .as_ref()
                        .filter(|reply| reply.id == post_id)
                })
            })
    }

    pub(crate) fn post_root_id(&self, post_id: &str) -> Option<String> {
        self.post_copy(post_id)
            .map(|post| post.root_id.to_string())
            .filter(|root_id| !root_id.is_empty() && root_id != post_id)
    }

    pub(crate) fn apply_post_edit(&mut self, post: &Post) {
        self.for_each_post_copy_mut(&post.id, |existing| {
            if post.edit_at >= existing.edit_at {
                existing.message = post.message.clone();
                existing.is_pinned = post.is_pinned;
                existing.edit_at = post.edit_at;
                existing.props = post.props.clone();
            }
        });
    }

    pub(crate) fn apply_reaction(&mut self, reaction: &Reaction, added: bool) -> bool {
        let mut changed = false;
        self.for_each_post_copy_mut(&reaction.post_id, |post| {
            let existing = post.metadata.reactions.iter().position(|current| {
                current.user_id == reaction.user_id && current.emoji_name == reaction.emoji_name
            });
            if added {
                if existing.is_none() {
                    post.metadata.reactions.push(reaction.clone());
                    changed = true;
                }
            } else if let Some(index) = existing {
                post.metadata.reactions.remove(index);
                changed = true;
            }
        });
        changed
    }

    pub(crate) fn remove_post(&mut self, post_id: &str, root_id: Option<&str>) {
        if !self.posts.deleted_posts.remember(post_id) {
            return;
        }
        let root_id = self
            .thread
            .thread_posts
            .iter()
            .find(|post| post.id == post_id)
            .map(|post| post.root_id.to_string())
            .or_else(|| {
                root_id
                    .filter(|root_id| !root_id.is_empty() && *root_id != post_id)
                    .map(str::to_owned)
            });
        self.posts.posts.retain(|post| post.id != post_id);
        self.thread.thread_posts.retain(|post| post.id != post_id);
        self.pinned.posts.retain(|post| post.id != post_id);
        for thread in &mut self.threads.threads {
            if thread
                .last_reply
                .as_ref()
                .is_some_and(|reply| reply.id == post_id)
            {
                thread.last_reply = None;
            }
        }

        let removed_thread = self
            .threads
            .threads
            .iter()
            .any(|thread| thread.id == post_id);
        if removed_thread {
            self.threads.threads.retain(|thread| thread.id != post_id);
        }
        if self.thread.selected_thread.as_deref() == Some(post_id) {
            self.close_thread();
        }
        if let Some(root_id) = root_id {
            self.for_each_post_copy_mut(&root_id, |root| {
                root.reply_count = root.reply_count.saturating_sub(1);
            });
        }
    }
}

pub(crate) fn merge_loaded_posts(
    current: Vec<Post>,
    incoming: Vec<Post>,
    max: usize,
    budget: usize,
) -> Vec<Post> {
    let incoming_ids = incoming
        .iter()
        .map(|post| post.id.as_str())
        .collect::<HashSet<_>>();
    let mut merged = current
        .into_iter()
        .filter(|post| !incoming_ids.contains(post.id.as_str()))
        .collect::<Vec<_>>();
    merged.extend(incoming);
    sort_truncate_and_budget(&mut merged, max, budget);
    merged
}

struct OlderMerge {
    returned: usize,
    inserted: bool,
    overflow: usize,
}

fn merge_older(
    target: &mut Vec<Post>,
    mut older: Vec<Post>,
    max: usize,
    budget: usize,
) -> OlderMerge {
    let returned = older.len();
    let previous_first = target.first().map(|post| post.id.clone());
    older.retain(|older| !target.iter().any(|loaded| loaded.id == older.id));
    older.append(target);
    let overflow = sort_truncate_and_budget(&mut older, max, budget);
    let inserted = older.first().map(|post| post.id.clone()) != previous_first;
    *target = older;
    OlderMerge {
        returned,
        inserted,
        overflow,
    }
}

fn insert_post_sorted(posts: &mut Vec<Post>, post: Post, max: usize, budget: usize) -> bool {
    if posts.iter().any(|existing| existing.id == post.id) {
        return false;
    }
    posts.push(post);
    sort_truncate_and_budget(posts, max, budget);
    true
}

fn sort_truncate_and_budget(posts: &mut Vec<Post>, max: usize, budget: usize) -> usize {
    posts.sort_by_key(|post| post.create_at);
    let overflow = posts.len().saturating_sub(max);
    if overflow > 0 {
        posts.drain(..overflow);
    }
    enforce_text_budget(posts, budget);
    overflow
}

pub(crate) fn enforce_text_budget(posts: &mut Vec<Post>, budget: usize) {
    let mut total: usize = posts.iter().map(|post| post.message.len()).sum();
    while total > budget && !posts.is_empty() {
        total -= posts[0].message.len();
        posts.remove(0);
    }
}
