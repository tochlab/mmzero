use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

use crate::mattermost::{PAGE_SIZE, UNKNOWN_USER};

pub(crate) const MAX_POST_MESSAGE_CHARS: usize = 32_000;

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

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Channel {
    pub id: String,
    #[serde(
        default,
        alias = "displayName",
        deserialize_with = "deserialize_default_on_null"
    )]
    pub display_name: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub name: String,
    #[serde(
        rename = "type",
        default,
        deserialize_with = "deserialize_default_on_null"
    )]
    pub channel_type: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub header: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub purpose: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub last_post_at: i64,
    #[serde(default)]
    pub last_root_post_at: Option<i64>,

    #[serde(skip)]
    pub latest_root_post_at: i64,
    #[serde(skip)]
    pub root_post_time_confirmed: bool,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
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

    #[serde(default)]
    pub membership_filtered: bool,
}

impl ChannelUnread {
    pub fn is_unread(self) -> bool {
        self.msg_count > 0 || self.mention_count > 0
    }
}

#[cfg(test)]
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

pub(crate) fn count_unread_posts(posts: &[Post], since: i64, current_user_id: &str) -> i64 {
    posts
        .iter()
        .filter(|post| {
            post.create_at > since
                && post.user_id != current_user_id
                && !post.is_membership_system_post()
        })
        .count() as i64
}

#[derive(Debug, Default)]
pub struct UnreadSnapshot {
    pub states: HashMap<String, ChannelUnread>,
    pub failed: HashSet<String>,
    pub membership_failed: HashSet<String>,
    pub muted: HashSet<String>,
    pub desktop: HashMap<String, String>,

    pub thread_unread: Option<bool>,
}

#[derive(Deserialize, Default)]
pub(crate) struct ChannelNotifyProps {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) mark_unread: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) desktop: String,
}

impl ChannelNotifyProps {
    pub(crate) fn is_muted(&self) -> bool {
        self.mark_unread == "mention"
    }
}

#[derive(Deserialize)]
pub(crate) struct ChannelMember {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) user_id: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) channel_id: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) msg_count: i64,
    #[serde(default)]
    pub(crate) msg_count_root: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) mention_count: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) mention_count_root: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) last_viewed_at: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) notify_props: ChannelNotifyProps,
}

#[derive(Deserialize)]
pub(crate) struct ChannelUnreadResponse {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) msg_count: i64,
    #[serde(default)]
    pub(crate) msg_count_root: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) mention_count: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) mention_count_root: i64,
}

impl ChannelUnreadResponse {
    pub(crate) fn channel_mention_count(&self) -> i64 {
        if self.msg_count_root.is_some() {
            self.mention_count_root
        } else {
            self.mention_count
        }
    }
}

impl Channel {
    pub(crate) fn server_root_post_at(&self) -> Option<i64> {
        match self.last_root_post_at {
            Some(timestamp) if timestamp > 0 => Some(timestamp),
            Some(0) if self.total_msg_count_root == Some(0) => Some(0),
            _ => None,
        }
    }

    pub fn root_activity_timestamp(&self) -> i64 {
        if let Some(server_root) = self.server_root_post_at() {
            server_root.max(self.latest_root_post_at)
        } else if self.root_post_time_confirmed {
            self.latest_root_post_at
        } else {
            self.last_post_at.max(self.latest_root_post_at)
        }
    }

    pub(crate) fn is_team_channel(&self) -> bool {
        matches!(self.channel_type.as_str(), "O" | "P")
    }

    pub fn is_direct(&self) -> bool {
        matches!(self.channel_type.as_str(), "D" | "G")
    }

    pub fn trimmed_header(&self) -> Option<&str> {
        let header = self.header.trim();
        (!header.is_empty()).then_some(header)
    }

