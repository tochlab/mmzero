use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use crate::display;
use crate::download::DownloadError;
use crate::images::{DecodedImage, ImageKey};
use crate::mattermost::{
    ApiClient, ApiError, Channel, ChannelUnread, MentionUser, PAGE_SIZE, Post, PostsPage,
    THREADS_PAGE_SIZE, Team, ThreadPage, ThreadsPage, UnreadSnapshot, UserProfile, UserThread,
};

mod events;
mod posts;
mod unread;

pub use events::{Action, UiEvent};
pub(crate) use posts::{enforce_text_budget, normalize_thread_page};
pub(crate) use unread::{merge_navigation_times, sort_channel_list};

pub const MAX_HISTORY_POSTS: usize = 2_000;
pub const MAX_THREAD_POSTS: usize = 1_000;
/// Message shown everywhere a Mattermost session has expired and the user must
/// sign in again. Kept in one place so every path tells the same story.
pub const SESSION_EXPIRED_MESSAGE: &str =
    "Your Mattermost session has expired. Please sign in again.";
/// Ceiling on the combined text (bytes of `message`) kept for one channel.
/// [`MAX_HISTORY_POSTS`] bounds the post count, but a server could still make
/// individual messages very large; this caps the aggregate so rendering and
/// copying stay predictable regardless.
pub const MAX_HISTORY_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Same idea as [`MAX_HISTORY_TEXT_BYTES`], for the replies of one thread.
pub const MAX_THREAD_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Minimum interval between "channel viewed" requests. Realtime messages can
/// arrive in bursts; without this limit every new message would trigger a
/// separate request while the user is reading the channel.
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

/// Channel history: loaded posts and the flags that drive older-page loading,
/// sticking to the bottom and keeping the scroll anchor while older posts are
/// prepended.
pub struct PostsState {
    pub posts: Vec<Post>,
    pub can_load_older: bool,
    pub viewing_latest_messages: bool,
    pub jump_to_latest: bool,
    /// Post that must stay at the top after older history has been prepended.
    pub scroll_anchor_post_id: Option<String>,
    /// A refresh postponed because the client was busy when realtime
    /// reconnected.
    pub pending_refresh_posts: Option<String>,
}

impl Default for PostsState {
    fn default() -> Self {
        Self {
            posts: Vec::new(),
            can_load_older: false,
            viewing_latest_messages: true,
            jump_to_latest: false,
            scroll_anchor_post_id: None,
            pending_refresh_posts: None,
        }
    }
}

/// The currently open thread view. It lives independently of the channel
/// history, keeping its own root post and replies.
pub struct ThreadState {
    pub selected_thread: Option<String>,
    pub thread_posts: Vec<Post>,
    pub thread_generation: u64,
    pub can_load_older_thread: bool,
    pub thread_viewing_latest: bool,
    pub thread_jump_to_latest: bool,
    pub thread_scroll_anchor_post_id: Option<String>,
    pub thread_root_post: Option<Post>,
    pub thread_channel_id: Option<String>,
    pub thread_last_reply_at: i64,
    pub thread_draft: String,
}

impl Default for ThreadState {
    fn default() -> Self {
        Self {
            selected_thread: None,
            thread_posts: Vec::new(),
            thread_generation: 0,
            can_load_older_thread: false,
            thread_viewing_latest: true,
            thread_jump_to_latest: false,
            thread_scroll_anchor_post_id: None,
            thread_root_post: None,
            thread_channel_id: None,
            thread_last_reply_at: 0,
            thread_draft: String::new(),
        }
    }
}

/// Server-authoritative tray icon signal. Only server responses flip the
/// states; local state (viewing a channel, marking a thread read) never moves
/// the signal directly and merely schedules a fresh server poll. `Unknown`
/// means no server answer has arrived yet this session and is shown with a
/// local approximation so the icon is not wrong for the very first frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TraySignal {
    #[default]
    Unknown,
    Read,
    Unread,
}

/// Followed threads in the selected team plus the global "any followed thread
/// is unread" signal used for the tray icon.
#[derive(Default)]
pub struct ThreadsState {
    pub threads: Vec<UserThread>,
    pub threads_total: i64,
    pub threads_has_more: bool,
    pub threads_loaded: bool,
    /// The global "any followed thread on the server is unread" signal, driven
    /// only by the combined unread poll (`UnreadRefreshed`). Local read marks
    /// and the visible list never set it directly.
    pub tray_signal: TraySignal,
    /// The last followed-threads request failed, so the list may be incomplete.
    pub threads_load_failed: bool,
    pub threads_generation: u64,
    /// Generation of the light "any followed thread is unread" poll. A stale
    /// poll answer is dropped so it cannot overwrite a fresher one.
    pub tray_generation: u64,
    pub pending_thread_reads: HashSet<String>,
    pub thread_last_read_at: HashMap<String, i64>,
}

