use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use zeroize::{Zeroize, Zeroizing};

use crate::display;
use crate::mattermost::{
    ApiClient, ApiError, Channel, ChannelUnread, CustomEmoji, MentionUser, PAGE_SIZE, Post,
    PostsPage, Reaction, RecentEmoji, THREADS_PAGE_SIZE, Team, ThreadPage, ThreadsPage,
    UnreadSnapshot, UserThread,
};

mod batch;
mod custom_emoji;
mod custom_status;
mod events;
mod load;
mod members;
mod notifications;
mod pinned;
mod posts;
mod presence;
mod reactor_names;
mod recent_emoji;
mod status;
mod unread;

pub use custom_emoji::CustomEmojiState;
pub(crate) use custom_status::CUSTOM_STATUS_RETRY_COOLDOWN;
pub use custom_status::CustomStatusState;
pub use events::{Action, UiEvent};
pub use members::MembersState;
#[cfg(test)]
pub(crate) use notifications::MAX_PENDING_NOTIFICATIONS;
#[cfg(test)]
pub(crate) use notifications::message_mentions_me;
pub use notifications::{NotificationLevel, NotificationPrefs, PendingNotification};
pub(crate) use posts::{enforce_text_budget, merge_loaded_posts};
pub(crate) use presence::PRESENCE_RETRY_COOLDOWN;
pub use presence::PresenceState;
pub use reactor_names::{ReactorNameStatus, ReactorNamesState};
pub use recent_emoji::RecentEmojiState;
pub use status::OwnStatusState;

#[cfg(test)]
pub(crate) use recent_emoji::MAX_STORED_RECENT_EMOJI;
pub(crate) use unread::{
    TrayBadge, TrayStatus, UnreadScrollTarget, merge_navigation_times, sort_channel_list,
};

pub const MAX_HISTORY_POSTS: usize = 2_000;
pub const MAX_THREAD_POSTS: usize = 1_000;

pub const SESSION_EXPIRED_MESSAGE: &str =
    "Your Mattermost session has expired. Please sign in again.";

pub const MAX_HISTORY_TEXT_BYTES: usize = 16 * 1024 * 1024;

pub const MAX_THREAD_TEXT_BYTES: usize = 8 * 1024 * 1024;

const READ_REQUEST_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Hash, PartialEq, Eq, Debug)]
pub enum OperationKind {
    Login,
    Channels,
    Posts,
    Thread,
    OlderPosts,
    SendPost,
}

pub struct LoginData {
    pub api: ApiClient,
    pub teams: Vec<Team>,
    pub direct_channels: Vec<Channel>,
}

const MAX_RECENT_POST_IDS: usize = 4_096;

#[derive(Clone, Default)]
pub struct RecentPostIds {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

impl RecentPostIds {
    pub fn remember(&mut self, post_id: &str) -> bool {
        if !self.ids.insert(post_id.to_owned()) {
            return false;
        }
        self.order.push_back(post_id.to_owned());
        while self.order.len() > MAX_RECENT_POST_IDS {
            if let Some(oldest) = self.order.pop_front() {
                self.ids.remove(&oldest);
            }
        }
        true
    }

    pub fn contains(&self, post_id: &str) -> bool {
        self.ids.contains(post_id)
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.order.clear();
    }
}

#[derive(Clone)]
pub struct PostsState {
    pub posts: Vec<Post>,
    pub can_load_older: bool,
    pub viewing_latest_messages: bool,
    pub jump_to_latest: bool,
    pub latest_loaded: bool,
    pub focus_post_id: Option<String>,
    pub jump_generation: u64,

    pub scroll_anchor_post_id: Option<String>,

    pub open_at_unread: bool,
    pub unread_window_loading: bool,
    pub unread_window_latest_at: i64,
    pub seen_unread_id: Option<String>,

    pub pending_refresh_posts: Option<String>,
    pub refresh_pending: bool,
    pub refresh_failed: bool,
    pub refresh_floor: i64,

