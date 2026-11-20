use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use serde::{Deserialize, Deserializer};

use crate::mattermost::PAGE_SIZE;

/// Maximum length of a post message accepted over the WebSocket. Trimming
/// pathological messages at parse time bounds the cost of later rendering and
/// prevents an abusive message from exhausting memory or CPU. Mattermost's own
/// default post limit is 16 383 characters, so 32 000 leaves a comfortable
/// margin while capping a single message at roughly 128 KiB of UTF-8.
pub(crate) const MAX_POST_MESSAGE_CHARS: usize = 32_000;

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
    pub id: SharedString,
    pub user_id: SharedString,
    #[serde(default)]
    pub channel_id: SharedString,
    pub message: SharedString,
    pub create_at: i64,
    #[serde(default)]
    pub root_id: SharedString,
    #[serde(default)]
    pub reply_count: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub file_ids: Vec<SharedString>,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub metadata: PostMetadata,
    /// Mattermost post `type`. System join/leave messages carry a special
    /// type (for example `system_join_channel`).
    #[serde(default, rename = "type")]
    pub post_type: String,
    /// Display names are shared with the ApiClient's bounded name cache, so
    /// retaining them on posts does not duplicate the underlying name bytes.
    #[serde(default)]
    pub username: SharedString,
}

/// A serde-compatible reference-counted string used by post data. The wrapper
/// preserves ergonomic comparisons and `as_str()` at existing call sites.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct SharedString(Arc<str>);

impl SharedString {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[cfg(test)]
    pub(crate) fn shares_storage_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn truncate_chars(&mut self, max_chars: usize) {
        if self.chars().count() > max_chars {
            *self = self.chars().take(max_chars).collect::<String>().into();
        }
    }
}

