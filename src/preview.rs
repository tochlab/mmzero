use std::collections::{HashMap, HashSet};

use crate::mattermost::Post;

/// Maximum number of characters kept in a [`CachedPreview`]. The navigation
/// list renders a single truncated line, so storing the full body would only
/// duplicate a potentially very large message in memory.
const MAX_PREVIEW_CHARS: usize = 256;

/// Cache of the "last message" preview shown under each conversation title.
///
/// Only root posts (no thread root) qualify, and an incoming post replaces the
/// cached one only when it is not older than it. `channel_id` is not part of a
/// preview itself; it is the map key.
#[derive(Clone)]
pub struct CachedPreview {
    pub post_id: String,
    pub create_at: i64,
    pub user_id: String,
    pub username: String,
    pub message: String,
}

impl CachedPreview {
    /// True when `post` may replace an existing preview in the cache for the
    /// same channel. Thread roots and strictly older posts never replace it.
    pub fn replaces(&self, incoming: &Self) -> bool {
        incoming.create_at >= self.create_at
    }
}

#[derive(Default)]
pub struct PreviewCache {
    by_channel: HashMap<String, CachedPreview>,
}

impl PreviewCache {
    pub fn insert(&mut self, channel_id: String, preview: CachedPreview) {
        if self
            .by_channel
            .get(&channel_id)
            .is_none_or(|current| current.replaces(&preview))
        {
            self.by_channel.insert(channel_id, preview);
        }
    }

    /// Record the preview carried by `post` for `channel_id`, skipping thread
    /// replies and system posts (join/leave and other presence-like notices),
    /// which are never shown as a conversation summary.
    pub fn record(&mut self, channel_id: &str, post: &Post) {
        if post.root_id.is_empty() && !post.is_system_post() {
            self.insert(
                channel_id.to_owned(),
                CachedPreview {
                    post_id: post.id.to_string(),
                    create_at: post.create_at,
                    user_id: post.user_id.to_string(),
                    username: post.username.to_string(),
                    message: truncate_preview(summary(post)),
                },
            );
        }
    }

    pub fn get(&self, channel_id: &str) -> Option<&CachedPreview> {
        self.by_channel.get(channel_id)
    }

    /// Remove the preview whose post was deleted.
    pub fn remove_post(&mut self, channel_id: &str, post_id: &str) {
        if self
            .by_channel
            .get(channel_id)
            .is_some_and(|preview| preview.post_id == post_id)
        {
            self.by_channel.remove(channel_id);
        }
    }

    /// Drop previews for channels that are no longer part of the session.
    pub fn retain_channels<'a>(&mut self, known: impl IntoIterator<Item = &'a str>) {
        let known: HashSet<&str> = known.into_iter().collect();
        self.by_channel
            .retain(|channel_id, _| known.contains(channel_id.as_str()));
    }

    pub fn clear(&mut self) {
        self.by_channel.clear();
    }
}

/// Truncates a message body to the preview budget, on a character boundary.
/// The list renders a single line, so the tail beyond [`MAX_PREVIEW_CHARS`] is
/// never shown and keeping it would only waste memory.
fn truncate_preview(message: &str) -> String {
    if message.chars().count() <= MAX_PREVIEW_CHARS {
        return message.to_owned();
    }
    message.chars().take(MAX_PREVIEW_CHARS).collect()
}