    deleted_posts: RecentPostIds,
    counted_replies: RecentPostIds,
}

pub struct PostWindow {
    pub target: Post,
    pub newer: Vec<Post>,
}

impl Default for PostsState {
    fn default() -> Self {
        Self {
            posts: Vec::new(),
            can_load_older: false,
            viewing_latest_messages: true,
            jump_to_latest: false,
            latest_loaded: true,
            focus_post_id: None,
            jump_generation: 0,
            scroll_anchor_post_id: None,
            open_at_unread: false,
            unread_window_loading: false,
            unread_window_latest_at: 0,
            seen_unread_id: None,
            pending_refresh_posts: None,
            refresh_pending: false,
            refresh_failed: false,
            refresh_floor: 0,
            deleted_posts: RecentPostIds::default(),
            counted_replies: RecentPostIds::default(),
        }
    }
}

#[derive(Clone)]
pub struct ThreadState {
    pub selected_thread: Option<String>,
    pub thread_posts: Vec<Post>,
    pub thread_generation: u64,
    pub thread_loaded: bool,
    pub can_load_older_thread: bool,
    pub thread_viewing_latest: bool,
    pub thread_jump_to_latest: bool,
    pub thread_scroll_anchor_post_id: Option<String>,
    pub thread_focus_post_id: Option<String>,
    pub thread_root_post: Option<Post>,
    pub thread_channel_id: Option<String>,
    pub thread_last_reply_at: i64,
    pub thread_draft: String,
    pub thread_open_at_unread: bool,
    pub thread_last_viewed_at: i64,
    pub thread_seen_unread_id: Option<String>,
    pub thread_unread_pages: usize,
    pub thread_refresh_pending: bool,
    pub thread_refresh: bool,
    pub thread_refresh_floor: i64,
}

impl Default for ThreadState {
    fn default() -> Self {
        Self {
            selected_thread: None,
            thread_posts: Vec::new(),
            thread_generation: 0,
            thread_loaded: false,
            can_load_older_thread: false,
            thread_viewing_latest: true,
            thread_jump_to_latest: false,
            thread_scroll_anchor_post_id: None,
            thread_focus_post_id: None,
            thread_root_post: None,
            thread_channel_id: None,
            thread_last_reply_at: 0,
            thread_draft: String::new(),
            thread_open_at_unread: false,
            thread_last_viewed_at: 0,
            thread_seen_unread_id: None,
            thread_unread_pages: 0,
            thread_refresh_pending: false,
            thread_refresh: false,
            thread_refresh_floor: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TraySignal {
    #[default]
    Unknown,
    Read,
    Unread,
}

#[derive(Default)]
pub struct FavoritesState {
    pub channels: HashSet<String>,
    pub pending: HashSet<String>,
    pub generation: u64,
    pub loaded: bool,
}

#[derive(Clone, Default)]
pub struct TeamThreadsSnapshot {
    pub threads: Vec<UserThread>,
    pub page: usize,
    pub has_more: bool,
    pub loaded: bool,
    pub load_failed: bool,
}

#[derive(Default)]
pub struct ThreadsState {
    pub threads: Vec<UserThread>,
    pub threads_page: usize,
    pub threads_has_more: bool,
    pub threads_loaded: bool,

    pub tray_signal: TraySignal,

    pub threads_load_failed: bool,
    pub threads_generation: u64,

    pub tray_generation: u64,
    pub pending_thread_reads: HashSet<String>,
    pub thread_last_read_at: HashMap<String, i64>,
    pub thread_read_suppressed: HashMap<String, i64>,

    pub pending_follows: HashMap<String, bool>,
    pub pending_follow_teams: HashMap<String, String>,

    pub followed_threads: HashSet<String>,
    pub team_snapshots: HashMap<String, TeamThreadsSnapshot>,
}

#[derive(Clone, Default)]
pub struct PinnedState {
    pub open: bool,
    pub channel_id: Option<String>,
    pub posts: Vec<Post>,
    pub loading: bool,
    pub loaded: bool,
    pub failed: bool,
    pub generation: u64,
    pub pending: HashSet<String>,
}

#[derive(Clone, Copy, Default)]
pub struct LocalUnreadDelta {
    pub msg_count: i64,
    pub mention_count: i64,
}

#[derive(Default)]
pub struct UnreadState {
    pub unread: HashMap<String, ChannelUnread>,
    pub local_unread: HashMap<String, LocalUnreadDelta>,
    pub last_read_post_by_channel: HashMap<String, String>,
    pub pending_read_channels: HashSet<String>,
    pub last_read_request_at: HashMap<String, Instant>,
    pub muted: HashSet<String>,
    pub pending_mute: HashSet<String>,
    pub notification_levels: HashMap<String, NotificationLevel>,
}

pub struct Notice {
    pub text: String,
}

#[derive(Default)]
pub struct Notices {
    info: Option<Notice>,
    errors: VecDeque<Notice>,
}

impl Notices {
    const MAX_ERRORS: usize = 20;

    pub fn info(&mut self, text: impl Into<String>) {
        self.info = Some(Notice { text: text.into() });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.errors.back().is_some_and(|notice| notice.text == text) {
            return;
        }
        self.errors.push_back(Notice { text });
        while self.errors.len() > Self::MAX_ERRORS {
            self.errors.pop_front();
        }
    }

    pub fn clear_info(&mut self) {
        self.info = None;
    }

    pub fn clear(&mut self) {
        self.info = None;
        self.errors.clear();
    }

    pub fn display(&self) -> Option<&Notice> {
        self.errors.back().or(self.info.as_ref())
    }

    pub fn is_error(&self) -> bool {
        !self.errors.is_empty()
    }

    pub fn dismiss_error(&mut self) {
        self.errors.pop_back();
    }

    pub fn hover_text(&self) -> Option<String> {
        let mut lines = self
            .errors
            .iter()
            .rev()
            .take(5)
            .map(|notice| notice.text.clone())
            .collect::<Vec<_>>();
        if let Some(info) = &self.info
            && lines.is_empty()
        {
            lines.push(info.text.clone());
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

pub struct AppState {
    pub server_url: String,
    pub username: String,
    pub password: Zeroizing<String>,
    pub api: Option<ApiClient>,

    pub teams: Vec<Team>,
    pub channels: Vec<Channel>,
    pub direct_channels: Vec<Channel>,
    pub channel_labels: HashMap<String, String>,
    pub open_tab_channels: HashMap<String, Channel>,
    pub selected_team: Option<String>,
    pub preferred_team_id: String,
    pub selected_channel: Option<String>,
    pub previous_channel: Option<String>,

    pub draft: String,
    pub drafts: HashMap<String, String>,

    pub posts: PostsState,

    pub thread: ThreadState,

    pub threads: ThreadsState,

    pub own_thread_ids: RecentPostIds,

    pub favorites: FavoritesState,

    pub pinned: PinnedState,

    pub members: MembersState,

    pub custom_emoji: CustomEmojiState,

    pub recent_emoji: RecentEmojiState,

    pub presence: PresenceState,
    pub custom_statuses: CustomStatusState,
    pub reactor_names: ReactorNamesState,
    pub own_status: OwnStatusState,

    pub unread: UnreadState,

    pub notices: Notices,

    pub notification_prefs: NotificationPrefs,
    pub pending_notifications: VecDeque<PendingNotification>,

    pub window_active: bool,

    pub pending_operations: HashMap<OperationKind, usize>,
    pub pending_reactions: HashSet<(String, String)>,
    pub pending_leave_channels: HashSet<String>,
    pub data_generation: u64,
    pub channels_generation: u64,

    pub refresh_generation: u64,
    pub unread_generation: u64,
    pub navigation_generation: u64,
    pub login_generation: u64,
}

impl AppState {
    pub fn new(server_url: String, username: String) -> Self {
        Self {
            server_url,
            username,
            password: Zeroizing::new(String::new()),
            api: None,
            teams: Vec::new(),
            channels: Vec::new(),
            direct_channels: Vec::new(),
            channel_labels: HashMap::new(),
            open_tab_channels: HashMap::new(),
            selected_team: None,
            preferred_team_id: String::new(),
            selected_channel: None,
            previous_channel: None,
            draft: String::new(),
            drafts: HashMap::new(),
            posts: PostsState::default(),
            thread: ThreadState::default(),
            threads: ThreadsState::default(),
            own_thread_ids: RecentPostIds::default(),
            favorites: FavoritesState::default(),
            pinned: PinnedState::default(),
            members: MembersState::default(),
            custom_emoji: CustomEmojiState::default(),
            recent_emoji: RecentEmojiState::default(),
            presence: PresenceState::default(),
            custom_statuses: CustomStatusState::default(),
            reactor_names: ReactorNamesState::default(),
            own_status: OwnStatusState::default(),
            unread: UnreadState::default(),
            notices: Notices::default(),
            notification_prefs: NotificationPrefs::default(),
            pending_notifications: VecDeque::new(),

            window_active: true,
            pending_operations: HashMap::new(),
            pending_reactions: HashSet::new(),
            pending_leave_channels: HashSet::new(),
            data_generation: 0,
            channels_generation: 0,
            refresh_generation: 0,
            unread_generation: 0,
            navigation_generation: 0,
            login_generation: 0,
        }
    }

    pub fn current_user_id(&self) -> Option<&str> {
        self.api.as_ref().and_then(ApiClient::user_id)
    }

    pub fn channel_label(&self, channel_id: &str) -> &str {
        self.channel_labels
            .get(channel_id)
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn unread_for(&self, channel_id: &str) -> Option<ChannelUnread> {
        self.unread.unread.get(channel_id).copied()
    }

    pub fn is_channel_muted(&self, channel_id: &str) -> bool {
        self.unread.muted.contains(channel_id)
    }

    pub fn is_thread_unread_visible(&self, thread: &UserThread) -> bool {
        thread.is_unread_for(&self.unread.muted)
    }

    pub fn is_thread_followed(&self, thread_id: &str) -> bool {
        self.threads.followed_threads.contains(thread_id) || self.thread_by_id(thread_id).is_some()
    }

    pub fn thread_by_id(&self, thread_id: &str) -> Option<&UserThread> {
        self.threads
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .or_else(|| {
                self.threads.team_snapshots.values().find_map(|snapshot| {
                    snapshot
                        .threads
                        .iter()
                        .find(|thread| thread.id == thread_id)
                })
            })
    }

    pub fn is_thread_follow_pending(&self, thread_id: &str) -> bool {
        self.threads.pending_follows.contains_key(thread_id)
    }

    pub fn is_favorite_channel(&self, channel_id: &str) -> bool {
        self.favorites.channels.contains(channel_id)
    }

    pub fn favorites_loaded(&self) -> bool {
        self.favorites.loaded
    }

    pub fn is_channel_favorite_pending(&self, channel_id: &str) -> bool {
        self.favorites.pending.contains(channel_id)
    }

    pub(crate) fn begin_channel_favorite(&mut self, channel_id: &str) -> bool {
        self.favorites.pending.insert(channel_id.to_owned())
    }

    pub(crate) fn apply_channel_favorite(
        &mut self,
        channel_id: &str,
        favorite: bool,
        succeeded: bool,
    ) -> bool {
        if !self.favorites.pending.remove(channel_id) {
            return false;
        }
        if succeeded {
            if favorite {
                self.favorites.channels.insert(channel_id.to_owned());
            } else {
                self.favorites.channels.remove(channel_id);
            }
        }
        true
    }

    pub(crate) fn begin_favorites_load(&mut self) -> u64 {
        self.favorites.generation = self.favorites.generation.wrapping_add(1);
        self.favorites.generation
    }

    pub(crate) fn apply_favorites_load(
        &mut self,
        generation: u64,
        team_id: &str,
        result: Result<HashSet<String>, ApiError>,
    ) -> Vec<Action> {
        if generation != self.favorites.generation || self.selected_team.as_deref() != Some(team_id)
        {
            return Vec::new();
        }
        self.favorites.loaded = true;
        match result {
            Ok(channels) => {
                self.favorites.channels = channels;
                Vec::new()
            }
            Err(error) => self.handle_api_error(&error),
        }
    }

    pub(crate) fn begin_thread_follow(&mut self, thread_id: &str, following: bool) -> bool {
        if self.threads.pending_follows.contains_key(thread_id) {
            return false;
        }
        self.threads
            .pending_follows
            .insert(thread_id.to_owned(), following);
        true
    }

    pub(crate) fn apply_thread_follow(
        &mut self,
        thread_id: &str,
        following: bool,
        succeeded: bool,
    ) -> bool {
        if self.threads.pending_follows.get(thread_id) != Some(&following) {
            return false;
        }
        self.threads.pending_follows.remove(thread_id);
        let pending_team = self.threads.pending_follow_teams.remove(thread_id);
        if !succeeded {
            return true;
        }
        if following {
            self.threads.followed_threads.insert(thread_id.to_owned());
            if let Some(thread) = self.thread_record(thread_id)
                && !self
                    .threads
                    .threads
                    .iter()
                    .any(|thread| thread.id == thread_id)
            {
                let team_id = pending_team.or_else(|| self.selected_team.clone());
                if team_id.as_deref() == self.selected_team.as_deref() {
                    self.threads.threads.push(thread);
                } else if let Some(team_id) = team_id {
                    let snapshot = self.threads.team_snapshots.entry(team_id).or_default();
                    if !snapshot.threads.iter().any(|thread| thread.id == thread_id) {
                        snapshot.threads.push(thread);
                    }
                } else {
                    self.threads.threads.push(thread);
                }
            }
        } else {
            self.threads.followed_threads.remove(thread_id);
            self.threads.threads.retain(|thread| thread.id != thread_id);
            for snapshot in self.threads.team_snapshots.values_mut() {
                snapshot.threads.retain(|thread| thread.id != thread_id);
            }
        }
        true
    }

    fn thread_record(&self, thread_id: &str) -> Option<UserThread> {
        let post = self.post_copy(thread_id)?.clone();
        let last_reply_at = if self.thread.selected_thread.as_deref() == Some(thread_id) {
            self.thread.thread_last_reply_at
        } else {
            0
        }
        .max(post.create_at);
        Some(UserThread {
            id: thread_id.to_owned(),
            reply_count: post.reply_count,
            last_reply_at,
            last_viewed_at: 0,
            unread_replies: 0,
            unread_mentions: 0,
            last_reply: if self.thread.selected_thread.as_deref() == Some(thread_id) {
                self.thread.thread_posts.last().cloned()
            } else {
                None
            },
            post,
        })
    }

    pub fn begin_channel_mute(&mut self, channel_id: &str) -> bool {
        self.is_known_channel(channel_id) && self.unread.pending_mute.insert(channel_id.to_owned())
    }

    pub fn is_channel_leave_pending(&self, channel_id: &str) -> bool {
        self.pending_leave_channels.contains(channel_id)
    }

    pub(crate) fn begin_channel_leave(&mut self, channel_id: &str) -> bool {
        let can_leave = self
            .channels
            .iter()
            .any(|channel| channel.id == channel_id && channel.is_team_channel());
        can_leave && self.pending_leave_channels.insert(channel_id.to_owned())
    }

    pub(crate) fn abort_channel_leave(&mut self, channel_id: &str) {
        self.pending_leave_channels.remove(channel_id);
    }

    pub(crate) fn apply_channel_left(&mut self, channel_id: &str, succeeded: bool) -> bool {
        if !self.pending_leave_channels.remove(channel_id) {
            return false;
        }
        if !succeeded {
            return true;
        }
        let label = self.channel_label(channel_id).to_owned();
        self.channels.retain(|channel| channel.id != channel_id);
        self.favorites.channels.remove(channel_id);
        self.favorites.pending.remove(channel_id);
        self.unread.unread.remove(channel_id);
        self.unread.muted.remove(channel_id);
        self.unread.notification_levels.remove(channel_id);
        self.unread.pending_mute.remove(channel_id);
        self.unread.pending_read_channels.remove(channel_id);
        self.unread.last_read_post_by_channel.remove(channel_id);
        self.unread.last_read_request_at.remove(channel_id);
        self.drafts.remove(channel_id);

        let mut removed_threads = HashSet::new();
        self.threads.threads.retain(|thread| {
            if thread.post.channel_id.as_str() == channel_id {
                removed_threads.insert(thread.id.clone());
                false
            } else {
                true
            }
        });
        for snapshot in self.threads.team_snapshots.values_mut() {
            snapshot.threads.retain(|thread| {
                if thread.post.channel_id.as_str() == channel_id {
                    removed_threads.insert(thread.id.clone());
                    false
                } else {
                    true
                }
            });
        }
        if self.thread.thread_channel_id.as_deref() == Some(channel_id)
            && let Some(thread_id) = self.thread.selected_thread.clone()
        {
            removed_threads.insert(thread_id);
        }
        for thread_id in &removed_threads {
            self.threads.followed_threads.remove(thread_id);
            self.threads.pending_follows.remove(thread_id);
            self.threads.pending_follow_teams.remove(thread_id);
            self.threads.pending_thread_reads.remove(thread_id);
            self.threads.thread_last_read_at.remove(thread_id);
            self.threads.thread_read_suppressed.remove(thread_id);
        }

        if self.previous_channel.as_deref() == Some(channel_id) {
            self.previous_channel = None;
        }
        let selected = self.selected_channel.as_deref() == Some(channel_id);
        if selected {
            self.selected_channel = None;
            self.draft.clear();
            self.posts = PostsState {
                jump_generation: self.posts.jump_generation.wrapping_add(1),
                ..PostsState::default()
            };
            self.data_generation = self.data_generation.wrapping_add(1);
            self.refresh_generation = self.refresh_generation.wrapping_add(1);
            self.unread_generation = self.unread_generation.wrapping_add(1);
        }
        if selected || self.thread.thread_channel_id.as_deref() == Some(channel_id) {
            self.close_thread();
        }
        if self.pinned.channel_id.as_deref() == Some(channel_id) {
            self.reset_pinned();
        }
        if self.members.channel_id.as_deref() == Some(channel_id) {
            self.reset_members();
        }
        self.channel_labels.remove(channel_id);
        self.rebuild_labels_and_sort();
        self.set_status(if label.is_empty() {
            "Left channel".to_owned()
        } else {
            format!("Left {label}")
        });
        true
    }

    pub fn begin_reaction_toggle(&mut self, post_id: &str, emoji_name: &str) -> bool {
        self.pending_reactions
            .insert((post_id.to_owned(), emoji_name.to_owned()))
    }

    pub fn is_reaction_pending(&self, post_id: &str, emoji_name: &str) -> bool {
        self.pending_reactions
            .contains(&(post_id.to_owned(), emoji_name.to_owned()))
    }

    pub fn finish_reaction_toggle(&mut self, post_id: &str, emoji_name: &str) -> bool {
        self.pending_reactions
            .remove(&(post_id.to_owned(), emoji_name.to_owned()))
    }

    pub fn reset_pinned(&mut self) {
        self.pinned = PinnedState {
            generation: self.pinned.generation.wrapping_add(1),
            ..PinnedState::default()
        };
    }

    pub fn hide_pinned(&mut self) {
        self.pinned.open = false;
    }

    pub fn open_pinned(&mut self) {
        self.pinned.open = true;
    }

    pub fn begin_pinned_load(&mut self, channel_id: &str) -> Option<u64> {
        if self.selected_channel.as_deref() != Some(channel_id) {
            return None;
        }
        if self.pinned.channel_id.as_deref() != Some(channel_id) {
            self.pinned.posts.clear();
            self.pinned.loaded = false;
        }
        self.pinned.channel_id = Some(channel_id.to_owned());
        self.pinned.loading = true;
        self.pinned.failed = false;
        self.pinned.generation = self.pinned.generation.wrapping_add(1);
        Some(self.pinned.generation)
    }

    pub fn begin_jump_to_post(&mut self, channel_id: &str) -> Option<(u64, u64)> {
        if self.selected_channel.as_deref() != Some(channel_id) {
            return None;
        }
        self.data_generation = self.data_generation.wrapping_add(1);
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.posts.jump_generation = self.posts.jump_generation.wrapping_add(1);
        self.posts.pending_refresh_posts = None;
        self.set_status("Loading message…");
        Some((self.data_generation, self.posts.jump_generation))
    }

    pub fn focus_loaded_post(&mut self, channel_id: &str, post_id: &str) -> bool {
        if self.selected_channel.as_deref() != Some(channel_id)
            || !self.posts.posts.iter().any(|post| post.id == post_id)
        {
            return false;
        }
        self.data_generation = self.data_generation.wrapping_add(1);
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.posts.jump_generation = self.posts.jump_generation.wrapping_add(1);
        self.posts.pending_refresh_posts = None;
        self.posts.focus_post_id = Some(post_id.to_owned());
        self.posts.scroll_anchor_post_id = Some(post_id.to_owned());
        self.posts.jump_to_latest = false;
        self.posts.viewing_latest_messages = false;
        true
    }

    pub fn begin_post_pin(&mut self, post_id: &str) -> bool {
        self.pinned.pending.insert(post_id.to_owned())
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.notices.info(status);
    }

    pub fn set_error_status(&mut self, status: impl Into<String>) {
        self.notices.error(status);
    }

    pub fn clear_status(&mut self) {
        self.notices.clear_info();
    }

    #[cfg(test)]
    pub fn notice_text(&self) -> Option<&str> {
        self.notices.display().map(|notice| notice.text.as_str())
    }

    #[cfg(test)]
    pub fn notice_is_error(&self) -> bool {
        self.notices.is_error()
    }

    pub fn channel_read_retry_delay(&self) -> Option<Duration> {
        let channel_id = self.selected_channel.as_deref()?;
        let elapsed = self.unread.last_read_request_at.get(channel_id)?.elapsed();
        (elapsed < READ_REQUEST_INTERVAL).then(|| READ_REQUEST_INTERVAL - elapsed)
    }

    pub fn take_pending_refresh_posts(&mut self) -> Option<Action> {
        if self.posts_loading() {
            return None;
        }
        let channel_id = self.posts.pending_refresh_posts.take()?;
        (self.selected_channel.as_deref() == Some(channel_id.as_str()))
            .then_some(Action::RefreshPosts(channel_id))
    }

    pub fn channel(&self, channel_id: &str) -> Option<&Channel> {
        self.channels
            .iter()
            .chain(self.direct_channels.iter())
            .find(|channel| channel.id == channel_id)
            .or_else(|| self.open_tab_channels.get(channel_id))
    }

    pub(crate) fn remember_tab_channel(&mut self, channel: Channel) {
        self.open_tab_channels.insert(channel.id.clone(), channel);
        self.rebuild_labels_and_sort();
    }

    fn for_each_channel_copy_mut(&mut self, channel_id: &str, mut apply: impl FnMut(&mut Channel)) {
        for channel in self
            .channels
            .iter_mut()
            .filter(|channel| channel.id == channel_id)
        {
            apply(channel);
        }
        for channel in self
            .direct_channels
            .iter_mut()
            .filter(|channel| channel.id == channel_id)
        {
            apply(channel);
        }
        if let Some(channel) = self.open_tab_channels.get_mut(channel_id) {
            apply(channel);
        }
    }

    pub(crate) fn forget_tab_channel(&mut self, channel_id: &str) {
        if self.open_tab_channels.remove(channel_id).is_some() {
            self.rebuild_labels_and_sort();
        }
    }

    pub fn is_known_channel(&self, channel_id: &str) -> bool {
        self.channel(channel_id).is_some()
    }

    pub(crate) fn add_channel(&mut self, channel: Channel) {
        if let Some(existing) = self
            .channels
            .iter_mut()
            .find(|existing| existing.id == channel.id)
        {
            *existing = channel.clone();
        } else {
            self.channels.push(channel.clone());
        }
        if let Some(stored) = self.open_tab_channels.get_mut(&channel.id) {
            *stored = channel;
        }
        self.rebuild_labels_and_sort();
    }

    pub(crate) fn is_one_to_one_channel(&self, channel_id: &str) -> bool {
        self.direct_channel(channel_id)
            .is_some_and(|channel| channel.channel_type == "D")
    }

    pub fn direct_peer_user_id(&self, channel_id: &str) -> Option<&str> {
        let current_user_id = self.current_user_id()?;
        self.direct_channel(channel_id)
            .filter(|channel| channel.channel_type == "D")
            .and_then(|channel| channel.peer_id(current_user_id))
    }

    fn direct_channel(&self, channel_id: &str) -> Option<&Channel> {
        self.direct_channels
            .iter()
            .find(|channel| channel.id == channel_id)
    }

    pub fn begin_login(&mut self) -> u64 {
        self.login_generation = self.login_generation.wrapping_add(1);
        self.begin_operation(OperationKind::Login);
        self.set_status("Connecting…");
        self.login_generation
    }

    pub fn prepare_load_channels(&mut self, team_id: String) -> u64 {
        self.selected_team = Some(team_id);
        self.selected_channel = None;
        self.previous_channel = None;
        self.data_generation = self.data_generation.wrapping_add(1);
        self.unread_generation = self.unread_generation.wrapping_add(1);
        self.navigation_generation = self.navigation_generation.wrapping_add(1);
        self.threads.threads_generation = self.threads.threads_generation.wrapping_add(1);
        self.threads.tray_generation = self.threads.tray_generation.wrapping_add(1);
        self.close_thread();
        self.posts.posts.clear();
        self.posts.can_load_older = false;
        self.posts.latest_loaded = true;
        self.posts.focus_post_id = None;
        self.posts.jump_generation = self.posts.jump_generation.wrapping_add(1);
        self.reset_pinned();
        self.reset_members();
        self.channels.clear();
        self.unread.unread.clear();
        self.unread.local_unread.clear();
        self.unread.notification_levels.clear();
        self.unread.last_read_post_by_channel.clear();
        self.unread.pending_read_channels.clear();
        self.unread.last_read_request_at.clear();
        self.unread.pending_mute.clear();
        self.pending_leave_channels.clear();
        self.reset_thread_list_and_favorites();
        self.posts.viewing_latest_messages = true;
        self.draft.clear();
        self.drafts.clear();
        self.posts.scroll_anchor_post_id = None;
        self.posts.open_at_unread = false;
        self.posts.unread_window_loading = false;
        self.posts.unread_window_latest_at = 0;
        self.posts.seen_unread_id = None;
        self.posts.pending_refresh_posts = None;
        self.posts.refresh_pending = false;
        self.posts.refresh_failed = false;
        self.posts.refresh_floor = 0;
        self.pending_reactions.clear();
        self.begin_operation(OperationKind::Channels);
        self.set_status("Loading channels…");
        self.channels_generation = self.channels_generation.wrapping_add(1);
        self.channels_generation
    }

    pub fn prepare_load_channels_preserving_view(&mut self, team_id: String) -> u64 {
        let previous_team = self.selected_team.replace(team_id.clone());
        self.unread_generation = self.unread_generation.wrapping_add(1);
        self.navigation_generation = self.navigation_generation.wrapping_add(1);
        self.threads.threads_generation = self.threads.threads_generation.wrapping_add(1);
        self.threads.tray_generation = self.threads.tray_generation.wrapping_add(1);
        self.channels.clear();
        let keep: HashSet<String> = self.open_tab_channels.keys().cloned().collect();
        self.unread
            .unread
            .retain(|channel_id, _| keep.contains(channel_id));
        self.unread
            .local_unread
            .retain(|channel_id, _| keep.contains(channel_id));
        self.unread
            .notification_levels
            .retain(|channel_id, _| keep.contains(channel_id));
        self.unread
            .last_read_post_by_channel
            .retain(|channel_id, _| keep.contains(channel_id));
        self.unread
            .pending_read_channels
            .retain(|channel_id| keep.contains(channel_id));
        self.unread
            .last_read_request_at
            .retain(|channel_id, _| keep.contains(channel_id));
        self.unread
            .pending_mute
            .retain(|channel_id| keep.contains(channel_id));
        self.unread
            .muted
            .retain(|channel_id| keep.contains(channel_id));
        if let Some(previous_team) = previous_team
            && previous_team != team_id
        {
            let snapshot = TeamThreadsSnapshot {
                threads: std::mem::take(&mut self.threads.threads),
                page: self.threads.threads_page,
                has_more: self.threads.threads_has_more,
                loaded: self.threads.threads_loaded,
                load_failed: self.threads.threads_load_failed,
            };
            self.threads.team_snapshots.insert(previous_team, snapshot);
            if let Some(saved) = self.threads.team_snapshots.remove(&team_id) {
                self.threads.threads = saved.threads;
                self.threads.threads_page = saved.page;
                self.threads.threads_has_more = saved.has_more;
                self.threads.threads_loaded = saved.loaded;
                self.threads.threads_load_failed = saved.load_failed;
            } else {
                self.threads.threads.clear();
                self.threads.threads_page = 0;
                self.threads.threads_has_more = false;
                self.threads.threads_loaded = false;
                self.threads.threads_load_failed = false;
            }
            self.threads.tray_signal = TraySignal::Unknown;
        }
        self.favorites.channels.clear();
        self.favorites.pending.clear();
        self.favorites.generation = self.favorites.generation.wrapping_add(1);
        self.favorites.loaded = false;
        self.begin_operation(OperationKind::Channels);
        self.set_status("Loading channels…");
        self.channels_generation = self.channels_generation.wrapping_add(1);
        self.channels_generation
    }

    fn reset_thread_list_and_favorites(&mut self) {
        self.pending_notifications.clear();
        self.threads.threads.clear();
        self.threads.threads_page = 0;
        self.threads.threads_has_more = false;
        self.threads.threads_loaded = false;
        self.threads.threads_load_failed = false;
        self.threads.tray_signal = TraySignal::Unknown;
        self.threads.pending_thread_reads.clear();
        self.threads.thread_last_read_at.clear();
        self.threads.thread_read_suppressed.clear();
        self.threads.pending_follows.clear();
        self.threads.pending_follow_teams.clear();
        self.threads.followed_threads.clear();
        self.threads.team_snapshots.clear();
        self.favorites.channels.clear();
        self.favorites.pending.clear();
        self.favorites.generation = self.favorites.generation.wrapping_add(1);
        self.favorites.loaded = false;
    }

    pub fn begin_threads_load(&mut self, reset: bool) -> Option<(u64, usize)> {
        if !reset && (!self.threads.threads_has_more || self.threads.threads.is_empty()) {
            return None;
        }
        self.threads.threads_generation = self.threads.threads_generation.wrapping_add(1);
        let page = if reset {
            0
        } else {
            self.threads.threads_page.saturating_add(1)
        };
        Some((self.threads.threads_generation, page))
    }

    pub fn prepare_load_posts(&mut self, channel_id: String) -> u64 {
        let previous = self.selected_channel.clone();
        if previous.as_deref() != Some(channel_id.as_str()) {
            if let Some(previous) = previous.as_deref() {
                self.drafts
                    .insert(previous.to_owned(), std::mem::take(&mut self.draft));
            }
            self.draft = self.drafts.remove(&channel_id).unwrap_or_default();
            self.previous_channel = previous;
        }
        self.close_thread();
        if self.pinned.channel_id.as_deref() != Some(channel_id.as_str()) {
            self.pinned.posts.clear();
            self.pinned.loaded = false;
            self.pinned.loading = false;
            self.pinned.failed = false;
            self.pinned.generation = self.pinned.generation.wrapping_add(1);
        }
        self.pinned.channel_id = Some(channel_id.clone());
        if self.members.channel_id.as_deref() != Some(channel_id.as_str()) {
            self.members.members.clear();
            self.members.loaded = false;
            self.members.loading = false;
            self.members.failed = false;
            self.members.generation = self.members.generation.wrapping_add(1);
        }
        self.members.channel_id = Some(channel_id.clone());
        if self.is_one_to_one_channel(&channel_id) {
            self.members.open = false;
        }
        self.selected_channel = Some(channel_id);
        self.data_generation = self.data_generation.wrapping_add(1);
        self.posts.posts.clear();
        self.posts.can_load_older = false;
        self.posts.viewing_latest_messages = true;
        self.posts.jump_to_latest = true;
        self.posts.latest_loaded = true;
        self.posts.focus_post_id = None;
        self.posts.jump_generation = self.posts.jump_generation.wrapping_add(1);
        self.posts.scroll_anchor_post_id = None;
        self.posts.open_at_unread = true;
        self.posts.unread_window_loading = false;
        self.posts.unread_window_latest_at = 0;
        self.posts.seen_unread_id = None;
        self.posts.pending_refresh_posts = None;
        self.posts.refresh_pending = false;
        self.posts.refresh_failed = false;
        self.posts.refresh_floor = 0;
        self.begin_operation(OperationKind::Posts);
        self.set_status("Loading messages…");
        self.data_generation
    }

    pub fn prepare_load_thread(&mut self, root_id: String) -> u64 {
        self.set_selected_thread(root_id);
        if self.thread.thread_refresh {
            self.thread.thread_refresh_floor = self
                .thread
                .thread_posts
                .iter()
                .map(|post| post.create_at)
                .max()
                .unwrap_or(0);
        }
        self.begin_operation(OperationKind::Thread);
        self.set_status("Loading thread…");
        self.thread.thread_generation
    }

    pub fn older_posts_available(&self) -> bool {
        self.posts.can_load_older
            && self.posts.posts.len() < MAX_HISTORY_POSTS
            && self.selected_channel.is_some()
            && !self.posts.posts.is_empty()
    }

    pub fn prepare_older_posts(&mut self) -> Option<(u64, String, String)> {
        if !self.older_posts_available() {
            return None;
        }
        let channel_id = self.selected_channel.clone()?;
        let oldest = self.posts.posts.first()?.id.to_string();
        self.begin_operation(OperationKind::OlderPosts);
        self.posts.viewing_latest_messages = false;
        self.set_status("Loading earlier messages…");
        Some((self.data_generation, channel_id, oldest))
    }

    pub fn older_thread_available(&self) -> bool {
        self.thread.can_load_older_thread
            && self.thread.thread_posts.len() < MAX_THREAD_POSTS
            && self.thread.selected_thread.is_some()
            && !self.thread.thread_posts.is_empty()
            && self
                .pending_operations
                .get(&OperationKind::Thread)
                .copied()
                .unwrap_or(0)
                == 0
    }

    pub fn prepare_older_thread(&mut self) -> Option<(u64, String, String, i64)> {
        if !self.older_thread_available() {
            return None;
        }
        let root_id = self.thread.selected_thread.clone()?;
        let oldest = self.thread.thread_posts.first()?;
        let oldest_id = oldest.id.to_string();
        let oldest_create_at = oldest.create_at;
        self.begin_operation(OperationKind::Thread);
        self.thread.thread_viewing_latest = false;
        Some((
            self.thread.thread_generation,
            root_id,
            oldest_id,
            oldest_create_at,
        ))
    }

    pub fn begin_refresh_posts(&mut self) -> (u64, u64) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.posts.refresh_floor = self
            .posts
            .posts
            .iter()
            .map(|post| post.create_at)
            .max()
            .unwrap_or(0);
        (self.data_generation, self.refresh_generation)
    }

    pub fn begin_navigation_refresh(&mut self) -> u64 {
        self.navigation_generation = self.navigation_generation.wrapping_add(1);
        self.navigation_generation
    }

    pub fn begin_unread_refresh(&mut self) -> u64 {
        self.unread.local_unread.clear();
        self.unread_generation = self.unread_generation.wrapping_add(1);
        self.unread_generation
    }

    pub fn begin_tray_threads_refresh(&mut self) -> u64 {
        self.threads.tray_generation = self.threads.tray_generation.wrapping_add(1);
        self.threads.tray_generation
    }

    pub fn close_thread(&mut self) {
        let thread_generation = self.thread.thread_generation.wrapping_add(1);
        self.thread = ThreadState {
            thread_generation,
            thread_viewing_latest: true,
            thread_jump_to_latest: true,
            ..ThreadState::default()
        };
    }

    pub fn select_thread(&mut self, thread: UserThread) {
        self.close_thread();
        self.thread.selected_thread = Some(thread.id.clone());
        self.thread.thread_channel_id = Some(thread.post.channel_id.to_string());
        self.thread.thread_last_reply_at = thread.last_reply_at.max(thread.post.create_at);
        self.thread.thread_open_at_unread = thread.is_unread();
        self.thread.thread_last_viewed_at = thread.last_viewed_at;
        let mut root = thread.post;

        root.reply_count = root.reply_count.max(thread.reply_count);
        self.thread.thread_root_post = Some(root);

        self.threads.thread_last_read_at.remove(&thread.id);
        self.threads.thread_read_suppressed.remove(&thread.id);
    }

    fn set_selected_thread(&mut self, root_id: String) {
        if self.thread.selected_thread.as_deref() == Some(&root_id) {
            return;
        }
        self.close_thread();
        self.thread.selected_thread = Some(root_id.clone());
        self.thread.thread_channel_id = self.selected_channel.clone();
        self.thread.thread_root_post = self
            .posts
            .posts
            .iter()
            .find(|post| post.id == root_id)
            .cloned();

        self.threads.thread_last_read_at.remove(&root_id);
        self.threads.thread_read_suppressed.remove(&root_id);
    }

    pub fn begin_operation(&mut self, kind: OperationKind) {
        *self.pending_operations.entry(kind).or_default() += 1;
    }

    pub fn finish_operation(&mut self, kind: OperationKind) {
        if let Some(count) = self.pending_operations.get_mut(&kind) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.pending_operations.remove(&kind);
            }
        }
    }

    fn pending(&self, kind: OperationKind) -> usize {
        self.pending_operations.get(&kind).copied().unwrap_or(0)
    }

    pub fn is_busy(&self) -> bool {
        !self.pending_operations.is_empty()
    }

    pub fn posts_loading(&self) -> bool {
        self.pending(OperationKind::Posts) > 0 || self.pending(OperationKind::OlderPosts) > 0
    }

    pub fn channels_loading(&self) -> bool {
        self.pending(OperationKind::Channels) > 0
    }

    pub fn thread_loading(&self) -> bool {
        self.pending(OperationKind::Thread) > 0
    }

    pub fn sending(&self) -> bool {
        self.pending(OperationKind::SendPost) > 0
    }

    pub(crate) fn clear_pending_requests(&mut self) {
        self.pending_operations.clear();
        self.pending_reactions.clear();
        if self.posts.unread_window_loading {
            self.posts.latest_loaded = true;
            self.posts.viewing_latest_messages = true;
            self.posts.jump_to_latest = true;
        }
        self.posts.open_at_unread = false;
        self.posts.unread_window_loading = false;
        self.posts.refresh_pending = false;
        self.posts.refresh_failed = false;
        self.posts.refresh_floor = 0;
        self.thread.thread_open_at_unread = false;
        self.thread.thread_unread_pages = 0;
        self.thread.thread_refresh_pending = false;
        self.thread.thread_refresh = false;
        self.unread.pending_mute.clear();
        self.pending_leave_channels.clear();
        self.unread.pending_read_channels.clear();
        self.threads.pending_thread_reads.clear();
        self.threads.pending_follows.clear();
        self.threads.pending_follow_teams.clear();
        self.favorites.pending.clear();
        self.pinned.pending.clear();
        self.pinned.loading = false;
        self.members.loading = false;
        self.presence.clear_pending();
        self.custom_statuses.clear_pending();
        self.reactor_names.clear_pending();
        self.own_status.loading = false;
        self.own_status.updating = false;
        self.custom_emoji.load.clear_pending();
        self.custom_emoji.clear_pending_lookups();
        self.recent_emoji.load.clear_pending();
        self.pending_notifications.clear();
    }

    pub(crate) fn clear_session_data(&mut self) {
        self.teams.clear();
        self.channels.clear();
        self.direct_channels.clear();
        self.channel_labels.clear();
        self.open_tab_channels.clear();
        self.selected_team = None;
        self.selected_channel = None;
        self.previous_channel = None;
        self.draft.clear();
        self.drafts.clear();
        self.unread = UnreadState::default();
        self.pending_notifications.clear();
        self.posts = PostsState {
            jump_generation: self.posts.jump_generation.wrapping_add(1),
            ..PostsState::default()
        };
        self.pinned = PinnedState::default();
        self.members = MembersState::default();
        self.custom_emoji = CustomEmojiState::default();
        self.recent_emoji = RecentEmojiState::default();
        self.presence = PresenceState::default();
        self.custom_statuses = CustomStatusState::default();
        self.reactor_names = ReactorNamesState::default();
        self.own_status = OwnStatusState::default();
        self.thread = ThreadState {
            thread_generation: self.thread.thread_generation.wrapping_add(1),
            ..ThreadState::default()
        };
        self.threads = ThreadsState {
            threads_generation: self.threads.threads_generation.wrapping_add(1),
            tray_generation: self.threads.tray_generation.wrapping_add(1),
            ..ThreadsState::default()
        };
        self.own_thread_ids.clear();
        self.favorites = FavoritesState {
            generation: self.favorites.generation.wrapping_add(1),
            ..FavoritesState::default()
        };
        self.pending_operations.clear();
        self.pending_reactions.clear();
        self.pending_leave_channels.clear();
    }

    pub fn reset_session(&mut self) {
        self.login_generation = self.login_generation.wrapping_add(1);
        self.data_generation = self.data_generation.wrapping_add(1);
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.unread_generation = self.unread_generation.wrapping_add(1);
        self.navigation_generation = self.navigation_generation.wrapping_add(1);
        self.api = None;
        self.password.zeroize();
        self.clear_session_data();
        self.notices.clear();
    }
}

pub(crate) fn newest_root_post_at(posts: &[Post]) -> Option<i64> {
    posts
        .iter()
        .filter(|post| post.root_id.is_empty())
        .map(|post| post.create_at)
        .max()
}

#[cfg(test)]
#[path = "../tests/state/mod.rs"]
mod tests;
