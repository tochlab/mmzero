use super::*;

pub(crate) const MAX_PENDING_NOTIFICATIONS: usize = 32;

const MAX_NOTIFICATION_BODY_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotificationLevel {
    #[default]
    Default,
    All,
    Mention,
    None,
}

impl NotificationLevel {
    pub fn from_desktop(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" => Self::All,
            "mention" => Self::Mention,
            "none" => Self::None,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationPrefs {
    pub enabled: bool,
    pub show_preview: bool,
    pub sound: bool,
    pub attention: bool,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            show_preview: true,
            sound: true,
            attention: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNotification {
    pub channel_id: String,
    pub title: String,
    pub body: String,
    pub sound: bool,
    pub attention: bool,
}

pub(crate) struct NotificationCandidate {
    channel_id: String,
    root_id: String,
    title: String,
    author: String,
    summary: String,
    is_root: bool,
    mentions_me: bool,
    own_thread: bool,
}

impl AppState {
    pub fn set_notification_prefs(&mut self, prefs: NotificationPrefs) {
        self.notification_prefs = prefs;
        if !prefs.enabled {
            self.pending_notifications.clear();
        }
    }

    pub(crate) fn take_pending_notifications(&mut self) -> Vec<PendingNotification> {
        self.pending_notifications.drain(..).collect()
    }

    pub(crate) fn clear_pending_notifications(&mut self) {
        self.pending_notifications.clear();
    }

    pub(crate) fn build_notification_candidate(
        &self,
        post: &Post,
        is_root: bool,
    ) -> NotificationCandidate {
        let channel_id = post.channel_id.to_string();
        let label = self.channel_label(&channel_id).trim();
        let title = if label.is_empty() {
            "mmzero".to_owned()
        } else {
            label.to_owned()
        };
        let author = if post.username.trim().is_empty() {
            crate::mattermost::UNKNOWN_USER.to_owned()
        } else {
            post.username.to_string()
        };
        let summary = crate::preview::truncate_with_ellipsis(
            crate::preview::summary(post),
            MAX_NOTIFICATION_BODY_CHARS,
        );
        let root_id = post.root_id.as_str();
        let mentions_me = self.post_mentions_me(post, root_id);
        let own_thread = !is_root && self.post_replies_to_own_thread(root_id);
        NotificationCandidate {
            channel_id,
            root_id: post.root_id.to_string(),
            title,
            author,
            summary,
            is_root,
            mentions_me,
            own_thread,
        }
    }

    pub(crate) fn enqueue_notification(
        &mut self,
        candidate: NotificationCandidate,
        is_new_post: bool,
    ) {
        if !is_new_post
            || !self.notification_prefs.enabled
            || !self.is_known_channel(&candidate.channel_id)
        {
            return;
        }
        let direct = self.is_direct_channel(&candidate.channel_id);
        if candidate.is_root && !direct && !candidate.mentions_me {
            return;
        }
        if !candidate.is_root
            && !candidate.mentions_me
            && !candidate.own_thread
            && !self.is_thread_followed(&candidate.root_id)
        {
            return;
        }
        let root_team_mention = candidate.is_root && !direct && candidate.mentions_me;
        let level = self.resolve_notification_level(&candidate.channel_id);
        if !root_team_mention {
            match level {
                NotificationLevel::None => return,
                NotificationLevel::Mention => {
                    if !direct && !candidate.mentions_me && !candidate.own_thread {
                        return;
                    }
                }
                NotificationLevel::All | NotificationLevel::Default => {}
            }
        }
        if self.notification_is_visible(&candidate.channel_id, &candidate.root_id) {
            return;
        }
        let body = self.notification_body(&candidate);
        if self.pending_notifications.len() >= MAX_PENDING_NOTIFICATIONS {
            self.pending_notifications.pop_front();
        }
        self.pending_notifications.push_back(PendingNotification {
            channel_id: candidate.channel_id,
            title: candidate.title,
            body,
            sound: self.notification_prefs.sound,
            attention: self.notification_prefs.attention,
        });
    }

    fn notification_body(&self, candidate: &NotificationCandidate) -> String {
        if !self.notification_prefs.show_preview {
            return if candidate.is_root {
                "New message".to_owned()
            } else {
                "New reply".to_owned()
            };
        }
        let summary = candidate.summary.trim();
        if summary.is_empty() {
            return if candidate.is_root {
                "New message".to_owned()
            } else {
                "New reply".to_owned()
            };
        }
        if candidate.is_root {
            format!("{}: {summary}", candidate.author)
        } else {
            format!("Reply from {}: {summary}", candidate.author)
        }
    }

    fn resolve_notification_level(&self, channel_id: &str) -> NotificationLevel {
        let level = self
            .unread
            .notification_levels
            .get(channel_id)
            .copied()
            .unwrap_or_default();
        if matches!(level, NotificationLevel::Default) && self.is_channel_muted(channel_id) {
            NotificationLevel::None
        } else {
            level
        }
    }

    fn notification_is_visible(&self, channel_id: &str, root_id: &str) -> bool {
        if !self.window_active {
            return false;
        }
        if root_id.is_empty() {
            self.selected_channel.as_deref() == Some(channel_id)
                && self.thread.selected_thread.is_none()
        } else {
            self.thread.selected_thread.as_deref() == Some(root_id)
        }
    }

    fn is_direct_channel(&self, channel_id: &str) -> bool {
        self.direct_channels
            .iter()
            .any(|channel| channel.id == channel_id && channel.is_direct())
    }

    pub(crate) fn post_mentions_me(&self, post: &Post, _root_id: &str) -> bool {
        let username = self
            .api
            .as_ref()
            .and_then(ApiClient::username)
            .unwrap_or(&self.username);
        message_mentions_me(post.message.as_str(), username)
            || message_mentions_channel(post.message.as_str())
    }

    fn post_replies_to_own_thread(&self, root_id: &str) -> bool {
        if root_id.is_empty() {
            return false;
        }
        if self.own_thread_ids.contains(root_id) {
            return true;
        }
        let Some(current_user_id) = self.current_user_id() else {
            return false;
        };
        self.post_copy(root_id)
            .is_some_and(|root| root.user_id.as_str() == current_user_id)
    }

    pub(crate) fn remember_own_thread_post(&mut self, post: &Post) {
        let Some(current_user_id) = self.current_user_id() else {
            return;
        };
        if post.user_id.as_str() != current_user_id {
            return;
        }
        if post.root_id.is_empty() {
            self.own_thread_ids.remember(post.id.as_str());
        } else {
            self.own_thread_ids.remember(post.root_id.as_str());
        }
    }

    pub(crate) fn thread_notification_timestamp(&self, root_id: &str) -> i64 {
        if self.thread.selected_thread.as_deref() == Some(root_id) {
            return self.thread.thread_last_reply_at;
        }
        self.threads
            .threads
            .iter()
            .find(|thread| thread.id == root_id)
            .map(|thread| thread.last_reply_at)
            .unwrap_or(0)
    }
}

pub(crate) fn message_mentions_me(message: &str, username: &str) -> bool {
    let username = username.trim();
    if username.is_empty() {
        return false;
    }
    let needle = format!("@{}", username.to_ascii_lowercase());
    contains_mention(message, &needle)
}

fn message_mentions_channel(message: &str) -> bool {
    ["@channel", "@all", "@here"]
        .iter()
        .any(|needle| contains_mention(message, needle))
}

fn contains_mention(message: &str, needle: &str) -> bool {
    let message = message.to_ascii_lowercase();
    let mut start = 0;
    while let Some(index) = message[start..].find(needle) {
        let index = start + index;
        let before = message[..index].chars().next_back();
        let suffix = &message[index + needle.len()..];
        let end_ok = mention_ends_here(suffix);
        if before.is_none_or(is_mention_start_boundary) && end_ok {
            return true;
        }
        start = index + needle.len();
    }
    false
}

fn is_mention_start_boundary(character: char) -> bool {
    !character.is_ascii_alphanumeric() && !matches!(character, '_' | '-' | '.' | '@')
}

fn mention_ends_here(suffix: &str) -> bool {
    let mut chars = suffix.chars();
    match chars.next() {
        None => true,
        Some('.') => {
            let rest = suffix.trim_start_matches('.');
            !rest.chars().next().is_some_and(is_mention_name_char)
        }
        Some(character) => !is_mention_name_char(character),
    }
}

fn is_mention_name_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
}