/// A conversation summary for posts without text. Image-only messages are very
/// common and would otherwise leave the navigation row without a preview.
/// Returns a borrowed message for text posts so per-frame navigation rows do
/// not clone potentially large message bodies.
pub(crate) fn summary(post: &Post) -> &str {
    if !post.message.trim().is_empty() {
        return &post.message;
    }
    if post
        .metadata
        .files
        .iter()
        .any(|file| file.is_displayable_image())
    {
        return "Image";
    }
    if !post.metadata.files.is_empty() || !post.file_ids.is_empty() {
        return "Attachment";
    }
    &post.message
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(post_id: &str, create_at: i64) -> CachedPreview {
        CachedPreview {
            post_id: post_id.to_owned(),
            create_at,
            user_id: String::new(),
            username: String::new(),
            message: String::new(),
        }
    }

    fn root_post(id: &str, create_at: i64) -> Post {
        let mut post = Post {
            id: id.to_owned().into(),
            user_id: String::new().into(),
            channel_id: String::new().into(),
            message: String::new().into(),
            create_at,
            root_id: String::new().into(),
            reply_count: 0,
            file_ids: Vec::new(),
            metadata: crate::mattermost::PostMetadata::default(),
            post_type: String::new(),
            username: String::new().into(),
        };
        post.root_id = "root".to_owned().into();
        post
    }

    fn regular_post(id: &str, create_at: i64) -> Post {
        Post {
            id: id.to_owned().into(),
            user_id: id.to_owned().into(),
            channel_id: String::new().into(),
            message: id.to_owned().into(),
            create_at,
            root_id: String::new().into(),
            reply_count: 0,
            file_ids: Vec::new(),
            metadata: crate::mattermost::PostMetadata::default(),
            post_type: String::new(),
            username: id.to_owned().into(),
        }
    }

    fn attachment_only_post(id: &str, mime_type: &str) -> Post {
        let mut post = regular_post(id, 10);
        post.message = "".into();
        post.metadata.files.push(crate::mattermost::FileAttachment {
            id: "file".to_owned(),
            name: "file".to_owned(),
            mime_type: mime_type.to_owned(),
            ..crate::mattermost::FileAttachment::default()
        });
        post
    }

    #[test]
    fn latest_preview_wins_over_older_history_results() {
        let mut cache = PreviewCache::default();
        cache.insert("channel".to_owned(), preview("new", 30));
        cache.record("channel", &regular_post("old", 20));
        assert_eq!(cache.get("channel").unwrap().post_id, "new");
    }

    #[test]
    fn newest_preview_replaces_an_older_one() {
        let mut cache = PreviewCache::default();
        cache.insert("c".to_owned(), preview("old", 10));
        cache.record("c", &regular_post("new", 11));
        assert_eq!(cache.get("c").unwrap().post_id, "new");
    }

    #[test]
    fn equal_timestamp_replaces_when_not_older() {
        let mut cache = PreviewCache::default();
        cache.insert("c".to_owned(), preview("old", 10));
        cache.record("c", &regular_post("new", 10));
        assert_eq!(cache.get("c").unwrap().post_id, "new");
    }

    #[test]
    fn system_posts_are_never_cached_as_preview() {
        let mut cache = PreviewCache::default();
        let mut post = regular_post("join", 50);
        post.post_type = "system_join_channel".to_owned();
        cache.record("c", &post);
        assert!(cache.get("c").is_none());
    }

    #[test]
    fn thread_roots_are_never_cached_as_preview() {
        let mut cache = PreviewCache::default();
        cache.record("c", &root_post("root", 50));
        assert!(cache.get("c").is_none());
    }

    #[test]
    fn missing_or_empty_channels_keep_their_own_entries() {
        let mut cache = PreviewCache::default();
        cache.insert("keep".to_owned(), preview("k", 5));
        cache.insert("drop".to_owned(), preview("d", 5));
        cache.retain_channels(["keep"]);
        assert!(cache.get("keep").is_some());
        assert!(cache.get("drop").is_none());
    }

    #[test]
    fn only_the_deleted_post_preview_is_removed() {
        let mut cache = PreviewCache::default();
        cache.insert("a".to_owned(), preview("p1", 5));
        cache.insert("b".to_owned(), preview("p2", 5));
        cache.remove_post("a", "p1");
        cache.remove_post("a", "missing");
        assert!(cache.get("a").is_none());
        assert_eq!(cache.get("b").unwrap().post_id, "p2");
    }

    #[test]
    fn attachment_only_posts_get_a_useful_preview() {
        let mut cache = PreviewCache::default();
        cache.record("image", &attachment_only_post("image", "image/png"));
        assert_eq!(cache.get("image").unwrap().message, "Image");

        cache.record("file", &attachment_only_post("file", "application/pdf"));
        assert_eq!(cache.get("file").unwrap().message, "Attachment");
    }

    #[test]
    fn text_takes_precedence_over_attachment_preview() {
        let mut cache = PreviewCache::default();
        let mut post = attachment_only_post("post", "image/png");
        post.message = "подпись".to_owned().into();
        cache.record("c", &post);
        assert_eq!(cache.get("c").unwrap().message, "подпись");
    }

    #[test]
    fn unresolved_file_ids_still_mark_the_post_as_an_attachment() {
        // Older servers and realtime payloads may only carry `file_ids` until
        // the metadata is hydrated. The row must not look empty meanwhile.
        let mut post = regular_post("post", 10);
        post.message = "".into();
        post.file_ids.push("file-id".into());
        assert_eq!(summary(&post), "Attachment");
    }

    #[test]
    fn preview_truncates_long_messages() {
        let mut cache = PreviewCache::default();
        let mut post = regular_post("post", 10);
        post.message = "x".repeat(MAX_PREVIEW_CHARS + 100).into();
        cache.record("c", &post);
        let message = &cache.get("c").unwrap().message;
        assert_eq!(message.chars().count(), MAX_PREVIEW_CHARS);
    }

    #[test]
    fn preview_keeps_short_messages_unchanged() {
        let mut cache = PreviewCache::default();
        cache.record("c", &regular_post("post", 10));
        assert_eq!(cache.get("c").unwrap().message, "post");
    }

    #[test]
    fn preview_truncates_on_a_character_boundary() {
        let mut cache = PreviewCache::default();
        let mut post = regular_post("post", 10);
        // 'ё' is two UTF-8 bytes, so a byte-slice truncation would panic here.
        post.message = "ё".repeat(MAX_PREVIEW_CHARS + 1).into();
        cache.record("c", &post);
        let message = &cache.get("c").unwrap().message;
        assert_eq!(message.chars().count(), MAX_PREVIEW_CHARS);
        assert!(message.chars().all(|c| c == 'ё'));
    }

    #[test]
    fn clear_empties_the_cache() {
        let mut cache = PreviewCache::default();
        cache.insert("a".to_owned(), preview("p", 5));
        cache.clear();
        assert!(cache.get("a").is_none());
    }
}