impl Deref for SharedString {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<str> for SharedString {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<String> for SharedString {
    fn from(value: String) -> Self {
        Self(Arc::from(value))
    }
}

impl From<&str> for SharedString {
    fn from(value: &str) -> Self {
        Self(Arc::from(value))
    }
}

impl From<&String> for SharedString {
    fn from(value: &String) -> Self {
        Self(Arc::from(value.as_str()))
    }
}

impl From<Arc<str>> for SharedString {
    fn from(value: Arc<str>) -> Self {
        Self(value)
    }
}

impl From<SharedString> for Arc<str> {
    fn from(value: SharedString) -> Self {
        value.0
    }
}

impl From<SharedString> for String {
    fn from(value: SharedString) -> Self {
        value.to_string()
    }
}

impl PartialEq<str> for SharedString {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for SharedString {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for SharedString {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<SharedString> for String {
    fn eq(&self, other: &SharedString) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<SharedString> for &str {
    fn eq(&self, other: &SharedString) -> bool {
        *self == other.as_str()
    }
}

/// Shares equal post identifiers within one decoded batch (a REST page of
/// history, or the thread-list roots). The pool is intentionally local to the
/// batch: it releases all identifiers with that batch, unlike a session-wide
/// interner that could grow indefinitely.
pub(crate) fn intern_posts<'a>(posts: impl IntoIterator<Item = &'a mut Post>) {
    let mut pool: HashMap<SharedString, SharedString> = HashMap::new();
    fn intern(value: &mut SharedString, pool: &mut HashMap<SharedString, SharedString>) {
        if let Some(shared) = pool.get(value) {
            *value = shared.clone();
        } else {
            pool.insert(value.clone(), value.clone());
        }
    }
    for post in posts {
        intern(&mut post.id, &mut pool);
        intern(&mut post.user_id, &mut pool);
        intern(&mut post.channel_id, &mut pool);
        intern(&mut post.root_id, &mut pool);
        for file_id in &mut post.file_ids {
            intern(file_id, &mut pool);
        }
    }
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
    #[serde(default)]
    position: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    locale: String,
    #[serde(default)]
    roles: String,
    #[serde(default)]
    auth_service: String,
    #[serde(default)]
    create_at: i64,
    #[serde(default)]
    update_at: i64,
    #[serde(default)]
    delete_at: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    timezone: Timezone,
    /// Mattermost stores custom statuses as a JSON string in `props.customStatus`.
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    props: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Timezone {
    #[serde(default, rename = "useAutomaticTimezone")]
    use_automatic: String,
    #[serde(default, rename = "manualTimezone")]
    manual: String,
    #[serde(default, rename = "automaticTimezone")]
    automatic: String,
}

impl Timezone {
    fn label(&self) -> String {
        let automatic = self.use_automatic.trim().eq_ignore_ascii_case("true");
        let preferred = if automatic {
            self.automatic.trim()
        } else {
            self.manual.trim()
        };
        if !preferred.is_empty() {
            return preferred.to_owned();
        }
        let fallback = if automatic {
            self.manual.trim()
        } else {
            self.automatic.trim()
        };
        fallback.to_owned()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct UserStatus {
    #[serde(default)]
    status: String,
    #[serde(default)]
    manual: bool,
    #[serde(default)]
    last_activity_at: i64,
    #[serde(default)]
    dnd_end_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionUser {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub first_name: String,
    pub last_name: String,
    pub nickname: String,
}

/// Everything the client knows about a user's profile. Fields that the server
/// hides (for example, an email address when privacy settings forbid sharing
/// it) arrive empty and are omitted by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub id: String,
    pub username: String,
    /// Preferred author label for message rows (full name, then username, then
    /// nickname), kept identical to how the message row renders the author.
    pub author_name: String,
    pub first_name: String,
    pub last_name: String,
    pub nickname: String,
    pub position: String,
    pub email: String,
    pub locale: String,
    pub roles: String,
    pub auth_service: String,
    pub create_at: i64,
    pub update_at: i64,
    pub delete_at: i64,
    pub timezone: String,
    pub status: Option<UserPresence>,
    pub custom_status: Option<CustomStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPresence {
    pub status: String,
    pub manual: bool,
    pub last_activity_at: i64,
    pub dnd_end_time: i64,
}

/// A custom status stored in the user's `props.customStatus` JSON value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct CustomStatus {
    #[serde(default)]
    pub emoji: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub expires_at: String,
}

impl User {
    /// Preferred author label for message rows: use the actual full name first,
    /// then the login username, and only use a nickname when both are missing.
    pub(crate) fn message_author_name(&self) -> String {
        let full_name = [self.first_name.trim(), self.last_name.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !full_name.is_empty() {
            full_name
        } else if !self.username.trim().is_empty() {
            self.username.trim().to_owned()
        } else if !self.nickname.trim().is_empty() {
            self.nickname.trim().to_owned()
        } else {
            "Unknown user".to_owned()
        }
    }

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

    pub(crate) fn into_mention_user(self) -> MentionUser {
        let display_name = self.display_name();
        MentionUser {
            id: self.id,
            username: self.username,
            display_name,
            first_name: self.first_name,
            last_name: self.last_name,
            nickname: self.nickname,
        }
    }

    pub(crate) fn into_user_profile(self, status: Option<UserStatus>) -> UserProfile {
        let author_name = self.message_author_name();
        let timezone = self.timezone.label();
        let custom_status = self
            .props
            .get("customStatus")
            .and_then(|value| {
                value
                    .as_str()
                    .and_then(|encoded| serde_json::from_str::<CustomStatus>(encoded).ok())
                    .or_else(|| serde_json::from_value::<CustomStatus>(value.clone()).ok())
            })
            .filter(|status| !status.emoji.trim().is_empty() || !status.text.trim().is_empty());
        UserProfile {
            id: self.id,
            username: self.username,
            author_name,
            first_name: self.first_name,
            last_name: self.last_name,
            nickname: self.nickname,
            position: self.position,
            email: self.email,
            locale: self.locale,
            roles: self.roles,
            auth_service: self.auth_service,
            create_at: self.create_at,
            update_at: self.update_at,
            delete_at: self.delete_at,
            timezone,
            status: status.map(|status| UserPresence {
                status: status.status,
                manual: status.manual,
                last_activity_at: status.last_activity_at,
                dnd_end_time: status.dnd_end_time,
            }),
            custom_status,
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
        let mut posts = self
            .order
            .into_iter()
            .filter_map(|id| posts.remove(&id))
            .collect::<Vec<_>>();
        intern_posts(posts.iter_mut());
        posts
    }
}
