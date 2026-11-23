use std::cmp::Reverse;

use super::*;

const MAX_PINNED_POSTS: usize = 200;

impl AppState {
    pub(crate) fn apply_pinned_posts(
        &mut self,
        generation: u64,
        channel_id: &str,
        result: Result<Vec<Post>, ApiError>,
    ) -> Vec<Action> {
        if generation != self.pinned.generation
            || self.pinned.channel_id.as_deref() != Some(channel_id)
        {
            return Vec::new();
        }
        self.pinned.loading = false;
        match result {
            Ok(mut posts) => {
                posts.sort_by_key(|post| Reverse(post.create_at));
                posts.truncate(MAX_PINNED_POSTS);
                self.pinned.posts = posts;
                self.pinned.loaded = true;
                self.pinned.failed = false;
                if self.pinned.posts.is_empty() {
                    self.pinned.open = false;
                }
                Vec::new()
            }
            Err(error) => {
                self.pinned.failed = true;
                if error.is_unauthorized() {
                    self.expire_session()
                } else {
                    self.set_error_status(format!("Could not load pinned messages: {error}"));
                    Vec::new()
                }
            }
        }
    }

    pub(crate) fn apply_post_window(
        &mut self,
        data_generation: u64,
        jump_generation: u64,
        channel_id: &str,
        post_id: &str,
        result: Result<PostWindow, ApiError>,
    ) -> Vec<Action> {
        if data_generation != self.data_generation
            || jump_generation != self.posts.jump_generation
            || self.selected_channel.as_deref() != Some(channel_id)
        {
            return Vec::new();
        }
        match result {
            Ok(window) => {
                let older_count = window.older.len();
                let mut posts = window.older;
                posts.push(window.target);
                posts.extend(window.newer);
                posts.sort_by_key(|post| post.create_at);
                posts.dedup_by(|left, right| left.id == right.id);
                enforce_text_budget(&mut posts, MAX_HISTORY_TEXT_BYTES);
                self.posts.posts = posts;
                self.posts.can_load_older = older_count >= PAGE_SIZE;
                self.posts.latest_loaded = false;
                self.posts.viewing_latest_messages = false;
                self.posts.jump_to_latest = false;
                self.posts.focus_post_id = Some(post_id.to_owned());
                self.posts.scroll_anchor_post_id = Some(post_id.to_owned());
                self.clear_status();
                Vec::new()
            }
            Err(error) => {
                if error.is_unauthorized() {
                    self.expire_session()
                } else {
                    self.set_error_status(format!("Could not load the message: {error}"));
                    Vec::new()
                }
            }
        }
    }

    pub(crate) fn set_post_pinned_local(&mut self, post_id: &str, pinned: bool) {
        for post in self
            .posts
            .posts
            .iter_mut()
            .chain(self.thread.thread_posts.iter_mut())
            .chain(self.thread.thread_root_post.iter_mut())
            .chain(self.pinned.posts.iter_mut())
        {
            if post.id == post_id {
                post.is_pinned = pinned;
            }
        }
        for thread in &mut self.threads.threads {
            if thread.post.id == post_id {
                thread.post.is_pinned = pinned;
            }
        }
        if !pinned {
            self.pinned.posts.retain(|post| post.id != post_id);
        }
    }
}
