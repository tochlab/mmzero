use std::collections::{HashMap, HashSet};

use crate::mattermost::Post;

const MAX_PREVIEW_CHARS: usize = 256;

#[derive(Clone)]
pub struct CachedPreview {
    pub post_id: String,
    pub create_at: i64,
    pub user_id: String,
    pub username: String,
    pub message: String,
}

impl CachedPreview {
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

    pub fn remove_post(&mut self, channel_id: &str, post_id: &str) {
        if self
            .by_channel
            .get(channel_id)
            .is_some_and(|preview| preview.post_id == post_id)
        {
            self.by_channel.remove(channel_id);
        }
    }

    pub fn retain_channels<'a>(&mut self, known: impl IntoIterator<Item = &'a str>) {
        let known: HashSet<&str> = known.into_iter().collect();
        self.by_channel
            .retain(|channel_id, _| known.contains(channel_id.as_str()));
    }

    pub fn clear(&mut self) {
        self.by_channel.clear();
    }
}

pub(crate) fn truncate(message: &str, max_chars: usize) -> String {
    message.chars().take(max_chars).collect()
}

pub(crate) fn truncate_with_ellipsis(message: &str, max_chars: usize) -> String {
    let mut preview = truncate(message, max_chars);
    if message.chars().count() > max_chars {
        preview.push('…');
    }
    preview
}

pub(crate) fn first_line(message: &str, max_chars: usize) -> String {
    let line = message
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    truncate_with_ellipsis(line, max_chars)
}

fn truncate_preview(message: &str) -> String {
    truncate(message, MAX_PREVIEW_CHARS)
}

pub(crate) fn summary(post: &Post) -> &str {
    if !post.message.trim().is_empty() {
        return &post.message;
    }
    if let Some(attachment) = post.props.attachments.first() {
        if !attachment.fallback.trim().is_empty() {
            return &attachment.fallback;
        }
        if !attachment.title.trim().is_empty() {
            return &attachment.title;
        }
        if !attachment.text.trim().is_empty() {
            return &attachment.text;
        }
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
#[path = "tests/preview.rs"]
mod tests;