    pub fn trimmed_purpose(&self) -> Option<&str> {
        let purpose = self.purpose.trim();
        (!purpose.is_empty()).then_some(purpose)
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

pub(crate) fn unread_count(total_msg_count: i64, viewed_msg_count: i64, mark_unread: &str) -> i64 {
    if mark_unread == "mention" {
        return 0;
    }
    total_msg_count.saturating_sub(viewed_msg_count).max(0)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct FileAttachment {
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub extension: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub mime_type: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub size: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub width: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub height: i64,
}

impl FileAttachment {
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
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub reactions: Vec<Reaction>,
}

const MAX_POST_ATTACHMENTS: usize = 20;
const MAX_ATTACHMENT_LINK_CHARS: usize = 4096;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostProps {
    pub attachments: Vec<MessageAttachment>,
}

impl<'de> Deserialize<'de> for PostProps {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let mut attachments =
            parse_nested::<Vec<MessageAttachment>>(Some(&value), "attachments").unwrap_or_default();
        attachments.truncate(MAX_POST_ATTACHMENTS);
        Ok(Self { attachments })
    }
}

pub(crate) fn parse_nested<T: serde::de::DeserializeOwned>(
    data: Option<&serde_json::Value>,
    key: &str,
) -> Option<T> {
    let value = data?.get(key)?;
    if let Some(serialized) = value.as_str() {
        serde_json::from_str(serialized).ok()
    } else {
        serde_json::from_value(value.clone()).ok()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct MessageAttachment {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub fallback: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub color: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub pretext: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub author_name: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub author_link: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub title: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub title_link: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub text: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub fields: Vec<MessageAttachmentField>,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub footer: SharedString,
    #[serde(default, deserialize_with = "deserialize_attachment_ts")]
    pub ts: Option<f64>,
}

fn deserialize_attachment_ts<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Number(value)) => value.as_f64().filter(|value| value.is_finite()),
        Some(serde_json::Value::String(value)) => value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite()),
        _ => None,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct MessageAttachmentField {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub title: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub value: SharedString,
}

const MAX_ATTACHMENT_FIELDS: usize = 20;

impl PostProps {
    pub(crate) fn clamp(&mut self) {
        for attachment in &mut self.attachments {
            clamp_plain_text(&mut attachment.color);
            clamp_plain_text(&mut attachment.author_link);
            clamp_plain_text(&mut attachment.title_link);
            clamp_attachment_text(&mut attachment.fallback);
            clamp_attachment_text(&mut attachment.pretext);
            clamp_attachment_text(&mut attachment.author_name);
            clamp_attachment_text(&mut attachment.title);
            clamp_attachment_text(&mut attachment.text);
            clamp_attachment_text(&mut attachment.footer);
            attachment.fields.truncate(MAX_ATTACHMENT_FIELDS);
            for field in &mut attachment.fields {
                clamp_attachment_text(&mut field.title);
                clamp_attachment_text(&mut field.value);
            }
        }
    }
}

fn clamp_attachment_text(text: &mut SharedString) {
    text.truncate_chars(MAX_POST_MESSAGE_CHARS);
}

fn clamp_plain_text(text: &mut String) {
    if text.chars().count() > MAX_ATTACHMENT_LINK_CHARS {
        *text = text.chars().take(MAX_ATTACHMENT_LINK_CHARS).collect();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reaction {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub user_id: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub post_id: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub emoji_name: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub create_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CustomEmoji {
    pub id: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Preference {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEmoji {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "usageCount")]
    pub usage_count: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Post {
    pub id: SharedString,
    pub user_id: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub channel_id: SharedString,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub message: SharedString,
    pub create_at: i64,
    #[serde(default)]
    pub edit_at: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub root_id: SharedString,
    #[serde(default)]
    pub reply_count: i64,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub file_ids: Vec<SharedString>,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub metadata: PostMetadata,
    #[serde(default)]
    pub props: PostProps,

    #[serde(
        default,
        rename = "type",
        deserialize_with = "deserialize_default_on_null"
    )]
    pub post_type: String,

    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub username: SharedString,
}

#[derive(Clone, Eq)]
pub struct SharedString(Arc<str>, u64);

impl SharedString {
    fn with_value(value: Arc<str>) -> Self {
        let hash = content_hash(&value);
        Self(value, hash)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[cfg(test)]
    pub(crate) fn content_hash(&self) -> u64 {
        self.1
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

fn content_hash(value: &str) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl Default for SharedString {
    fn default() -> Self {
        Self::from("")
    }
}

impl std::fmt::Debug for SharedString {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("SharedString")
            .field(&self.0)
            .finish()
    }
}

impl PartialEq for SharedString {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl std::hash::Hash for SharedString {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.1);
    }
}

impl<'de> Deserialize<'de> for SharedString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(Self::from(String::deserialize(deserializer)?))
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
        Self::with_value(Arc::from(value))
    }
}

impl From<&str> for SharedString {
    fn from(value: &str) -> Self {
        Self::with_value(Arc::from(value))
    }
}

impl From<&String> for SharedString {
    fn from(value: &String) -> Self {
        Self::with_value(Arc::from(value.as_str()))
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
    pub(crate) fn clamp_metadata(&mut self) {
        const MAX_POST_FILES: usize = 100;
        const MAX_POST_REACTIONS: usize = 1000;
        self.file_ids.truncate(MAX_POST_FILES);
        self.metadata.files.truncate(MAX_POST_FILES);
        self.metadata.reactions.truncate(MAX_POST_REACTIONS);
    }

    pub fn is_system_post(&self) -> bool {
        self.post_type.starts_with("system_")
    }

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
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub reply_count: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub last_reply_at: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub last_viewed_at: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub unread_replies: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub unread_mentions: i64,
    pub post: Post,
    #[serde(skip)]
    pub last_reply: Option<Post>,
}

impl UserThread {
    pub fn is_unread(&self) -> bool {
        self.unread_replies > 0 || self.unread_mentions > 0
    }

    pub(crate) fn is_unread_for(&self, muted_channels: &HashSet<String>) -> bool {
        self.unread_mentions > 0
            || (self.is_unread() && !muted_channels.contains(self.post.channel_id.as_str()))
    }
}

#[derive(Debug, Default)]
pub struct ThreadsPage {
    pub threads: Vec<UserThread>,
    pub total: i64,
}

#[derive(Deserialize)]
pub(crate) struct ThreadsResponse {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) total: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) total_unread_threads: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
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

    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    props: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Timezone {
    #[serde(
        default,
        rename = "useAutomaticTimezone",
        deserialize_with = "deserialize_default_on_null"
    )]
    use_automatic: String,
    #[serde(
        default,
        rename = "manualTimezone",
        deserialize_with = "deserialize_default_on_null"
    )]
    manual: String,
    #[serde(
        default,
        rename = "automaticTimezone",
        deserialize_with = "deserialize_default_on_null"
    )]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceStatus {
    Online,
    Away,
    Dnd,
    Offline,
    OutOfOffice,
    Unknown,
}