/// Server-derived unread counters and the local read markers that throttle
/// "channel viewed" requests.
#[derive(Default)]
pub struct UnreadState {
    pub unread: HashMap<String, ChannelUnread>,
    pub unread_initialized: bool,
    pub last_read_post_by_channel: HashMap<String, String>,
    pub pending_read_channels: HashSet<String>,
    pub last_read_request_at: HashMap<String, Instant>,
    /// Thread replies locally acknowledged by the per-thread read endpoint,
    /// but not yet covered by the channel's own read watermark. The channel
    /// unread endpoint still counts these replies until the channel is viewed.
    pub thread_read_adjustments: HashMap<String, ThreadReadAdjustment>,
    pub pending_thread_read_adjustments: HashMap<String, ThreadReadAdjustment>,
}

#[derive(Clone, Debug, Default)]
pub struct ThreadReadAdjustment {
    pub channel_id: String,
    pub read_at: i64,
    pub replies: i64,
    pub mentions: i64,
}

pub struct AppState {
    pub server_url: String,
    pub username: String,
    pub password: String,
    pub api: Option<ApiClient>,

    pub teams: Vec<Team>,
    pub channels: Vec<Channel>,
    pub direct_channels: Vec<Channel>,
    pub channel_labels: HashMap<String, String>,
    pub selected_team: Option<String>,
    pub preferred_team_id: String,
    pub selected_channel: Option<String>,
    pub previous_channel: Option<String>,

    pub draft: String,
    pub drafts: HashMap<String, String>,

    /// Channel history and its scroll/read state.
    pub posts: PostsState,
    /// The currently open thread view.
    pub thread: ThreadState,
    /// The followed-threads list and per-thread read tracking.
    pub threads: ThreadsState,
    /// Server-derived unread counters and local read markers.
    pub unread: UnreadState,

    pub status: String,
    pub status_is_error: bool,
    pub busy: bool,
    pub ws_connected: bool,
    /// Whether the native window is visible, focused, and not minimized. The
    /// UI refreshes this before processing events each frame.
    pub window_active: bool,

