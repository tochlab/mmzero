use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Deserializer};

use crate::mattermost::PAGE_SIZE;

/// Maximum length of a post message accepted over the WebSocket. Trimming
/// pathological messages at parse time bounds the cost of later rendering and
/// prevents an abusive message from exhausting memory or CPU.
pub(crate) const MAX_POST_MESSAGE_CHARS: usize = 100_000;

/// Mattermost serializes nil Go slices as `null` even when the field itself is
/// not omitted. Treat null exactly like a missing collection.
fn deserialize_default_on_null<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Team {
    pub id: String,
    #[serde(default, alias = "displayName")]
    pub display_name: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Channel {
    pub id: String,
    #[serde(default, alias = "displayName")]
    pub display_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub channel_type: String,
    #[serde(default)]
    pub last_post_at: i64,
    /// Newest post timestamp observed locally, used by the official client's
    /// recent-activity ordering when it is newer than the server's
    /// `last_post_at`. Unlike `last_post_at`, this is not serialized.
    #[serde(skip)]
    pub latest_post_at: i64,
    #[serde(default)]
    pub total_msg_count: i64,
    #[serde(default)]
    pub total_msg_count_root: Option<i64>,
    #[serde(skip)]
    pub peer_name: Option<String>,
    #[serde(skip)]
    pub member_names: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct ChannelUnread {
    #[serde(default)]
    pub msg_count: i64,
    #[serde(default)]
    pub mention_count: i64,
    #[serde(default)]
    pub last_viewed_at: i64,
    /// Unread messages including thread replies. The navigation badge uses
    /// [`Self::msg_count`] (root posts only), while the tray icon counts every
    /// message in a direct conversation.
    #[serde(default)]
    pub all_msg_count: i64,
    /// Whether membership system posts were already excluded from
    /// [`Self::msg_count`] for this snapshot.
    #[serde(default)]
    pub membership_filtered: bool,
}

impl ChannelUnread {
    pub fn is_unread(self) -> bool {
        self.msg_count > 0 || self.mention_count > 0
    }

    pub fn has_unread_all(self) -> bool {
        self.all_msg_count > 0 || self.mention_count > 0
    }
}

/// Counts real top-level messages newer than the read marker. Membership
/// system posts and the user's own posts do not count.
pub(crate) fn count_unread_root_posts(posts: &[Post], since: i64, current_user_id: &str) -> i64 {
    posts
        .iter()
        .filter(|post| {
            post.root_id.is_empty()
                && post.create_at > since
                && post.user_id != current_user_id
                && !post.is_membership_system_post()
        })
        .count() as i64
}

#[derive(Debug, Default)]
pub struct UnreadSnapshot {
    pub states: HashMap<String, ChannelUnread>,
    pub failed: HashSet<String>,
    /// Server answer for "any followed thread is unread" across all teams.
    /// `true`/`false` are authoritative; `None` means every team request failed,
    /// so the previous tray signal is kept.
    pub thread_unread: Option<bool>,
}

#[derive(Deserialize, Default)]
pub(crate) struct ChannelNotifyProps {
    #[serde(default)]
    pub(crate) mark_unread: String,
}

#[derive(Deserialize)]
pub(crate) struct ChannelMember {
    #[serde(default)]
    pub(crate) user_id: String,
    #[serde(default)]
    pub(crate) channel_id: String,
    #[serde(default)]
    pub(crate) msg_count: i64,
    #[serde(default)]
    pub(crate) msg_count_root: Option<i64>,
    #[serde(default)]
    pub(crate) mention_count: i64,
    #[serde(default)]
    pub(crate) mention_count_root: i64,
    #[serde(default)]
    pub(crate) last_viewed_at: i64,
    #[serde(default)]
    pub(crate) notify_props: ChannelNotifyProps,
}

/// Response of `GET /users/{id}/channels/{channel_id}/unread`. Unlike the
/// memberships endpoint this already reports unread counts, so only the root
/// counter is used here when the server provides it.
#[derive(Deserialize)]
pub(crate) struct ChannelUnreadResponse {
    #[serde(default)]
    pub(crate) msg_count: i64,
    #[serde(default)]
    pub(crate) msg_count_root: Option<i64>,
    #[serde(default)]
    pub(crate) mention_count: i64,
    #[serde(default)]
    pub(crate) mention_count_root: i64,
}

impl ChannelUnreadResponse {
    /// Root mentions are the channel-badge counter under collapsed threads.
    /// Servers that do not report root counters fall back to all mentions.
    pub(crate) fn channel_mention_count(&self) -> i64 {
        if self.msg_count_root.is_some() {
            self.mention_count_root
        } else {
            self.mention_count
        }
    }
}

impl Channel {
    /// Server timestamp used by mmzero's combined "All" tab.
    pub fn sort_timestamp(&self) -> i64 {
        self.last_post_at
    }

    /// Timestamp used by the official client's "Recent Activity" sorting:
    /// use the latest locally known post if it is newer than the server value.
    pub fn recent_activity_timestamp(&self) -> i64 {
        self.last_post_at.max(self.latest_post_at)
    }

    pub(crate) fn is_team_channel(&self) -> bool {
        matches!(self.channel_type.as_str(), "O" | "P")
    }

    pub(crate) fn peer_id(&self, current_user_id: &str) -> Option<&str> {
        self.name.split_once("__").and_then(|(first, second)| {
            if first == current_user_id {
                Some(second)
            } else if second == current_user_id {
                Some(first)
            } else {
                None
            }
        })
    }
}

/// The memberships endpoint reports `msg_count` as the channel's total message
/// count at the time of the last view (a watermark), not as the number of
/// unread messages. The real unread count is the difference between the
/// channel's current total and that watermark. Only root posts are counted:
/// replies live in threads and are surfaced separately, so a reply in a thread
/// the user does not follow must not mark the whole channel unread. Channels
/// configured to mark unread only on mentions report no message unread count,
/// like the server's unread endpoint does.
pub(crate) fn unread_count(total_msg_count: i64, viewed_msg_count: i64, mark_unread: &str) -> i64 {
    if mark_unread == "mention" {
        return 0;
    }
    total_msg_count.saturating_sub(viewed_msg_count).max(0)
}

/// File metadata attached to a post. Only the fields needed to render
/// attachments are kept; the server may send many more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct FileAttachment {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extension: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub width: i64,
    #[serde(default)]
    pub height: i64,
    #[serde(default)]
    pub has_preview_image: bool,
}

impl FileAttachment {
    /// Whether the client knows how to decode this file. SVG and documents are
    /// deliberately excluded: they are shown as ordinary attachments.
    pub fn is_displayable_image(&self) -> bool {
        let mime = self
            .mime_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if matches!(
            mime.as_str(),
            "image/jpeg"
                | "image/jpg"
                | "image/pjpeg"
                | "image/png"
                | "image/gif"
                | "image/webp"
                | "image/bmp"
                | "image/x-bmp"
                | "image/x-ms-bmp"
        ) {
            return true;
        }
        // Some old servers leave `mime_type` empty. The extension is a safe
        // fallback because the decoder still validates the actual contents.
        matches!(
            self.extension.trim().to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp"
        )
    }

    pub fn display_name(&self) -> &str {
        let name = self.name.trim();
        if name.is_empty() { "File" } else { name }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct PostMetadata {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub files: Vec<FileAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Post {
    pub id: String,
    pub user_id: String,
    #[serde(default)]
    pub channel_id: String,
    pub message: String,
    pub create_at: i64,
    #[serde(default)]
    pub root_id: String,
    #[serde(default)]
    pub reply_count: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub file_ids: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub metadata: PostMetadata,
    /// Mattermost post `type`. System join/leave messages carry a special
    /// type (for example `system_join_channel`).
    #[serde(default, rename = "type")]
    pub post_type: String,
    /// Author display name. A server (or a custom/plugin payload) may send it
    /// directly in the post JSON; when absent, the client resolves it from the
    /// user profile by `user_id`.
    #[serde(default)]
    pub username: String,
}

impl Post {
    /// Any Mattermost system post. These are generated by the server (join and
    /// leave notices, presence-like membership events, channel metadata
    /// changes, ...) and must not reorder conversations.
    pub fn is_system_post(&self) -> bool {
        self.post_type.starts_with("system_")
    }

    /// System messages about membership changes carry no actual content and
    /// must not count as unread or light up the unread indicator. Mattermost
    /// uses different types for a user joining/leaving and for being
    /// added/removed by somebody else, including the legacy combined types.
    pub fn is_membership_system_post(&self) -> bool {
        matches!(
            self.post_type.as_str(),
            "system_join_leave"
                | "system_add_remove"
                | "system_join_channel"
                | "system_guest_join_channel"
                | "system_leave_channel"
                | "system_add_to_channel"
                | "system_add_guest_to_chan"
                | "system_remove_from_channel"
                | "system_join_team"
                | "system_leave_team"
                | "system_add_to_team"
                | "system_remove_from_team"
        )
    }
}

#[derive(Debug, Clone)]
pub struct PostsPage {
    pub posts: Vec<Post>,
    /// Whether the server returned a full page, meaning older posts may exist.
    pub has_older: bool,
}

#[derive(Debug, Clone)]
pub struct ThreadPage {
    pub posts: Vec<Post>,
    pub has_older: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserThread {
    pub id: String,
    #[serde(default)]
    pub reply_count: i64,
    #[serde(default)]
    pub last_reply_at: i64,
    #[serde(default)]
    pub last_viewed_at: i64,
    #[serde(default)]
    pub unread_replies: i64,
    #[serde(default)]
    pub unread_mentions: i64,
    pub post: Post,
}

impl UserThread {
    pub fn is_unread(&self) -> bool {
        self.unread_replies > 0 || self.unread_mentions > 0
    }
}

#[derive(Debug, Default)]
pub struct ThreadsPage {
    pub threads: Vec<UserThread>,
    pub total: i64,
}

#[derive(Deserialize)]
pub(crate) struct ThreadsResponse {
    #[serde(default)]
    pub(crate) total: i64,
    #[serde(default)]
    pub(crate) total_unread_threads: i64,
    #[serde(default)]
    pub(crate) threads: Vec<UserThread>,
}

pub(crate) fn thread_page(mut posts: Vec<Post>, root_id: &str) -> ThreadPage {
    posts.sort_by_key(|post| post.create_at);
    posts.retain(|post| post.id != root_id);
    let has_older = posts.len() > PAGE_SIZE;
    if posts.len() > PAGE_SIZE {
        posts.drain(..posts.len() - PAGE_SIZE);
    }
    ThreadPage { posts, has_older }
}

#[derive(Deserialize)]
pub(crate) struct User {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) username: String,
    #[serde(default)]
    nickname: String,
    #[serde(default)]
    first_name: String,
    #[serde(default)]
    last_name: String,
}

impl User {
    pub(crate) fn display_name(&self) -> String {
        if !self.nickname.trim().is_empty() {
            self.nickname.trim().to_owned()
        } else {
            let full_name = format!("{} {}", self.first_name.trim(), self.last_name.trim());
            if !full_name.trim().is_empty() {
                full_name.trim().to_owned()
            } else if !self.username.trim().is_empty() {
                self.username.clone()
            } else {
                "Unknown user".to_owned()
            }
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct PostList {
    pub(crate) order: Vec<String>,
    posts: HashMap<String, Post>,
}

impl PostList {
    pub(crate) fn ordered_posts(self) -> Vec<Post> {
        let mut posts = self.posts;
        self.order
            .into_iter()
            .filter_map(|id| posts.remove(&id))
            .collect()
    }
}