impl PresenceStatus {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "online" => Self::Online,
            "away" => Self::Away,
            "dnd" => Self::Dnd,
            "offline" => Self::Offline,
            "ooo" => Self::OutOfOffice,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct UserStatus {
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    pub(crate) user_id: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    status: String,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    manual: bool,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    last_activity_at: i64,
    #[serde(default, deserialize_with = "deserialize_default_on_null")]
    dnd_end_time: i64,
}

impl UserStatus {
    pub(crate) fn presence_status(&self) -> PresenceStatus {
        PresenceStatus::parse(&self.status)
    }

    pub(crate) fn dnd_end_time(&self) -> i64 {
        self.dnd_end_time
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnStatus {
    pub presence: PresenceStatus,
    pub dnd_end_time: i64,
    pub custom_status: Option<CustomStatus>,
}

impl Default for OwnStatus {
    fn default() -> Self {
        Self {
            presence: PresenceStatus::Unknown,
            dnd_end_time: 0,
            custom_status: None,
        }
    }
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

impl MentionUser {
    pub fn full_name(&self) -> String {
        compose_user_name(
            &self.first_name,
            &self.last_name,
            &self.username,
            &self.nickname,
        )
    }
}

fn compose_full_name(first_name: &str, last_name: &str) -> String {
    [first_name.trim(), last_name.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn compose_user_name(first_name: &str, last_name: &str, username: &str, nickname: &str) -> String {
    let full_name = compose_full_name(first_name, last_name);
    if !full_name.is_empty() {
        full_name
    } else if !username.trim().is_empty() {
        username.trim().to_owned()
    } else if !nickname.trim().is_empty() {
        nickname.trim().to_owned()
    } else {
        UNKNOWN_USER.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub id: String,
    pub username: String,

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

impl UserProfile {
    pub fn full_name(&self) -> String {
        compose_full_name(&self.first_name, &self.last_name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPresence {
    pub status: String,
    pub manual: bool,
    pub last_activity_at: i64,
    pub dnd_end_time: i64,
}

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
    pub(crate) fn is_deactivated(&self) -> bool {
        self.delete_at > 0
    }

    pub(crate) fn custom_status(&self) -> Option<CustomStatus> {
        self.props
            .get("customStatus")
            .and_then(|value| {
                value
                    .as_str()
                    .and_then(|encoded| serde_json::from_str::<CustomStatus>(encoded).ok())
                    .or_else(|| serde_json::from_value::<CustomStatus>(value.clone()).ok())
            })
            .filter(|status| !status.emoji.trim().is_empty() || !status.text.trim().is_empty())
    }

    pub(crate) fn message_author_name(&self) -> String {
        compose_user_name(
            &self.first_name,
            &self.last_name,
            &self.username,
            &self.nickname,
        )
    }

    pub(crate) fn into_mention_user(self) -> MentionUser {
        let display_name = self.message_author_name();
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
        let custom_status = self.custom_status();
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