    pub pending_operations: HashMap<OperationKind, usize>,
    pub data_generation: u64,
    /// Generation of the latest-page refresh; separate from `data_generation`
    /// so a refresh does not invalidate an in-flight older-page load.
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
            password: String::new(),
            api: None,
            teams: Vec::new(),
            channels: Vec::new(),
            direct_channels: Vec::new(),
            channel_labels: HashMap::new(),
            selected_team: None,
            preferred_team_id: String::new(),
            selected_channel: None,
            previous_channel: None,
            draft: String::new(),
            drafts: HashMap::new(),
            posts: PostsState::default(),
            thread: ThreadState::default(),
            threads: ThreadsState::default(),
            unread: UnreadState::default(),
            status: String::new(),
            status_is_error: false,
            busy: false,
            ws_connected: false,
            // Keep the state-only API's historical behavior; the UI overwrites
            // this from viewport state before handling any events.
            window_active: true,
            pending_operations: HashMap::new(),
            data_generation: 0,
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

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.status_is_error = false;
    }

    pub fn set_error_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.status_is_error = true;
    }

    pub fn clear_status(&mut self) {
        self.status.clear();
        self.status_is_error = false;
    }

    /// Time until a throttled read request for the current channel may be
    /// retried. The UI uses it to repaint when a message arrived during the
    /// throttle interval, so the channel does not stay unread while the user is
    /// already looking at its latest message.
    pub fn channel_read_retry_delay(&self) -> Option<Duration> {
        let channel_id = self.selected_channel.as_deref()?;
        let elapsed = self.unread.last_read_request_at.get(channel_id)?.elapsed();
        (elapsed < READ_REQUEST_INTERVAL).then(|| READ_REQUEST_INTERVAL - elapsed)
    }

    /// Returns a refresh postponed because the client was busy when realtime
    /// reconnected. The channel must still be open, otherwise it is dropped.
    pub fn take_pending_refresh_posts(&mut self) -> Option<Action> {
        if self.busy {
            return None;
        }
        let channel_id = self.posts.pending_refresh_posts.take()?;
        (self.selected_channel.as_deref() == Some(channel_id.as_str()))
            .then_some(Action::RefreshPosts(channel_id))
    }

    pub fn is_known_channel(&self, channel_id: &str) -> bool {
        self.channels
            .iter()
            .chain(self.direct_channels.iter())
            .any(|channel| channel.id == channel_id)
    }

    pub(crate) fn is_direct_channel(&self, channel_id: &str) -> bool {
        self.direct_channels
            .iter()
            .any(|channel| channel.id == channel_id && channel.channel_type == "D")
    }

    /// The tray icon distinguishes direct messages from other unread activity:
    /// DMs include every message, while team channels, group conversations,
    /// and followed threads share the lower-priority indicator. Channels use
    /// the live per-server unread snapshot; the thread portion is the
    /// server-authoritative `TraySignal`, with the locally loaded list as a
    /// fallback only until the first server answer arrives (`Unknown`).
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
        self.threads.threads_generation = self.threads.threads_generation.wrapping_add(1);
        self.close_thread();
        self.posts.posts.clear();
        self.posts.can_load_older = false;
        self.channels.clear();
        self.unread.unread.clear();
        self.unread.unread_initialized = false;
        self.threads.threads.clear();
        self.threads.threads_total = 0;
        self.threads.threads_has_more = false;
        self.threads.threads_loaded = false;
        self.threads.threads_load_failed = false;
        self.posts.viewing_latest_messages = true;
        self.draft.clear();
        self.drafts.clear();
        self.posts.scroll_anchor_post_id = None;
        self.thread.thread_scroll_anchor_post_id = None;
        self.posts.pending_refresh_posts = None;
        self.begin_operation(OperationKind::Channels);
        self.set_status("Loading channels…");
        self.data_generation
    }

    /// Starts a threads refresh; `reset` replaces the list, otherwise the next
    /// page is appended. Returns the generation and the cursor for the page.
    pub fn begin_threads_load(&mut self, reset: bool) -> Option<(u64, Option<String>)> {
        if !reset && (!self.threads.threads_has_more || self.threads.threads.is_empty()) {
            return None;
        }
        self.threads.threads_generation = self.threads.threads_generation.wrapping_add(1);
        let before = if reset {
            None
        } else {
            self.threads.threads.last().map(|thread| thread.id.clone())
        };
        Some((self.threads.threads_generation, before))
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
        self.selected_channel = Some(channel_id);
        self.data_generation = self.data_generation.wrapping_add(1);
        self.posts.posts.clear();
        self.posts.can_load_older = false;
        self.posts.viewing_latest_messages = true;
        self.posts.jump_to_latest = true;
        self.posts.scroll_anchor_post_id = None;
        self.posts.pending_refresh_posts = None;
        self.begin_operation(OperationKind::Posts);
        self.set_status("Loading messages…");
        self.data_generation
    }

    pub fn prepare_load_thread(&mut self, root_id: String) -> u64 {
        self.set_selected_thread(root_id);
        self.begin_operation(OperationKind::Thread);
        self.set_status("Loading thread…");
        self.thread.thread_generation
    }

    /// Whether an older-posts page can be requested right now.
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

    /// Whether an older-thread page can be requested right now.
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

    /// Starts a latest-page refresh and returns the data and refresh
    /// generations the response must match.
    pub fn begin_refresh_posts(&mut self) -> (u64, u64) {
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        (self.data_generation, self.refresh_generation)
    }

    pub fn begin_navigation_refresh(&mut self) -> u64 {
        self.navigation_generation = self.navigation_generation.wrapping_add(1);
        self.navigation_generation
    }

    pub fn begin_unread_refresh(&mut self) -> u64 {
        self.unread_generation = self.unread_generation.wrapping_add(1);
        self.unread.unread_initialized = false;
        self.unread_generation
    }

    /// Starts a light tray poll and returns its generation.
    pub fn begin_tray_threads_refresh(&mut self) -> u64 {
        self.threads.tray_generation = self.threads.tray_generation.wrapping_add(1);
        self.threads.tray_generation
    }

    pub fn close_thread(&mut self) {
        self.thread.thread_generation = self.thread.thread_generation.wrapping_add(1);
        self.thread.selected_thread = None;
        self.thread.thread_root_post = None;
        self.thread.thread_channel_id = None;
        self.thread.thread_last_reply_at = 0;
        self.thread.thread_posts.clear();
        self.thread.can_load_older_thread = false;
        self.thread.thread_viewing_latest = true;
        self.thread.thread_jump_to_latest = true;
        self.thread.thread_draft.clear();
    }

    /// Opens a thread chosen in the threads list. The channel that owns the
    /// thread is remembered so replies go to the right place.
    pub fn select_thread(&mut self, thread: UserThread) {
        self.thread.thread_generation = self.thread.thread_generation.wrapping_add(1);
        self.thread.selected_thread = Some(thread.id.clone());
        self.thread.thread_channel_id = Some(thread.post.channel_id.to_string());
        self.thread.thread_last_reply_at = thread.last_reply_at.max(thread.post.create_at);
        let mut root = thread.post;
        // The thread list keeps the reply count next to the root post; the
        // embedded post does not always repeat it, so the screen would show
        // "0 ответов" until the first reply arrives.
        root.reply_count = root.reply_count.max(thread.reply_count);
        self.thread.thread_root_post = Some(root);
        self.thread.thread_posts.clear();
        self.thread.can_load_older_thread = false;
        self.thread.thread_viewing_latest = true;
        self.thread.thread_jump_to_latest = true;
        self.thread.thread_draft.clear();
        // Opening a thread again offers a fresh chance to mark it read. A
        // previously failed read must not block the next attempt forever (the
        // timestamp is recorded again after a successful mark).
        self.threads.thread_last_read_at.remove(&thread.id);
    }

    fn set_selected_thread(&mut self, root_id: String) {
        if self.thread.selected_thread.as_deref() == Some(&root_id) {
            return;
        }
        self.thread.thread_generation = self.thread.thread_generation.wrapping_add(1);
        self.thread.selected_thread = Some(root_id.clone());
        self.thread.thread_channel_id = self.selected_channel.clone();
        self.thread.thread_root_post = self
            .posts
            .posts
            .iter()
            .find(|post| post.id == root_id)
            .cloned();
        self.thread.thread_last_reply_at = 0;
        self.thread.thread_posts.clear();
        self.thread.can_load_older_thread = false;
        self.thread.thread_viewing_latest = true;
        self.thread.thread_jump_to_latest = true;
        self.thread.thread_draft.clear();
        // Opening a thread again offers a fresh chance to mark it read. A
        // previously failed read must not block the next attempt forever (the
        // timestamp is recorded again after a successful mark).
        self.threads.thread_last_read_at.remove(&root_id);
    }

    pub fn begin_operation(&mut self, kind: OperationKind) {
        *self.pending_operations.entry(kind).or_default() += 1;
        self.busy = true;
    }

    pub fn finish_operation(&mut self, kind: OperationKind) {
        if let Some(count) = self.pending_operations.get_mut(&kind) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.pending_operations.remove(&kind);
            }
        }
        self.busy = !self.pending_operations.is_empty();
    }

    pub fn reset_session(&mut self) {
        self.login_generation = self.login_generation.wrapping_add(1);
        self.data_generation = self.data_generation.wrapping_add(1);
        self.refresh_generation = self.refresh_generation.wrapping_add(1);
        self.thread.thread_generation = self.thread.thread_generation.wrapping_add(1);
        self.unread_generation = self.unread_generation.wrapping_add(1);
        self.navigation_generation = self.navigation_generation.wrapping_add(1);
        self.api = None;
        self.teams.clear();
        self.channels.clear();
        self.direct_channels.clear();
        self.channel_labels.clear();
        self.posts.posts.clear();
        self.thread.thread_posts.clear();
        self.selected_team = None;
        self.selected_channel = None;
        self.thread.selected_thread = None;
        self.previous_channel = None;
        self.unread.unread.clear();
        self.unread.unread_initialized = false;
        self.unread.last_read_post_by_channel.clear();
        self.unread.pending_read_channels.clear();
        self.unread.last_read_request_at.clear();
        self.unread.thread_read_adjustments.clear();
        self.unread.pending_thread_read_adjustments.clear();
        self.draft.clear();
        self.drafts.clear();
        self.thread.thread_draft.clear();
        self.password.zeroize();
        self.posts.can_load_older = false;
        self.thread.can_load_older_thread = false;
        self.posts.viewing_latest_messages = true;
        self.thread.thread_viewing_latest = true;
        self.posts.jump_to_latest = false;
        self.thread.thread_jump_to_latest = false;
        self.posts.scroll_anchor_post_id = None;
        self.thread.thread_scroll_anchor_post_id = None;
        self.posts.pending_refresh_posts = None;
        self.threads.threads.clear();
        self.threads.threads_total = 0;
        self.threads.threads_has_more = false;
        self.threads.threads_loaded = false;
        self.threads.threads_load_failed = false;
        self.threads.tray_signal = TraySignal::Unknown;
        self.threads.threads_generation = self.threads.threads_generation.wrapping_add(1);
        self.threads.tray_generation = self.threads.tray_generation.wrapping_add(1);
        self.thread.thread_root_post = None;
        self.thread.thread_channel_id = None;
        self.thread.thread_last_reply_at = 0;
        self.threads.pending_thread_reads.clear();
        self.threads.thread_last_read_at.clear();
        self.ws_connected = false;
        self.pending_operations.clear();
        self.busy = false;
        self.status_is_error = false;
    }
}

pub(crate) fn newest_post_at(posts: &[Post]) -> Option<i64> {
    posts.iter().map(|post| post.create_at).max()
}

#[cfg(test)]
mod tests;
