use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use zeroize::Zeroize;

use crate::display;
use crate::download::DownloadError;
use crate::images::{DecodedImage, ImageKey};
use crate::mattermost::{
    ApiClient, ApiError, Channel, ChannelUnread, PAGE_SIZE, Post, PostsPage, THREADS_PAGE_SIZE,
    Team, ThreadPage, ThreadsPage, UnreadSnapshot, UserThread,
};

pub const MAX_HISTORY_POSTS: usize = 2_000;
pub const MAX_THREAD_POSTS: usize = 1_000;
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

pub enum UiEvent {
    CredentialsAccepted,
    LoggedIn {
        generation: u64,
        result: Result<LoginData, ApiError>,
    },
    ChannelsLoaded(Result<(u64, Vec<Channel>), ApiError>),
    NavigationLoaded(Result<(u64, Vec<Channel>, Vec<Channel>), ApiError>),
    PostsLoaded(Result<(u64, PostsPage), ApiError>),
    PostsRefreshed(Result<(u64, PostsPage), ApiError>),
    PostSent(Result<Post, ApiError>, String),
    ThreadLoaded(Result<(u64, String, ThreadPage), ApiError>),
    OlderThreadLoaded(Result<(u64, String, ThreadPage), ApiError>),
    OlderPostsLoaded(Result<(u64, Vec<Post>), ApiError>),
    WebSocketConnected {
        reconnect: bool,
    },
    WebSocketDisconnected {
        message: String,
        unauthorized: bool,
    },
    RealtimeWarning {
        message: String,
    },
    WebSocketPost {
        post: Post,
        edited: bool,
    },
    PostDeleted {
        post_id: String,
        channel_id: String,
    },
    UserAdded {
        user_id: String,
    },
    UserRemoved {
        user_id: String,
    },
    ChannelsChanged,
    ThreadsChanged,
    UnreadRefreshed(Result<(u64, UnreadSnapshot), ApiError>),
    ReadMarkSucceeded {
        channel_id: String,
        post_id: String,
        create_at: i64,
    },
    ReadMarkFailed {
        channel_id: String,
        post_id: String,
        error: ApiError,
    },
    ThreadsLoaded(Result<(u64, bool, ThreadsPage), ApiError>),
    ThreadMarkedRead {
        thread_id: String,
        timestamp: i64,
    },
    ThreadMarkFailed {
        thread_id: String,
        timestamp: i64,
        error: ApiError,
    },
    ImageLoaded {
        key: ImageKey,
        result: Result<DecodedImage, ApiError>,
    },
    FileDownloaded {
        file_id: String,
        file_name: String,
        result: Result<PathBuf, DownloadError>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    LoadChannels(String),
    LoadPosts(String),
    LoadThread(String),
    LoadOlderPosts,
    LoadOlderThread,
    RefreshPosts(String),
    RefreshUnread,
    RefreshNavigation,
    MarkChannelRead {
        channel_id: String,
        previous_channel_id: Option<String>,
        post_id: String,
        create_at: i64,
    },
    SendPost {
        channel_id: String,
        root_id: Option<String>,
        message: String,
    },
    RefreshThreads,
    LoadMoreThreads,
    MarkThreadRead {
        thread_id: String,
        timestamp: i64,
    },
    ExpireSession,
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

    pub pending_operations: HashMap<OperationKind, usize>,
    pub data_generation: u64,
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
            pending_operations: HashMap::new(),
            data_generation: 0,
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

    fn is_direct_channel(&self, channel_id: &str) -> bool {
        self.direct_channels
            .iter()
            .any(|channel| channel.id == channel_id && channel.channel_type == "D")
    }

    /// The tray icon represents only conversations the user asked to follow:
    /// direct messages, top-level messages in team channels, and followed
    /// threads. Group conversations and membership system posts are excluded.
    /// Channels use the live per-server unread snapshot; the thread portion is
    /// the server-authoritative `TraySignal`, with the locally loaded list as a
    /// fallback only until the first server answer arrives (`Unknown`).
    pub fn tray_has_unread(&self) -> bool {
        let team_unread = self.channels.iter().any(|channel| {
            self.unread
                .unread
                .get(&channel.id)
                .is_some_and(|unread| unread.is_unread())
        });
        let direct_unread = self.direct_channels.iter().any(|channel| {
            channel.channel_type == "D"
                && self
                    .unread
                    .unread
                    .get(&channel.id)
                    .is_some_and(|unread| unread.has_unread_all())
        });
        let thread_unread = match self.threads.tray_signal {
            TraySignal::Unread => true,
            TraySignal::Read => false,
            TraySignal::Unknown => self.threads.threads.iter().any(UserThread::is_unread),
        };
        team_unread || direct_unread || thread_unread
    }

    /// Counts of unread conversations split by navigation tab: `(channels,
    /// direct messages, threads)`. Channels use the per-server unread snapshot
    /// mirrored in `self.unread`; threads use the locally loaded list since the
    /// server only gives us a boolean signal (`TraySignal`), not a count. The
    /// thread count is therefore best-effort against the loaded pages.
    pub fn unread_counts(&self) -> (usize, usize, usize) {
        let channels = self
            .channels
            .iter()
            .filter(|channel| {
                self.unread
                    .unread
                    .get(&channel.id)
                    .is_some_and(|unread| unread.is_unread())
            })
            .count();
        let direct = self
            .direct_channels
            .iter()
            .filter(|channel| {
                channel.channel_type == "D"
                    && self
                        .unread
                        .unread
                        .get(&channel.id)
                        .is_some_and(|unread| unread.has_unread_all())
            })
            .count();
        let threads = self
            .threads
            .threads
            .iter()
            .filter(|t| t.is_unread())
            .count();
        (channels, direct, threads)
    }

    pub fn begin_login(&mut self) -> u64 {
        self.login_generation = self.login_generation.wrapping_add(1);
        self.begin_operation(OperationKind::Login);
        self.set_status("Подключение…");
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
        self.set_status("Загрузка каналов…");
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
        self.set_status("Загрузка сообщений…");
        self.data_generation
    }

    pub fn prepare_load_thread(&mut self, root_id: String) -> u64 {
        self.set_selected_thread(root_id);
        self.begin_operation(OperationKind::Thread);
        self.set_status("Загрузка ветки…");
        self.thread.thread_generation
    }

    pub fn prepare_older_posts(&mut self) -> Option<(u64, String, String)> {
        if !self.posts.can_load_older || self.posts.posts.len() >= MAX_HISTORY_POSTS {
            return None;
        }
        let channel_id = self.selected_channel.clone()?;
        let oldest = self.posts.posts.first()?.id.clone();
        self.begin_operation(OperationKind::OlderPosts);
        self.posts.viewing_latest_messages = false;
        self.set_status("Загрузка предыдущих сообщений…");
        Some((self.data_generation, channel_id, oldest))
    }

    pub fn prepare_older_thread(&mut self) -> Option<(u64, String, String, i64)> {
        if !self.thread.can_load_older_thread || self.thread.thread_posts.len() >= MAX_THREAD_POSTS
        {
            return None;
        }
        let root_id = self.thread.selected_thread.clone()?;
        let oldest = self.thread.thread_posts.first()?;
        let oldest_id = oldest.id.clone();
        let oldest_create_at = oldest.create_at;
        if self
            .pending_operations
            .get(&OperationKind::Thread)
            .copied()
            .unwrap_or(0)
            > 0
        {
            return None;
        }
        self.begin_operation(OperationKind::Thread);
        self.thread.thread_viewing_latest = false;
        Some((
            self.thread.thread_generation,
            root_id,
            oldest_id,
            oldest_create_at,
        ))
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
        self.thread.thread_channel_id = Some(thread.post.channel_id.clone());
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

    pub fn mark_current_channel_read(&mut self) -> Option<Action> {
        let channel_id = self.selected_channel.clone()?;
        let latest = self.posts.posts.last()?;
        let now = Instant::now();
        if !self.posts.viewing_latest_messages
            || self.unread.last_read_post_by_channel.get(&channel_id) == Some(&latest.id)
            || self.unread.pending_read_channels.contains(&channel_id)
            || self
                .unread
                .last_read_request_at
                .get(&channel_id)
                .is_some_and(|last| now.duration_since(*last) < READ_REQUEST_INTERVAL)
        {
            return None;
        }
        self.unread
            .last_read_request_at
            .insert(channel_id.clone(), now);
        self.unread.pending_read_channels.insert(channel_id.clone());
        Some(Action::MarkChannelRead {
            channel_id,
            previous_channel_id: self.previous_channel.clone(),
            post_id: latest.id.clone(),
            create_at: latest.create_at,
        })
    }

    pub fn mark_current_thread_read(&mut self) -> Option<Action> {
        let thread_id = self.thread.selected_thread.clone()?;
        // A thread without a known channel cannot be opened, let alone read.
        self.thread.thread_channel_id.as_ref()?;
        if !self.thread.thread_viewing_latest {
            return None;
        }
        // Marking a thread read requires a server-side membership (following
        // or participating). A thread opened from a channel may have none, and
        // the server answers 404. Skip it when the followed-threads list is
        // fully known and does not contain this thread.
        let maybe_followed = !self.threads.threads_loaded
            || self.threads.threads_load_failed
            || self.threads.threads_has_more
            || self
                .threads
                .threads
                .iter()
                .any(|thread| thread.id == thread_id);
        if !maybe_followed {
            return None;
        }
        let latest = self
            .thread
            .thread_posts
            .last()
            .map(|post| post.create_at)
            .unwrap_or(self.thread.thread_last_reply_at);
        if latest <= 0
            || self.threads.pending_thread_reads.contains(&thread_id)
            || self
                .threads
                .thread_last_read_at
                .get(&thread_id)
                .is_some_and(|timestamp| *timestamp >= latest)
        {
            return None;
        }
        self.threads.pending_thread_reads.insert(thread_id.clone());
        Some(Action::MarkThreadRead {
            thread_id,
            timestamp: latest,
        })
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

    fn expire_session(&mut self) -> Vec<Action> {
        self.reset_session();
        self.set_error_status("Сессия Mattermost истекла. Войдите снова.");
        vec![Action::ExpireSession]
    }

    fn handle_api_error(&mut self, error: &ApiError) -> Vec<Action> {
        if error.is_unauthorized() {
            self.expire_session()
        } else {
            self.set_error_status(error.to_string());
            Vec::new()
        }
    }

    pub fn apply_event(&mut self, event: UiEvent) -> Vec<Action> {
        let mut actions = Vec::new();
        match event {
            UiEvent::CredentialsAccepted => {}
            UiEvent::LoggedIn { generation, result } => {
                if generation != self.login_generation {
                    return actions;
                }
                match result {
                    Ok(login) => {
                        self.password.zeroize();
                        self.api = Some(login.api);
                        self.teams = login.teams;
                        self.set_direct_channels(login.direct_channels);
                        self.unread.unread.clear();
                        self.unread.unread_initialized = false;
                        self.unread.last_read_post_by_channel.clear();
                        self.unread.pending_read_channels.clear();
                        self.threads.threads.clear();
                        self.threads.threads_total = 0;
                        self.threads.threads_has_more = false;
                        self.threads.threads_loaded = false;
                        self.threads.threads_load_failed = false;
                        self.threads.tray_signal = TraySignal::Unknown;
                        self.threads.thread_last_read_at.clear();
                        self.threads.pending_thread_reads.clear();
                        self.clear_status();
                        let preferred = self
                            .teams
                            .iter()
                            .find(|team| {
                                !self.preferred_team_id.is_empty()
                                    && team.id == self.preferred_team_id
                            })
                            .or_else(|| self.teams.first());
                        if let Some(team) = preferred {
                            actions.push(Action::LoadChannels(team.id.clone()));
                        } else {
                            self.set_error_status("Аккаунт не состоит ни в одной команде");
                        }
                    }
                    Err(ApiError::Unauthorized) => {
                        self.set_error_status("Неверное имя пользователя или пароль");
                    }
                    Err(error) => self.set_error_status(error.to_string()),
                }
            }
            UiEvent::ChannelsLoaded(result) => match result {
                Ok((generation, channels)) if generation == self.data_generation => {
                    self.set_channels(channels);
                    self.unread_generation = self.unread_generation.wrapping_add(1);
                    self.unread.unread_initialized = false;
                    self.set_status(format!("Каналов: {}", self.channels.len()));
                    actions.push(Action::RefreshUnread);
                    actions.push(Action::RefreshThreads);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::NavigationLoaded(result) => match result {
                Ok((generation, channels, direct_channels))
                    if generation == self.navigation_generation =>
                {
                    self.set_channels(channels);
                    self.set_direct_channels(direct_channels);
                    if let Some(selected) = self.selected_channel.clone()
                        && !self.is_known_channel(&selected)
                    {
                        self.close_thread();
                        self.posts.posts.clear();
                        self.selected_channel = None;
                        self.posts.can_load_older = false;
                    }
                    actions.push(Action::RefreshUnread);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::PostsLoaded(result) => match result {
                Ok((generation, page)) if generation == self.data_generation => {
                    let newest_post = newest_post_at(&page.posts);
                    self.posts.can_load_older = page.has_older;
                    self.posts.posts = page.posts;
                    enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
                    if let Some(channel_id) = self.selected_channel.clone() {
                        self.set_channel_latest_post_time(&channel_id, newest_post);
                        self.drop_membership_system_posts_from_unread(&channel_id);
                    }
                    self.set_status(format!("Сообщений: {}", self.posts.posts.len()));
                    if let Some(root_id) = self.thread.selected_thread.clone() {
                        actions.push(Action::LoadThread(root_id));
                    }
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::PostsRefreshed(result) => match result {
                Ok((generation, page)) if generation == self.data_generation => {
                    if let Some(channel_id) = self.selected_channel.clone() {
                        self.merge_refreshed_posts(&channel_id, page);
                    }
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::PostSent(result, sent_message) => match result {
                Ok(post) => {
                    // Clear only the text that was actually submitted. The user
                    // may have typed more while the request was in flight, and
                    // that new text must survive the response.
                    let submitted = |draft: &str| draft.trim() == sent_message;
                    // The draft belongs to the channel it was typed in. Clear
                    // that channel's saved draft even when the user switched
                    // away before the server answered.
                    if post.root_id.is_empty()
                        && self
                            .drafts
                            .get(&post.channel_id)
                            .is_some_and(|draft| submitted(draft))
                    {
                        self.drafts.remove(&post.channel_id);
                    }
                    if self.selected_channel.as_deref() == Some(post.channel_id.as_str()) {
                        if post.root_id.is_empty() {
                            if submitted(&self.draft) {
                                self.draft.clear();
                            }
                        } else if self.thread.selected_thread.as_deref()
                            == Some(post.root_id.as_str())
                            && submitted(&self.thread.thread_draft)
                        {
                            self.thread.thread_draft.clear();
                        }
                    }
                    self.clear_status();
                    self.apply_own_post(post);
                }
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::ThreadLoaded(result) => match result {
                Ok((generation, root_id, page))
                    if generation == self.thread.thread_generation
                        && self.thread.selected_thread.as_deref() == Some(&root_id) =>
                {
                    let page = normalize_thread_page(&root_id, page);
                    self.thread.thread_posts = page.posts;
                    enforce_text_budget(&mut self.thread.thread_posts, MAX_THREAD_TEXT_BYTES);
                    self.thread.thread_last_reply_at = self.thread.thread_last_reply_at.max(
                        self.thread
                            .thread_posts
                            .last()
                            .map(|post| post.create_at)
                            .unwrap_or(0),
                    );
                    self.thread.can_load_older_thread = page.has_older;
                    self.thread.thread_viewing_latest = true;
                    self.thread.thread_jump_to_latest = true;
                    self.clear_status();
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::OlderThreadLoaded(result) => match result {
                Ok((generation, root_id, page))
                    if generation == self.thread.thread_generation
                        && self.thread.selected_thread.as_deref() == Some(&root_id) =>
                {
                    self.prepend_older_thread(&root_id, page);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::OlderPostsLoaded(result) => match result {
                Ok((generation, older_posts)) if generation == self.data_generation => {
                    self.prepend_older_posts(older_posts);
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::WebSocketConnected { reconnect } => {
                self.ws_connected = true;
                if reconnect {
                    // Channel totals are only refreshed together with the
                    // navigation list. Re-reading unread counters from the old
                    // totals would hide messages that arrived while the socket
                    // was down, so reload the list first; it requests a fresh
                    // unread snapshot with the new totals.
                    if self.selected_team.is_some() {
                        actions.push(Action::RefreshNavigation);
                    } else {
                        actions.push(Action::RefreshUnread);
                    }
                    actions.push(Action::RefreshThreads);
                }
                if let Some(channel_id) = self.selected_channel.clone() {
                    if self.busy {
                        self.posts.pending_refresh_posts = Some(channel_id);
                    } else {
                        actions.push(Action::RefreshPosts(channel_id));
                    }
                }
            }
            UiEvent::WebSocketDisconnected {
                message,
                unauthorized,
            } => {
                self.ws_connected = false;
                if unauthorized {
                    actions.extend(self.expire_session());
                } else {
                    self.set_status(format!("Realtime отключён; переподключение: {message}"));
                }
            }
            UiEvent::RealtimeWarning { message } => {
                self.set_status(format!("Realtime: {message}"));
            }
            UiEvent::WebSocketPost { post, edited } => {
                self.apply_realtime_post(post, edited);
            }
            UiEvent::PostDeleted {
                post_id,
                channel_id,
            } => {
                self.remove_post(&post_id, &channel_id);
            }
            UiEvent::UserAdded { user_id } | UiEvent::UserRemoved { user_id } => {
                if self.current_user_id() == Some(user_id.as_str()) {
                    actions.push(Action::RefreshNavigation);
                }
            }
            UiEvent::ChannelsChanged => actions.push(Action::RefreshNavigation),
            UiEvent::ThreadsChanged => actions.push(Action::RefreshThreads),
            UiEvent::UnreadRefreshed(result) => match result {
                Ok((generation, snapshot)) if generation == self.unread_generation => {
                    let failed_count = snapshot.failed.len();
                    // The combined unread poll also returns the server's answer
                    // for "any followed thread is unread". It is the single
                    // authority for the tray signal: a read thread may take a
                    // moment to propagate, but this answer is always newer than
                    // a locally cached one. `None` means the thread requests
                    // all failed, so keep the previous signal.
                    let thread_unread = snapshot.thread_unread;
                    self.apply_unread_snapshot(snapshot);
                    self.unread.unread_initialized = true;
                    self.threads.tray_signal = match thread_unread {
                        Some(true) => TraySignal::Unread,
                        Some(false) => TraySignal::Read,
                        None => self.threads.tray_signal,
                    };
                    if let Some(action) = self.mark_current_channel_read() {
                        actions.push(action);
                    }
                    if failed_count > 0 {
                        self.set_error_status(format!(
                            "Не удалось получить статус непрочитанного для {failed_count} каналов"
                        ));
                    }
                }
                Ok(_) => {}
                Err(error) => actions.extend(self.handle_api_error(&error)),
            },
            UiEvent::ReadMarkSucceeded {
                channel_id,
                post_id,
                create_at,
            } => {
                self.unread.pending_read_channels.remove(&channel_id);
                self.unread
                    .last_read_post_by_channel
                    .insert(channel_id.clone(), post_id);
                let unread = self.unread.unread.entry(channel_id.clone()).or_default();
                unread.msg_count = 0;
                unread.mention_count = 0;
                unread.all_msg_count = 0;
                unread.last_viewed_at = unread.last_viewed_at.max(create_at);
                if self.posts.viewing_latest_messages
                    && self.selected_channel.as_deref() == Some(&channel_id)
                {
                    self.unread.unread.remove(&channel_id);
                }
            }
            UiEvent::ReadMarkFailed {
                channel_id,
                post_id,
                error,
            } => {
                self.unread.pending_read_channels.remove(&channel_id);
                // Do not retry the same post on every frame if the server
                // rejects the read mark; a newer message will try again.
                self.unread
                    .last_read_post_by_channel
                    .insert(channel_id, post_id);
                actions.extend(self.handle_api_error(&error));
            }
            UiEvent::ThreadsLoaded(result) => match result {
                Ok((generation, reset, page)) if generation == self.threads.threads_generation => {
                    let page_len = page.threads.len();
                    let mut incoming = page.threads;
                    // A read-marked thread may still arrive as unread in a
                    // server snapshot that predates the read commit (the list
                    // refresh races with the PUT). Re-apply the local watermark:
                    // once we have marked a thread read up to its last reply,
                    // the authoritative state is read even if this page reports
                    // it as unread.
                    for thread in &mut incoming {
                        if let Some(read_at) = self.threads.thread_last_read_at.get(&thread.id)
                            && *read_at >= thread.last_reply_at
                        {
                            thread.unread_replies = 0;
                            thread.unread_mentions = 0;
                            thread.last_viewed_at = thread.last_viewed_at.max(*read_at);
                        }
                    }
                    if reset {
                        self.threads.threads = incoming;
                    } else {
                        for thread in incoming {
                            if !self
                                .threads
                                .threads
                                .iter()
                                .any(|existing| existing.id == thread.id)
                            {
                                self.threads.threads.push(thread);
                            }
                        }
                    }
                    self.threads.threads_total = page.total;
                    let loaded = self.threads.threads.len() as i64;
                    self.threads.threads_has_more = if page.total > 0 {
                        loaded < page.total
                    } else {
                        page_len == THREADS_PAGE_SIZE
                    };
                    self.threads.threads_loaded = true;
                    self.threads.threads_load_failed = false;
                    // The visible list is not the tray signal source: it covers
                    // only the current team's first page, while the icon comes
                    // from the combined unread poll across all teams. Local read
                    // marks never lift the signal; a fresh server poll does.
                }
                Ok(_) => {}
                Err(error) => {
                    self.threads.threads_loaded = true;
                    self.threads.threads_load_failed = true;
                    actions.extend(self.handle_api_error(&error));
                }
            },
            UiEvent::ThreadMarkedRead {
                thread_id,
                timestamp,
            } => {
                self.threads.pending_thread_reads.remove(&thread_id);
                self.threads
                    .thread_last_read_at
                    .insert(thread_id.clone(), timestamp);
                if let Some(thread) = self
                    .threads
                    .threads
                    .iter_mut()
                    .find(|thread| thread.id == thread_id)
                {
                    thread.unread_replies = 0;
                    thread.unread_mentions = 0;
                    thread.last_viewed_at = thread.last_viewed_at.max(timestamp);
                }
                // Marking a thread read does not flip the tray signal itself:
                // only a fresh combined unread poll (which the server answers
                // after this PUT committed) can move `tray_signal`. The list
                // entries are cleared here so badges stop showing a count while
                // the server confirms.
                actions.push(Action::RefreshUnread);
            }
            UiEvent::ThreadMarkFailed {
                thread_id,
                timestamp,
                error,
            } => {
                self.threads.pending_thread_reads.remove(&thread_id);
                // Do not retry the same timestamp on every frame.
                self.threads
                    .thread_last_read_at
                    .insert(thread_id, timestamp);
                actions.extend(self.handle_api_error(&error));
            }
            // Image cache updates are handled by the app shell before the event
            // reaches the state machine.
            UiEvent::ImageLoaded { .. } => {}
            // The app handles downloads: it needs the destination path and
            // may have to expire the session on an unauthorized response.
            UiEvent::FileDownloaded { .. } => {}
        }
        actions
    }

    fn set_channels(&mut self, mut channels: Vec<Channel>) {
        merge_navigation_times(&self.channels, &mut channels);
        self.channels = channels;
        self.rebuild_labels_and_sort();
    }

    fn set_direct_channels(&mut self, mut direct_channels: Vec<Channel>) {
        merge_navigation_times(&self.direct_channels, &mut direct_channels);
        self.direct_channels = direct_channels;
        self.rebuild_labels_and_sort();
    }

    /// Record the newest post from a freshly loaded latest-history page. The
    /// official client uses this only as a correction when it exceeds the
    /// server's `last_post_at`.
    fn set_channel_latest_post_time(&mut self, channel_id: &str, timestamp: Option<i64>) {
        let Some(timestamp) = timestamp else {
            return;
        };
        let mut order_changed = false;
        if let Some(channel) = self
            .channels
            .iter_mut()
            .chain(self.direct_channels.iter_mut())
            .find(|channel| channel.id == channel_id)
            && timestamp > channel.latest_post_at
        {
            order_changed = channel.latest_post_at.max(channel.last_post_at)
                != timestamp.max(channel.last_post_at);
            channel.latest_post_at = timestamp;
        }
        if order_changed {
            self.rebuild_labels_and_sort();
        }
    }

    fn rebuild_labels_and_sort(&mut self) {
        self.channel_labels.clear();
        for channel in self.channels.iter().chain(self.direct_channels.iter()) {
            self.channel_labels
                .insert(channel.id.clone(), display::channel_display_label(channel));
        }
        sort_channel_list(&mut self.channels, &self.channel_labels);
        sort_channel_list(&mut self.direct_channels, &self.channel_labels);
    }

    fn merge_refreshed_posts(&mut self, channel_id: &str, page: PostsPage) {
        let PostsPage {
            posts: refreshed,
            has_older,
        } = page;
        // Only root posts count towards the channel's recent-activity time;
        // thread replies live in threads and would otherwise reorder the
        // channel around activity that is not part of it.
        let newest_post = newest_post_at(&refreshed).filter(|timestamp| {
            refreshed
                .iter()
                .any(|post| post.root_id.is_empty() && post.create_at == *timestamp)
        });
        let newest_post_id = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .max_by_key(|post| post.create_at)
            .map(|post| post.id.clone());
        let refreshed_ids = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .map(|post| post.id.as_str())
            .collect::<HashSet<_>>();
        let window = refreshed
            .iter()
            .filter(|post| post.root_id.is_empty())
            .map(|post| post.create_at)
            .fold(None, |window: Option<(i64, i64)>, create_at| {
                Some(match window {
                    Some((oldest, newest)) => (oldest.min(create_at), newest.max(create_at)),
                    None => (create_at, create_at),
                })
            });
        // The refresh contains the newest page. A post inside that page's time
        // window which is no longer returned was deleted on the server, so drop
        // it instead of keeping a phantom message until the channel is
        // reopened. When the page was not full the server returned the whole
        // history, so missing posts older than the window are gone too. Posts
        // newer than the window may have arrived while the request was in
        // flight and are never removed here.
        if let Some((oldest, newest)) = window {
            self.posts.posts.retain(|post| {
                post.create_at > newest
                    || refreshed_ids.contains(post.id.as_str())
                    || (has_older && post.create_at < oldest)
            });
        }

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
                // The server view is newer, but keep the list position until
                // the sort below runs. This also picks up reply counts.
                existing.message = post.message;
                existing.reply_count = post.reply_count;
                existing.username = post.username;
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
                self.set_channel_latest_post_time(channel_id, Some(timestamp));
            }
        }
    }

    fn prepend_older_posts(&mut self, mut older_posts: Vec<Post>) {
        let returned = older_posts.len();
        let anchor = self.posts.posts.first().map(|post| post.id.clone());
        older_posts.retain(|older| !self.posts.posts.iter().any(|loaded| loaded.id == older.id));
        let inserted = !older_posts.is_empty();
        older_posts.append(&mut self.posts.posts);
        self.posts.posts = older_posts;
        self.posts.posts.sort_by_key(|post| post.create_at);
        let overflow = self.posts.posts.len().saturating_sub(MAX_HISTORY_POSTS);
        if overflow > 0 {
            self.posts.posts.drain(..overflow);
            self.set_status("Достигнут лимит локальной истории");
        }
        enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
        self.posts.can_load_older =
            returned == PAGE_SIZE && self.posts.posts.len() < MAX_HISTORY_POSTS;
        if overflow == 0 {
            self.clear_status();
        }
        if inserted {
            self.posts.scroll_anchor_post_id = anchor;
        }
    }

    fn prepend_older_thread(&mut self, root_id: &str, page: ThreadPage) {
        self.thread.can_load_older_thread = page.has_older;
        let anchor = self.thread.thread_posts.first().map(|post| post.id.clone());
        let mut page = normalize_thread_page(root_id, page);
        page.posts.retain(|post| {
            !self
                .thread
                .thread_posts
                .iter()
                .any(|loaded| loaded.id == post.id)
        });
        let inserted = !page.posts.is_empty();
        page.posts.append(&mut self.thread.thread_posts);
        page.posts.sort_by_key(|post| post.create_at);
        let overflow = page.posts.len().saturating_sub(MAX_THREAD_POSTS);
        if overflow > 0 {
            page.posts.drain(..overflow);
            self.thread.can_load_older_thread = false;
            self.set_status("Достигнут лимит локальной истории ветки");
        }
        enforce_text_budget(&mut page.posts, MAX_THREAD_TEXT_BYTES);
        self.thread.thread_posts = page.posts;
        if inserted {
            self.thread.thread_scroll_anchor_post_id = anchor;
        }
    }

    /// The server reports unread counts that include membership system
    /// messages. Such messages carry no real content, so once the channel
    /// history is loaded they are excluded from the local unread counters so
    /// they neither show a badge nor light up the tray icon. Snapshot filtering
    /// already did this for small unread windows; skip the subtraction then to
    /// avoid counting the same system posts twice.
    fn drop_membership_system_posts_from_unread(&mut self, channel_id: &str) {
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
            entry.all_msg_count = entry.all_msg_count.saturating_sub(system as i64);
        }
    }

    fn apply_unread_snapshot(&mut self, snapshot: UnreadSnapshot) {
        let known = self
            .channels
            .iter()
            .chain(self.direct_channels.iter())
            .map(|channel| channel.id.as_str())
            .collect::<HashSet<_>>();
        let previous = self.unread.unread.clone();
        self.unread
            .unread
            .retain(|channel_id, _| known.contains(channel_id.as_str()));
        for (channel_id, state) in snapshot.states {
            if known.contains(channel_id.as_str()) {
                self.unread.unread.insert(channel_id, state);
            }
        }
        // Keep the last known state for channels whose endpoint failed instead
        // of wiping their indicator because of a transient error.
        for channel_id in snapshot.failed {
            if let Some(state) = previous.get(&channel_id) {
                self.unread.unread.insert(channel_id, *state);
            }
        }
        for channel_id in &self.unread.pending_read_channels {
            if self.selected_channel.as_deref() != Some(channel_id.as_str()) {
                self.unread.unread.remove(channel_id);
            }
        }
        if self.posts.viewing_latest_messages
            && self.thread.selected_thread.is_none()
            && let Some(channel_id) = self.selected_channel.as_deref()
        {
            self.unread.unread.remove(channel_id);
        }
    }

    fn apply_realtime_post(&mut self, post: Post, edited: bool) {
        let channel_id = post.channel_id.clone();
        let create_at = post.create_at;
        let root_id = post.root_id.clone();
        let is_root = root_id.is_empty();
        let is_own = self.current_user_id() == Some(post.user_id.as_str());
        let is_membership_system_post = post.is_membership_system_post();
        let active_channel = self.selected_channel.as_deref() == Some(channel_id.as_str());
        // The thread screen keeps its own copy of the root post, so edits have
        // to reach it even when the root is no longer in the channel history.
        if edited && is_root {
            if let Some(root) = self
                .thread
                .thread_root_post
                .as_mut()
                .filter(|root| root.id == post.id)
            {
                let reply_count = root.reply_count;
                *root = post.clone();
                root.reply_count = root.reply_count.max(reply_count);
            }
            if let Some(thread) = self
                .threads
                .threads
                .iter_mut()
                .find(|thread| thread.id == post.id)
            {
                thread.post = post.clone();
            }
        }
        if active_channel {
            if !post.root_id.is_empty() {
                if self.thread.selected_thread.as_deref() == Some(post.root_id.as_str()) {
                    if edited {
                        if let Some(existing) = self
                            .thread
                            .thread_posts
                            .iter_mut()
                            .find(|existing| existing.id == post.id)
                        {
                            *existing = post;
                        }
                    } else {
                        self.insert_reply(post);
                    }
                } else if !edited
                    && let Some(root) = self
                        .posts
                        .posts
                        .iter_mut()
                        .find(|root| root.id == post.root_id)
                {
                    root.reply_count += 1;
                }
            } else if edited {
                if let Some(existing) = self
                    .posts
                    .posts
                    .iter_mut()
                    .find(|existing| existing.id == post.id)
                {
                    let reply_count = existing.reply_count;
                    *existing = post;
                    existing.reply_count = existing.reply_count.max(reply_count);
                }
            } else {
                self.insert_root_post(post);
            }
        }
        let mut is_new_post = false;
        if let Some(channel) = self
            .channels
            .iter_mut()
            .chain(self.direct_channels.iter_mut())
            .find(|channel| channel.id == channel_id)
        {
            if !edited {
                // A post that is not newer than the channel's last known post
                // is an echo of an existing message (for example a reaction
                // update), not a new message.
                is_new_post = create_at > channel.last_post_at.max(channel.latest_post_at);
                // A thread reply does not belong to a team channel: it lives in
                // the thread and must not move the channel's recent-activity
                // ordering. Direct conversations are the exception, where every
                // reply is still a message in that chat.
                if is_root || channel.channel_type == "D" {
                    let previous_sort_time = channel.recent_activity_timestamp();
                    channel.last_post_at = channel.last_post_at.max(create_at);
                    // The official client's recent-activity sort considers
                    // every top-level post, including system messages. Keep the
                    // locally observed maximum because channel.last_post_at
                    // from navigation refreshes can lag.
                    if create_at > channel.latest_post_at {
                        channel.latest_post_at = create_at;
                    }
                    if previous_sort_time != channel.recent_activity_timestamp() {
                        self.rebuild_labels_and_sort();
                    }
                }
            }
        }
        // Only new root posts mark a channel unread, and the server does not
        // count the user's own posts as unread.
        // Replies belong to threads and are surfaced in the threads list, so a
        // reply in a thread the user does not follow must not light up the
        // whole channel. Direct messages are the exception: every message in a
        // DM, including a thread reply, is a message in that conversation.
        if !edited && !is_own && is_new_post && !is_membership_system_post {
            if is_root {
                self.note_unread_post(&channel_id, active_channel);
            } else if self.is_direct_channel(&channel_id) {
                self.note_direct_reply_unread(&channel_id, &root_id);
            }
        }
    }

    fn note_unread_post(&mut self, channel_id: &str, active_channel: bool) {
        // An open thread replaces the channel view, so a root message in the
        // selected channel is still unread even if the channel was scrolled to
        // the bottom before the thread was opened.
        if active_channel
            && self.thread.selected_thread.is_none()
            && self.posts.viewing_latest_messages
        {
            return;
        }
        if !self.is_known_channel(channel_id) {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();
        // The exact counters are reconciled by the next unread refresh. Until
        // then a local increment is enough to show the indicator.
        entry.msg_count = entry.msg_count.saturating_add(1);
        entry.all_msg_count = entry.all_msg_count.saturating_add(1);
    }

    /// A reply in a direct conversation is still a message in that chat. The
    /// channel badge stays root-only, but the tray icon counts it. Viewing the
    /// same thread at its latest reply means the message was already seen.
    fn note_direct_reply_unread(&mut self, channel_id: &str, root_id: &str) {
        if self.selected_channel.as_deref() == Some(channel_id)
            && self.thread.selected_thread.as_deref() == Some(root_id)
            && self.thread.thread_viewing_latest
        {
            return;
        }
        if !self.is_known_channel(channel_id) || !self.is_direct_channel(channel_id) {
            return;
        }
        let entry = self.unread.unread.entry(channel_id.to_owned()).or_default();
        entry.all_msg_count = entry.all_msg_count.saturating_add(1);
    }

    fn insert_root_post(&mut self, post: Post) {
        if self
            .posts
            .posts
            .iter()
            .any(|existing| existing.id == post.id)
        {
            return;
        }
        self.posts.posts.push(post);
        self.posts.posts.sort_by_key(|post| post.create_at);
        if self.posts.posts.len() > MAX_HISTORY_POSTS {
            self.posts.posts.remove(0);
        }
        enforce_text_budget(&mut self.posts.posts, MAX_HISTORY_TEXT_BYTES);
    }

    fn insert_reply(&mut self, post: Post) {
        if self
            .thread
            .thread_posts
            .iter()
            .any(|existing| existing.id == post.id)
        {
            return;
        }
        let root_id = post.root_id.clone();
        self.thread.thread_posts.push(post);
        self.thread.thread_posts.sort_by_key(|post| post.create_at);
        if self.thread.thread_posts.len() > MAX_THREAD_POSTS {
            self.thread.thread_posts.remove(0);
        }
        enforce_text_budget(&mut self.thread.thread_posts, MAX_THREAD_TEXT_BYTES);
        if let Some(root) = self.posts.posts.iter_mut().find(|root| root.id == root_id) {
            root.reply_count += 1;
        }
        if let Some(root) = self
            .thread
            .thread_root_post
            .as_mut()
            .filter(|root| root.id == root_id)
        {
            root.reply_count += 1;
        }
    }

    fn apply_own_post(&mut self, post: Post) {
        let channel_id = post.channel_id.clone();
        let create_at = post.create_at;
        let is_root = post.root_id.is_empty();
        if !is_root {
            if self.selected_channel.as_deref() == Some(channel_id.as_str())
                && self.thread.selected_thread.as_deref() == Some(post.root_id.as_str())
            {
                self.insert_reply(post);
            }
        } else if self.selected_channel.as_deref() == Some(channel_id.as_str()) {
            self.insert_root_post(post);
            self.posts.jump_to_latest = true;
        }
        let mut order_changed = false;
        if let Some(channel) = self
            .channels
            .iter_mut()
            .chain(self.direct_channels.iter_mut())
            .find(|channel| channel.id == channel_id)
        {
            // A thread reply does not move a team channel's recent-activity
            // ordering; direct conversations still treat every reply as part.
            if is_root || channel.channel_type == "D" {
                let previous_sort_time = channel.recent_activity_timestamp();
                channel.last_post_at = channel.last_post_at.max(create_at);
                if create_at > channel.latest_post_at {
                    channel.latest_post_at = create_at;
                }
                order_changed = previous_sort_time != channel.recent_activity_timestamp();
            }
        }
        if order_changed {
            self.rebuild_labels_and_sort();
        }
    }

    fn remove_post(&mut self, post_id: &str, _channel_id: &str) {
        let root_id = self
            .thread
            .thread_posts
            .iter()
            .find(|post| post.id == post_id)
            .map(|post| post.root_id.clone());
        self.posts.posts.retain(|post| post.id != post_id);
        self.thread.thread_posts.retain(|post| post.id != post_id);
        // A deleted root also deletes its thread; otherwise the list keeps a
        // row that cannot be opened any more.
        let removed_thread = self
            .threads
            .threads
            .iter()
            .any(|thread| thread.id == post_id);
        if removed_thread {
            self.threads.threads.retain(|thread| thread.id != post_id);
            self.threads.threads_total = self.threads.threads_total.saturating_sub(1);
        }
        if self.thread.selected_thread.as_deref() == Some(post_id) {
            self.close_thread();
        }
        if let Some(root_id) = root_id {
            if let Some(root) = self.posts.posts.iter_mut().find(|post| post.id == root_id) {
                root.reply_count = root.reply_count.saturating_sub(1);
            }
            if let Some(root) = self
                .thread
                .thread_root_post
                .as_mut()
                .filter(|post| post.id == root_id)
            {
                root.reply_count = root.reply_count.saturating_sub(1);
            }
        }
    }
}

/// Drops the oldest posts until the combined `message` text fits `budget`.
/// Posts are sorted oldest-first, so trimming from the front keeps the newest
/// messages visible. Called after history grows so a handful of huge messages
/// cannot make rendering or copying unpredictable.
fn enforce_text_budget(posts: &mut Vec<Post>, budget: usize) {
    let mut total: usize = posts.iter().map(|post| post.message.len()).sum();
    while total > budget && !posts.is_empty() {
        total -= posts[0].message.len();
        posts.remove(0);
    }
}

/// Preserve locally observed recent-post timestamps across navigation reloads,
/// since channel.last_post_at can be stale while the client is connected.
fn merge_navigation_times(existing: &[Channel], incoming: &mut [Channel]) {
    for channel in incoming {
        let Some(previous) = existing.iter().find(|old| old.id == channel.id) else {
            channel.latest_post_at = 0;
            continue;
        };
        channel.latest_post_at = channel.latest_post_at.max(previous.latest_post_at);
        // Navigation refreshes can race with locally received posts; do not
        // let an older server snapshot move the "All" ordering backwards.
        channel.last_post_at = channel.last_post_at.max(previous.last_post_at);
    }
}

fn newest_post_at(posts: &[Post]) -> Option<i64> {
    posts.iter().map(|post| post.create_at).max()
}

fn sort_channel_list(channels: &mut [Channel], labels: &HashMap<String, String>) {
    let label = |channel: &Channel| {
        labels
            .get(&channel.id)
            .map(|value| value.to_lowercase())
            .unwrap_or_default()
    };
    channels.sort_by(|left, right| {
        right
            .recent_activity_timestamp()
            .cmp(&left.recent_activity_timestamp())
            .then_with(|| label(left).cmp(&label(right)))
    });
}

pub fn normalize_thread_page(root_id: &str, page: ThreadPage) -> ThreadPage {
    let mut posts = page
        .posts
        .into_iter()
        .filter(|post| post.root_id == root_id && post.id != root_id)
        .collect::<Vec<_>>();
    posts.sort_by_key(|post| post.create_at);
    ThreadPage {
        posts,
        has_older: page.has_older,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mattermost::ApiError;

    fn channel(id: &str, last_post_at: i64) -> Channel {
        Channel {
            id: id.to_owned(),
            display_name: id.to_owned(),
            name: id.to_owned(),
            channel_type: "O".to_owned(),
            last_post_at,
            latest_post_at: 0,
            total_msg_count: 0,
            total_msg_count_root: Some(0),
            peer_name: None,
            member_names: Vec::new(),
        }
    }

    fn post(id: &str, channel_id: &str, create_at: i64) -> Post {
        Post {
            id: id.to_owned(),
            user_id: "user".to_owned(),
            channel_id: channel_id.to_owned(),
            message: id.to_owned(),
            create_at,
            root_id: String::new(),
            reply_count: 0,
            file_ids: Vec::new(),
            metadata: crate::mattermost::PostMetadata::default(),
            post_type: String::new(),
            username: "User".to_owned(),
        }
    }

    fn reply(id: &str, root_id: &str, create_at: i64) -> Post {
        Post {
            root_id: root_id.to_owned(),
            ..post(id, "a", create_at)
        }
    }

    fn system_post(id: &str, channel_id: &str, create_at: i64, post_type: &str) -> Post {
        let mut channel_post = post(id, channel_id, create_at);
        channel_post.post_type = post_type.to_owned();
        channel_post
    }

    fn direct_channel(id: &str, last_post_at: i64) -> Channel {
        Channel {
            channel_type: "D".to_owned(),
            ..channel(id, last_post_at)
        }
    }

    fn group_channel(id: &str, last_post_at: i64) -> Channel {
        Channel {
            channel_type: "G".to_owned(),
            ..channel(id, last_post_at)
        }
    }

    fn state_with_channels() -> AppState {
        let mut state = AppState::new(String::new(), String::new());
        state.set_channels(vec![channel("a", 10), channel("b", 20)]);
        state.set_direct_channels(vec![direct_channel("dm", 5)]);
        state
    }

    /// A combined unread poll carrying the thread indicator. Generation 0
    /// matches the freshly constructed state, so `apply_event` accepts it.
    fn unread_with_thread(thread_unread: bool) -> UiEvent {
        UiEvent::UnreadRefreshed(Ok((
            0,
            UnreadSnapshot {
                thread_unread: Some(thread_unread),
                ..UnreadSnapshot::default()
            },
        )))
    }

    #[test]
    fn server_unread_snapshot_is_not_wiped_and_prunes_unknown_channels() {
        let mut state = state_with_channels();
        state.unread.unread.insert(
            "stale".to_owned(),
            ChannelUnread {
                msg_count: 1,
                mention_count: 0,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            },
        );
        let mut snapshot = UnreadSnapshot::default();
        snapshot.states.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 3,
                mention_count: 1,
                last_viewed_at: 4,
                ..ChannelUnread::default()
            },
        );
        state.apply_unread_snapshot(snapshot);
        assert_eq!(state.unread_for("a").unwrap().msg_count, 3);
        assert_eq!(state.unread_for("a").unwrap().mention_count, 1);
        assert!(state.unread_for("stale").is_none());
    }

    #[test]
    fn failed_unread_channel_keeps_previous_state() {
        let mut state = state_with_channels();
        state.unread.unread.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 2,
                mention_count: 0,
                last_viewed_at: 1,
                ..ChannelUnread::default()
            },
        );
        let mut snapshot = UnreadSnapshot::default();
        snapshot.failed.insert("a".to_owned());
        state.apply_unread_snapshot(snapshot);
        assert_eq!(state.unread_for("a").unwrap().msg_count, 2);
    }

    #[test]
    fn pending_read_channel_is_not_marked_unread_by_snapshot() {
        let mut state = state_with_channels();
        state.unread.pending_read_channels.insert("a".to_owned());
        let mut snapshot = UnreadSnapshot::default();
        snapshot.states.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 1,
                mention_count: 0,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            },
        );
        state.apply_unread_snapshot(snapshot);
        assert!(state.unread_for("a").is_none());
    }

    #[test]
    fn refreshed_posts_are_deduplicated_sorted_and_replies_are_ignored() {
        let mut state = state_with_channels();
        state.posts.posts = vec![post("existing", "a", 10)];
        let mut changed = post("existing", "a", 10);
        changed.message = "edited on the server".to_owned();
        changed.reply_count = 3;
        state.merge_refreshed_posts(
            "a",
            PostsPage {
                posts: vec![
                    changed,
                    post("new", "a", 20),
                    reply("reply", "existing", 30),
                ],
                has_older: false,
            },
        );
        let ids = state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec!["existing", "new"]);
        assert_eq!(state.posts.posts[0].message, "edited on the server");
        assert_eq!(state.posts.posts[0].reply_count, 3);
    }

    #[test]
    fn older_posts_are_prepended_without_duplicates() {
        let mut state = state_with_channels();
        state.posts.posts = vec![post("b", "a", 20)];
        state.prepend_older_posts(vec![post("a", "a", 10), post("b", "a", 20)]);
        let ids = state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn history_is_capped_and_stops_offering_older_pages() {
        let mut state = state_with_channels();
        state.posts.posts = (0..MAX_HISTORY_POSTS)
            .map(|index| post(&format!("old-{index}"), "a", index as i64))
            .collect();
        let older = (0..PAGE_SIZE)
            .map(|index| post(&format!("older-{index}"), "a", -100 + index as i64))
            .collect();
        state.prepend_older_posts(older);
        assert_eq!(state.posts.posts.len(), MAX_HISTORY_POSTS);
        assert!(!state.posts.can_load_older);
        assert!(state.status.contains("лимит"));
    }

    #[test]
    fn history_text_budget_keeps_the_newest_posts() {
        let mut posts: Vec<Post> = (0..5)
            .map(|index| {
                let mut post = post(&format!("p{index}"), "a", index);
                post.message = "x".repeat(4 * 1024 * 1024); // 4 MiB each
                post
            })
            .collect();
        // 5 * 4 MiB = 20 MiB exceeds the 16 MiB budget: the oldest is dropped
        // until the combined text fits, keeping the newest messages visible.
        enforce_text_budget(&mut posts, MAX_HISTORY_TEXT_BYTES);
        assert_eq!(posts.len(), 4);
        assert_eq!(posts.first().unwrap().id, "p1");
        assert_eq!(posts.last().unwrap().id, "p4");
        let total: usize = posts.iter().map(|post| post.message.len()).sum();
        assert!(total <= MAX_HISTORY_TEXT_BYTES);
    }

    #[test]
    fn realtime_post_in_active_channel_is_added_and_sorted() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.viewing_latest_messages = false;
        state.posts.posts = vec![post("old", "a", 1)];
        state.apply_realtime_post(post("new", "a", 30), false);
        assert_eq!(state.posts.posts.last().unwrap().id, "new");
        assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
    }

    #[test]
    fn realtime_post_in_inactive_known_channel_marks_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.apply_realtime_post(post("new", "b", 30), false);
        assert_eq!(state.unread_for("b").unwrap().msg_count, 1);
    }

    #[test]
    fn realtime_membership_system_posts_do_not_mark_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        for (index, post_type) in [
            "system_join_channel",
            "system_leave_channel",
            "system_add_to_channel",
            "system_remove_from_channel",
            "system_guest_join_channel",
            "system_add_guest_to_chan",
            "system_join_leave",
            "system_add_remove",
        ]
        .into_iter()
        .enumerate()
        {
            state.apply_realtime_post(
                system_post(
                    &format!("system-{index}"),
                    "b",
                    30 + index as i64,
                    post_type,
                ),
                false,
            );
            assert!(
                state.unread_for("b").is_none(),
                "{post_type} must not mark the channel unread"
            );
        }
    }

    #[test]
    fn tray_counts_team_root_messages_and_direct_messages_only() {
        let mut state = AppState::new(String::new(), String::new());
        state.set_channels(vec![channel("team", 10)]);
        state.set_direct_channels(vec![direct_channel("dm", 5), group_channel("gm", 5)]);
        state.unread.unread.insert(
            "team".to_owned(),
            ChannelUnread {
                msg_count: 1,
                ..ChannelUnread::default()
            },
        );
        assert!(state.tray_has_unread());

        state.unread.unread.clear();
        state.unread.unread.insert(
            "gm".to_owned(),
            ChannelUnread {
                msg_count: 1,
                all_msg_count: 1,
                ..ChannelUnread::default()
            },
        );
        assert!(!state.tray_has_unread());

        state.unread.unread.clear();
        state.unread.unread.insert(
            "dm".to_owned(),
            ChannelUnread {
                all_msg_count: 1,
                ..ChannelUnread::default()
            },
        );
        assert!(state.tray_has_unread());
    }

    #[test]
    fn tray_counts_unread_followed_threads() {
        let mut state = state_with_channels();
        // The server is the only source: a Read answer keeps the icon clean even
        // if a local thread list still shows unread.
        state.apply_event(unread_with_thread(true));
        assert!(state.tray_has_unread());
        state.apply_event(unread_with_thread(false));
        assert!(!state.tray_has_unread());
        // Before any server answer (`Unknown`), the visible list is a fallback.
        state.threads.tray_signal = TraySignal::Unknown;
        state.threads.threads = vec![user_thread("root", "a", 2)];
        state.threads.threads[0].unread_replies = 1;
        assert!(state.tray_has_unread());
        // Once the server answers, the local list no longer lifts the icon.
        state.apply_event(unread_with_thread(false));
        assert!(!state.tray_has_unread());
    }

    #[test]
    fn direct_thread_reply_counts_for_tray_but_not_for_channel_badge() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        let mut direct_reply = reply("r", "root", 30);
        direct_reply.channel_id = "dm".to_owned();
        state.apply_realtime_post(direct_reply, false);

        let unread = state.unread_for("dm").unwrap();
        assert_eq!(unread.msg_count, 0);
        assert_eq!(unread.all_msg_count, 1);
        assert!(state.tray_has_unread());
    }

    #[test]
    fn read_direct_thread_reply_does_not_mark_the_dm_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("dm".to_owned());
        state.thread.selected_thread = Some("root".to_owned());
        state.thread.thread_viewing_latest = true;
        let mut direct_reply = reply("r", "root", 30);
        direct_reply.channel_id = "dm".to_owned();
        state.apply_realtime_post(direct_reply, false);
        assert!(state.unread_for("dm").is_none());
    }

    #[test]
    fn loaded_system_join_leave_is_dropped_from_unread_count() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.viewing_latest_messages = false;
        state.unread.unread.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 5,
                mention_count: 0,
                last_viewed_at: 10,
                ..ChannelUnread::default()
            },
        );
        // Two join/leave messages fall after the read marker; a regular post
        // and an older system message stay.
        state.posts.posts = vec![
            post("regular", "a", 11),
            system_post("join", "a", 12, "system_join_channel"),
            system_post("leave", "a", 13, "system_leave_channel"),
            system_post("old_join", "a", 9, "system_join_channel"),
        ];
        state.drop_membership_system_posts_from_unread("a");
        let unread = state.unread_for("a").unwrap();
        assert_eq!(unread.msg_count, 3);
        assert!(unread.is_unread());
    }

    #[test]
    fn snapshot_filtered_system_posts_are_not_subtracted_twice() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.viewing_latest_messages = false;
        state.unread.unread.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 1,
                last_viewed_at: 10,
                membership_filtered: true,
                ..ChannelUnread::default()
            },
        );
        state.posts.posts = vec![
            post("regular", "a", 11),
            system_post("join", "a", 12, "system_join_channel"),
        ];
        state.drop_membership_system_posts_from_unread("a");
        assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
    }

    #[test]
    fn realtime_reply_in_inactive_channel_does_not_mark_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        let mut reply = reply("r", "root", 30);
        reply.channel_id = "b".to_owned();
        state.apply_realtime_post(reply, false);
        assert!(state.unread_for("b").is_none());
    }

    #[test]
    fn realtime_echo_of_an_existing_post_does_not_mark_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        // `b` already has a post at 20: this is not a new message.
        state.apply_realtime_post(post("existing", "b", 20), false);
        assert!(state.unread_for("b").is_none());
        // A genuinely newer root post still counts.
        state.apply_realtime_post(post("new", "b", 21), false);
        assert_eq!(state.unread_for("b").unwrap().msg_count, 1);
    }

    #[test]
    fn edited_post_replaces_existing_text_without_marking_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("p", "a", 1)];
        let mut edited = post("p", "a", 1);
        edited.message = "edited".to_owned();
        state.apply_realtime_post(edited, true);
        assert_eq!(state.posts.posts[0].message, "edited");
        assert!(state.unread_for("a").is_none());
    }

    #[test]
    fn realtime_reply_is_added_to_open_thread_and_updates_count() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("root", "a", 1)];
        state.thread.selected_thread = Some("root".to_owned());
        state.thread.thread_generation = 1;
        state.apply_realtime_post(reply("r", "root", 2), false);
        assert_eq!(state.thread.thread_posts.len(), 1);
        assert_eq!(state.posts.posts[0].reply_count, 1);
    }

    #[test]
    fn realtime_reply_updates_root_count_when_thread_is_closed() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("root", "a", 1)];
        state.apply_realtime_post(reply("r", "root", 2), false);
        assert!(state.thread.thread_posts.is_empty());
        assert_eq!(state.posts.posts[0].reply_count, 1);
    }

    #[test]
    fn root_post_in_the_open_thread_channel_is_still_unread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.select_thread(user_thread("root", "a", 2));
        assert!(state.thread.selected_thread.is_some());

        state.apply_realtime_post(post("new", "a", 30), false);

        assert_eq!(
            state.unread_for("a").map(|unread| unread.msg_count),
            Some(1)
        );
    }

    #[test]
    fn unread_snapshot_keeps_the_selected_channel_while_a_thread_is_open() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.select_thread(user_thread("root", "a", 2));

        let mut snapshot = UnreadSnapshot::default();
        snapshot.states.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 1,
                mention_count: 0,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            },
        );
        state.apply_unread_snapshot(snapshot);

        assert!(state.unread_for("a").is_some());
    }

    #[test]
    fn realtime_reply_updates_the_open_thread_root_count() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.select_thread(user_thread("root", "a", 2));
        assert_eq!(
            state
                .thread
                .thread_root_post
                .as_ref()
                .map(|root| root.reply_count),
            Some(2)
        );

        state.apply_realtime_post(reply("r", "root", 3), false);
        assert_eq!(state.thread.thread_posts.len(), 1);
        assert_eq!(
            state
                .thread
                .thread_root_post
                .as_ref()
                .map(|root| root.reply_count),
            Some(3)
        );

        state.apply_event(UiEvent::PostDeleted {
            post_id: "r".to_owned(),
            channel_id: "a".to_owned(),
        });
        assert_eq!(
            state
                .thread
                .thread_root_post
                .as_ref()
                .map(|root| root.reply_count),
            Some(2)
        );
    }

    #[test]
    fn edited_thread_root_updates_the_open_thread_copy() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.select_thread(user_thread("root", "a", 2));
        state.threads.threads = vec![user_thread("root", "a", 2)];

        let mut edited = user_thread("root", "a", 2).post;
        edited.message = "edited".to_owned();
        state.apply_realtime_post(edited, true);

        assert_eq!(
            state
                .thread
                .thread_root_post
                .as_ref()
                .map(|root| root.message.as_str()),
            Some("edited")
        );
        assert_eq!(
            state
                .thread
                .thread_root_post
                .as_ref()
                .map(|root| root.reply_count),
            Some(2)
        );
        assert_eq!(state.threads.threads[0].post.message, "edited");
    }

    #[test]
    fn own_realtime_post_does_not_mark_a_channel_unread() {
        let mut state = state_with_channels();
        state.api = Some(
            ApiClient::new("https://chat.example.org")
                .unwrap()
                .with_user_id_for_test("user"),
        );
        state.selected_channel = Some("a".to_owned());
        state.apply_realtime_post(post("new", "b", 30), false);
        assert!(state.unread_for("b").is_none());
    }

    #[test]
    fn realtime_reconnect_refreshes_navigation_before_unread() {
        let mut state = state_with_channels();
        state.selected_team = Some("team".to_owned());
        let actions = state.apply_event(UiEvent::WebSocketConnected { reconnect: true });
        assert_eq!(actions[0], Action::RefreshNavigation);
        assert_eq!(actions[1], Action::RefreshThreads);
        assert!(!actions.contains(&Action::RefreshUnread));
    }

    #[test]
    fn deleting_thread_root_closes_the_thread() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("root", "a", 1)];
        state.thread.selected_thread = Some("root".to_owned());
        state.thread.thread_posts = vec![reply("r", "root", 2)];
        state.threads.threads = vec![user_thread("root", "a", 2)];
        state.threads.threads_total = 1;
        state.apply_event(UiEvent::PostDeleted {
            post_id: "root".to_owned(),
            channel_id: "a".to_owned(),
        });
        assert!(state.thread.selected_thread.is_none());
        assert!(state.thread.thread_posts.is_empty());
        assert!(state.posts.posts.is_empty());
        assert!(state.threads.threads.is_empty());
        assert_eq!(state.threads.threads_total, 0);
    }

    #[test]
    fn own_post_in_another_channel_does_not_clear_the_visible_draft() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.draft = "hello".to_owned();
        state.apply_event(UiEvent::PostSent(Ok(post("p", "b", 1)), "hello".to_owned()));
        assert!(state.posts.posts.is_empty());
        assert_eq!(state.draft, "hello");
    }

    #[test]
    fn own_post_in_the_selected_channel_clears_the_draft() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.draft = "hello".to_owned();
        state.apply_event(UiEvent::PostSent(Ok(post("p", "a", 1)), "hello".to_owned()));
        assert_eq!(state.posts.posts.len(), 1);
        assert!(state.draft.is_empty());
    }

    #[test]
    fn text_typed_while_sending_is_not_cleared_by_the_response() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.draft = "next message".to_owned();

        state.apply_event(UiEvent::PostSent(
            Ok(post("p", "a", 1)),
            "sent message".to_owned(),
        ));

        assert_eq!(state.draft, "next message");
    }

    #[test]
    fn saved_draft_typed_after_sending_is_not_removed_by_the_response() {
        let mut state = state_with_channels();
        state.selected_channel = Some("b".to_owned());
        state
            .drafts
            .insert("a".to_owned(), "edited after sending".to_owned());

        state.apply_event(UiEvent::PostSent(
            Ok(post("p", "a", 1)),
            "sent message".to_owned(),
        ));

        assert_eq!(
            state.drafts.get("a").map(String::as_str),
            Some("edited after sending")
        );
    }

    #[test]
    fn own_reply_clears_thread_draft_and_updates_reply_count() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("root", "a", 1)];
        state.thread.selected_thread = Some("root".to_owned());
        state.thread.thread_draft = "reply".to_owned();
        state.apply_event(UiEvent::PostSent(
            Ok(reply("r", "root", 2)),
            "reply".to_owned(),
        ));
        assert!(state.thread.thread_draft.is_empty());
        assert_eq!(state.thread.thread_posts.len(), 1);
        assert_eq!(state.posts.posts[0].reply_count, 1);
    }

    #[test]
    fn failed_read_mark_is_not_retried_for_the_same_post() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("p", "a", 1)];
        state.unread.pending_read_channels.insert("a".to_owned());
        state.apply_event(UiEvent::ReadMarkFailed {
            channel_id: "a".to_owned(),
            post_id: "p".to_owned(),
            error: ApiError::Server {
                status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                message: "temporary failure".to_owned(),
            },
        });
        assert!(state.status.contains("temporary failure"));
        assert!(state.mark_current_channel_read().is_none());
    }

    #[test]
    fn read_mark_success_clears_unread_and_sets_divider_timestamp() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("p", "a", 50)];
        state.unread.unread.insert(
            "a".to_owned(),
            ChannelUnread {
                msg_count: 1,
                mention_count: 1,
                last_viewed_at: 10,
                ..ChannelUnread::default()
            },
        );
        state.apply_event(UiEvent::ReadMarkSucceeded {
            channel_id: "a".to_owned(),
            post_id: "p".to_owned(),
            create_at: 50,
        });
        assert!(state.unread_for("a").is_none());
        assert_eq!(
            state
                .unread
                .last_read_post_by_channel
                .get("a")
                .map(String::as_str),
            Some("p")
        );
    }

    fn team(id: &str, name: &str) -> Team {
        Team {
            id: id.to_owned(),
            display_name: name.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn login_opens_the_saved_team_when_the_user_still_belongs_to_it() {
        let mut state = AppState::new(String::new(), String::new());
        state.preferred_team_id = "b".to_owned();
        let data = LoginData {
            api: ApiClient::new("https://chat.example.org").unwrap(),
            teams: vec![team("a", "alpha"), team("b", "beta")],
            direct_channels: Vec::new(),
        };
        let generation = state.login_generation;
        let actions = state.apply_event(UiEvent::LoggedIn {
            generation,
            result: Ok(data),
        });
        assert_eq!(actions, vec![Action::LoadChannels("b".to_owned())]);
    }

    #[test]
    fn login_falls_back_to_the_first_team_when_the_saved_one_is_gone() {
        let mut state = AppState::new(String::new(), String::new());
        state.preferred_team_id = "removed-team".to_owned();
        let data = LoginData {
            api: ApiClient::new("https://chat.example.org").unwrap(),
            teams: vec![team("a", "alpha"), team("b", "beta")],
            direct_channels: Vec::new(),
        };
        let generation = state.login_generation;
        let actions = state.apply_event(UiEvent::LoggedIn {
            generation,
            result: Ok(data),
        });
        assert_eq!(actions, vec![Action::LoadChannels("a".to_owned())]);
    }

    #[test]
    fn unauthorized_error_resets_session_and_requests_stop() {
        let mut state = state_with_channels();
        state.api = None;
        let actions = state.apply_event(UiEvent::PostsLoaded(Err(ApiError::Unauthorized)));
        assert_eq!(actions, vec![Action::ExpireSession]);
        assert!(state.status.contains("истекла"));
        assert!(state.channels.is_empty());
    }

    #[test]
    fn stale_generation_is_ignored() {
        let mut state = state_with_channels();
        state.data_generation = 5;
        state.apply_event(UiEvent::PostsLoaded(Ok((
            4,
            PostsPage {
                posts: vec![post("stale", "a", 1)],
                has_older: false,
            },
        ))));
        assert!(state.posts.posts.is_empty());
    }

    #[test]
    fn newer_post_updates_last_post_at_and_sorting() {
        let mut state = state_with_channels();
        let before = state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(before, vec!["b", "a"]);
        state.apply_realtime_post(post("new", "a", 100), false);
        let after = state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(after, vec!["a", "b"]);
    }

    #[test]
    fn membership_system_posts_update_activity_without_marking_unread() {
        let mut state = state_with_channels();
        let last_post_at = |state: &AppState, channel_id: &str| {
            state
                .channels
                .iter()
                .find(|channel| channel.id == channel_id)
                .unwrap()
                .last_post_at
        };
        for (index, post_type) in [
            "system_join_channel",
            "system_leave_channel",
            "system_add_to_channel",
            "system_remove_from_channel",
        ]
        .into_iter()
        .enumerate()
        {
            state.apply_realtime_post(
                system_post("system", "a", 100 + index as i64, post_type),
                false,
            );
        }
        assert_eq!(last_post_at(&state, "a"), 103);
        let order = state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(order, vec!["a", "b"]);

        // A real message still moves the conversation.
        state.apply_realtime_post(post("real", "a", 200), false);
        assert_eq!(last_post_at(&state, "a"), 200);
        let order = state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(order, vec!["a", "b"]);
    }

    #[test]
    fn top_level_posts_move_recent_activity_but_thread_replies_do_not() {
        let mut state = state_with_channels();
        fn order(state: &AppState) -> Vec<&str> {
            state
                .channels
                .iter()
                .map(|channel| channel.id.as_str())
                .collect()
        }
        for (index, post_type) in [
            "system_header_change",
            "system_purpose_change",
            "system_channel_restored",
        ]
        .into_iter()
        .enumerate()
        {
            state.apply_realtime_post(
                system_post("system", "a", 100 + index as i64, post_type),
                false,
            );
        }
        assert_eq!(order(&state), vec!["a", "b"]);

        // A thread reply must not move a team channel's recent-activity
        // ordering: it belongs to the thread, not the channel.
        state.apply_realtime_post(reply("reply", "root", 150), false);
        assert_eq!(order(&state), vec!["a", "b"]);
        let channel_a = state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap();
        assert_eq!(channel_a.recent_activity_timestamp(), 102);

        // A real top-level message still moves the conversation.
        state.apply_realtime_post(post("real", "a", 200), false);
        assert_eq!(order(&state), vec!["a", "b"]);
        let channel_a = state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap();
        assert_eq!(channel_a.recent_activity_timestamp(), 200);
    }

    #[test]
    fn direct_conversation_thread_reply_still_moves_recent_activity() {
        let mut state = state_with_channels();
        assert_eq!(state.direct_channels[0].id, "dm");
        assert_eq!(state.direct_channels[0].recent_activity_timestamp(), 5);

        // In a direct conversation every reply is still a message in that chat,
        // so it keeps moving the conversation's recent-activity ordering.
        let mut dm_reply = reply("dm-reply", "root", 60);
        dm_reply.channel_id = "dm".to_owned();
        state.apply_realtime_post(dm_reply, false);

        let dm = state
            .direct_channels
            .iter()
            .find(|channel| channel.id == "dm")
            .unwrap();
        assert_eq!(dm.recent_activity_timestamp(), 60);
    }

    #[test]
    fn realtime_system_post_updates_last_post_and_recent_activity() {
        let mut state = state_with_channels();
        let system = system_post("system", "a", 100, "system_header_change");

        state.apply_realtime_post(system, false);

        let channel = state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap();
        assert_eq!(channel.last_post_at, 100);
        assert_eq!(channel.recent_activity_timestamp(), 100);
        assert_eq!(state.channels[0].id, "a");
    }

    #[test]
    fn all_tab_timestamp_uses_server_last_post_at_after_refresh() {
        let mut state = state_with_channels();
        let sort_time = |state: &AppState| {
            state
                .channels
                .iter()
                .find(|channel| channel.id == "a")
                .unwrap()
                .sort_timestamp()
        };

        // The "All" ordering uses the refreshed server timestamp directly.
        let mut refreshed = channel("a", 300);
        refreshed.total_msg_count = 0;
        refreshed.total_msg_count_root = Some(0);
        state.set_channels(vec![refreshed, channel("b", 20)]);
        assert_eq!(sort_time(&state), 300);

        // A later server activity timestamp replaces the previous one.
        let mut reply_only = channel("a", 350);
        reply_only.total_msg_count = 1;
        reply_only.total_msg_count_root = Some(0);
        state.set_channels(vec![reply_only, channel("b", 20)]);
        assert_eq!(sort_time(&state), 350);

        // The latest server timestamp is used even if counters are stale.
        let mut human_root = channel("a", 400);
        human_root.total_msg_count = 2;
        human_root.total_msg_count_root = Some(1);
        state.set_channels(vec![human_root, channel("b", 20)]);
        assert_eq!(sort_time(&state), 400);
        assert_eq!(
            state
                .channels
                .iter()
                .map(|channel| channel.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn navigation_refresh_preserves_newer_locally_observed_post_for_recent_sort() {
        let mut state = state_with_channels();
        state.apply_realtime_post(post("local", "a", 300), false);

        // A stale navigation snapshot cannot roll back locally observed post
        // timestamps used by Recent Activity ordering.
        state.set_channels(vec![channel("a", 100), channel("b", 200)]);

        let channel = state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap();
        assert_eq!(channel.sort_timestamp(), 300);
        assert_eq!(channel.recent_activity_timestamp(), 300);
        assert_eq!(state.channels[0].id, "a");
    }

    #[test]
    fn loaded_history_supplies_official_recent_activity_correction_including_system_posts() {
        let mut state = AppState::new(String::new(), String::new());
        state.set_channels(vec![channel("a", 100), channel("b", 70)]);
        state.selected_channel = Some("a".to_owned());

        let generation = state.data_generation;
        state.apply_event(UiEvent::PostsLoaded(Ok((
            generation,
            PostsPage {
                posts: vec![
                    post("human", "a", 50),
                    system_post("presence", "a", 100, "system_join_channel"),
                ],
                has_older: false,
            },
        ))));

        assert_eq!(
            state
                .channels
                .iter()
                .find(|channel| channel.id == "a")
                .unwrap()
                .recent_activity_timestamp(),
            100
        );
        assert_eq!(
            state
                .channels
                .iter()
                .map(|channel| channel.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn loaded_history_does_not_roll_back_a_confirmed_realtime_time() {
        let mut state = state_with_channels();
        {
            let channel = state
                .channels
                .iter_mut()
                .find(|channel| channel.id == "a")
                .unwrap();
            channel.last_post_at = 200;
            channel.latest_post_at = 200;
        }
        state.selected_channel = Some("a".to_owned());

        let generation = state.data_generation;
        state.apply_event(UiEvent::PostsLoaded(Ok((
            generation,
            PostsPage {
                posts: vec![post("older", "a", 100)],
                has_older: false,
            },
        ))));

        assert_eq!(
            state
                .channels
                .iter()
                .find(|channel| channel.id == "a")
                .unwrap()
                .recent_activity_timestamp(),
            200
        );
    }

    #[test]
    fn mark_read_carries_previous_channel() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("p", "a", 1)];
        state.previous_channel = Some("b".to_owned());
        let action = state.mark_current_channel_read().unwrap();
        assert_eq!(
            action,
            Action::MarkChannelRead {
                channel_id: "a".to_owned(),
                previous_channel_id: Some("b".to_owned()),
                post_id: "p".to_owned(),
                create_at: 1,
            }
        );
        assert!(state.mark_current_channel_read().is_none());
    }

    #[test]
    fn navigation_preserves_open_channel_and_drops_unknown_selection() {
        let mut state = state_with_channels();
        state.navigation_generation = 2;
        state.selected_channel = Some("a".to_owned());
        state.apply_event(UiEvent::NavigationLoaded(Ok((
            2,
            vec![channel("b", 1)],
            vec![channel("dm", 2)],
        ))));
        assert!(state.selected_channel.is_none());
        assert_eq!(state.channel_label("b"), "b");
    }

    #[test]
    fn user_added_refreshes_navigation_only_for_current_user() {
        let mut state = state_with_channels();
        let actions = state.apply_event(UiEvent::UserAdded {
            user_id: "someone".to_owned(),
        });
        assert!(actions.is_empty());
        assert_eq!(
            state.apply_event(UiEvent::ChannelsChanged),
            vec![Action::RefreshNavigation]
        );
    }

    #[test]
    fn user_removed_refreshes_navigation_for_the_current_user() {
        let mut state = state_with_channels();
        state.api = Some(
            ApiClient::new("https://chat.example.org")
                .unwrap()
                .with_user_id_for_test("me"),
        );
        assert_eq!(
            state.apply_event(UiEvent::UserRemoved {
                user_id: "me".to_owned(),
            }),
            vec![Action::RefreshNavigation]
        );
        assert!(
            state
                .apply_event(UiEvent::UserRemoved {
                    user_id: "someone".to_owned(),
                })
                .is_empty()
        );
    }

    #[test]
    fn thread_page_normalization_keeps_only_replies_for_root() {
        let page = ThreadPage {
            posts: vec![
                post("root", "a", 1),
                reply("r1", "root", 2),
                reply("r2", "other", 3),
            ],
            has_older: true,
        };
        let page = normalize_thread_page("root", page);
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].id, "r1");
        assert!(page.has_older);
    }

    #[test]
    fn loading_a_channel_requests_scrolling_the_history_to_the_latest_message() {
        let mut state = state_with_channels();
        state.prepare_load_posts("a".to_owned());
        assert!(state.posts.jump_to_latest);
        assert!(state.posts.viewing_latest_messages);
    }

    #[test]
    fn loading_a_thread_requests_scrolling_the_panel_not_the_channel() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.jump_to_latest = false;
        let generation = state.prepare_load_thread("root".to_owned());
        assert!(state.thread.thread_jump_to_latest);
        assert!(!state.posts.jump_to_latest);

        let page = ThreadPage {
            posts: vec![reply("r", "root", 2)],
            has_older: false,
        };
        state.apply_event(UiEvent::ThreadLoaded(Ok((
            generation,
            "root".to_owned(),
            page,
        ))));
        assert_eq!(state.thread.thread_posts.len(), 1);
        assert!(state.thread.thread_jump_to_latest);
        assert!(!state.posts.jump_to_latest);
    }

    fn user_thread(id: &str, channel_id: &str, last_reply_at: i64) -> UserThread {
        UserThread {
            id: id.to_owned(),
            reply_count: 2,
            last_reply_at,
            last_viewed_at: 0,
            unread_replies: 2,
            unread_mentions: 0,
            post: post(id, channel_id, last_reply_at - 1),
        }
    }

    #[test]
    fn thread_pages_reset_and_append_without_duplicates() {
        let mut state = state_with_channels();
        let (generation, before) = state.begin_threads_load(true).unwrap();
        assert!(before.is_none());
        state.apply_event(UiEvent::ThreadsLoaded(Ok((
            generation,
            true,
            ThreadsPage {
                threads: vec![user_thread("t1", "a", 10), user_thread("t2", "a", 20)],
                total: 3,
            },
        ))));
        assert_eq!(state.threads.threads.len(), 2);
        assert!(state.threads.threads_loaded);
        assert!(state.threads.threads_has_more);

        let (generation, before) = state.begin_threads_load(false).unwrap();
        assert_eq!(before.as_deref(), Some("t2"));
        state.apply_event(UiEvent::ThreadsLoaded(Ok((
            generation,
            false,
            ThreadsPage {
                threads: vec![user_thread("t2", "a", 20), user_thread("t3", "a", 30)],
                total: 3,
            },
        ))));
        assert_eq!(state.threads.threads.len(), 3);
        assert!(!state.threads.threads_has_more);
    }

    #[test]
    fn selecting_a_thread_remembers_its_channel_and_root_post() {
        let mut state = state_with_channels();
        state.selected_channel = Some("b".to_owned());
        state.select_thread(user_thread("t1", "a", 20));
        assert_eq!(state.thread.selected_thread.as_deref(), Some("t1"));
        assert_eq!(state.thread.thread_channel_id.as_deref(), Some("a"));
        assert_eq!(
            state
                .thread
                .thread_root_post
                .as_ref()
                .map(|post| post.id.as_str()),
            Some("t1")
        );
        assert_eq!(state.thread.thread_last_reply_at, 20);
    }

    #[test]
    fn channel_opened_thread_without_membership_is_not_marked_read() {
        let mut state = state_with_channels();
        state.threads.threads_loaded = true;
        state.selected_channel = Some("a".to_owned());
        let generation = state.prepare_load_thread("root".to_owned());
        state.apply_event(UiEvent::ThreadLoaded(Ok((
            generation,
            "root".to_owned(),
            ThreadPage {
                posts: vec![reply("r", "root", 2)],
                has_older: false,
            },
        ))));
        assert!(state.mark_current_thread_read().is_none());
    }

    #[test]
    fn thread_read_is_attempted_while_the_followed_list_is_unknown() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        let generation = state.prepare_load_thread("root".to_owned());
        state.apply_event(UiEvent::ThreadLoaded(Ok((
            generation,
            "root".to_owned(),
            ThreadPage {
                posts: vec![reply("r", "root", 2)],
                has_older: false,
            },
        ))));
        assert!(state.mark_current_thread_read().is_some());
    }

    #[test]
    fn thread_read_is_attempted_after_a_failed_threads_load() {
        let mut state = state_with_channels();
        state.apply_event(UiEvent::ThreadsLoaded(Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "temporary failure".to_owned(),
        })));
        assert!(state.threads.threads_loaded);
        assert!(state.threads.threads_load_failed);

        state.select_thread(user_thread("root", "a", 20));
        assert!(state.mark_current_thread_read().is_some());
    }

    #[test]
    fn opening_a_thread_marks_it_read_only_once() {
        let mut state = state_with_channels();
        state.select_thread(user_thread("t1", "a", 20));
        state.threads.threads = vec![user_thread("t1", "a", 20)];

        let action = state.mark_current_thread_read().unwrap();
        assert_eq!(
            action,
            Action::MarkThreadRead {
                thread_id: "t1".to_owned(),
                timestamp: 20,
            }
        );
        assert!(state.mark_current_thread_read().is_none());

        state.apply_event(UiEvent::ThreadMarkedRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        });
        assert!(!state.threads.threads[0].is_unread());
        assert!(state.mark_current_thread_read().is_none());
    }

    #[test]
    fn reopening_a_failed_thread_refreshes_the_read_attempt() {
        let mut state = state_with_channels();
        state.threads.threads = vec![user_thread("t1", "a", 20)];

        // First open sends the read request, which the server rejects.
        state.select_thread(user_thread("t1", "a", 20));
        let action = state.mark_current_thread_read().unwrap();
        assert_eq!(
            action,
            Action::MarkThreadRead {
                thread_id: "t1".to_owned(),
                timestamp: 20,
            }
        );
        state.apply_event(UiEvent::ThreadMarkFailed {
            thread_id: "t1".to_owned(),
            timestamp: 20,
            error: ApiError::Server {
                status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
                message: "temporary failure".to_owned(),
            },
        });
        // The failed timestamp was remembered; a retry on the same open would
        // be suppressed.
        assert!(state.mark_current_thread_read().is_none());

        // Closing and reopening the thread must lift the stale read marker, so
        // the read can be attempted (and complete) again.
        state.close_thread();
        state.select_thread(user_thread("t1", "a", 20));
        let action = state.mark_current_thread_read();
        assert_eq!(
            action,
            Some(Action::MarkThreadRead {
                thread_id: "t1".to_owned(),
                timestamp: 20,
            })
        );
        state.apply_event(UiEvent::ThreadMarkedRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        });
        assert!(!state.threads.threads[0].is_unread());
    }

    #[test]
    fn marking_the_only_unread_thread_read_then_server_confirms_clears_the_tray() {
        let mut state = state_with_channels();
        state.threads.threads = vec![user_thread("t1", "a", 20)];
        state.threads.threads_loaded = true;
        state.threads.threads_has_more = false;
        state.threads.tray_signal = TraySignal::Unread;

        state.select_thread(user_thread("t1", "a", 20));
        let action = state.mark_current_thread_read().unwrap();
        assert_eq!(
            action,
            Action::MarkThreadRead {
                thread_id: "t1".to_owned(),
                timestamp: 20,
            }
        );
        state.apply_event(UiEvent::ThreadMarkedRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        });

        assert!(!state.threads.threads[0].is_unread());
        // The read mark alone does not clear the tray: only the follow-up
        // combined server poll is authoritative.
        assert!(state.tray_has_unread());
        state.apply_event(unread_with_thread(false));
        assert!(
            !state.tray_has_unread(),
            "tray clears only once the server confirms nothing is unread"
        );
    }

    #[test]
    fn tray_signal_follows_the_server_and_is_not_moved_by_local_state() {
        let mut state = state_with_channels();
        // The visible list is incomplete; once the server says Read the icon is
        // clean regardless of any stale local unread.
        state.threads.threads = vec![user_thread("t1", "a", 20)];
        state.threads.threads_loaded = true;
        state.threads.threads_has_more = true;
        state.threads.tray_signal = TraySignal::Unread;

        state.apply_event(unread_with_thread(false));
        assert!(!state.tray_has_unread());

        // A later server answer to the unread side flips it back, even if the
        // local list itself did not change.
        state.apply_event(unread_with_thread(true));
        assert!(state.tray_has_unread());
    }

    #[test]
    fn complete_threads_reload_does_not_clear_the_signal_without_a_server_answer() {
        let mut state = state_with_channels();
        state.threads.tray_signal = TraySignal::Unread;

        let mut read_thread = user_thread("t1", "a", 10);
        read_thread.unread_replies = 0;
        let (generation, _) = state.begin_threads_load(true).unwrap();
        state.apply_event(UiEvent::ThreadsLoaded(Ok((
            generation,
            true,
            ThreadsPage {
                threads: vec![read_thread],
                total: 1,
            },
        ))));

        assert!(state.threads.threads_loaded);
        assert!(!state.threads.threads_has_more);
        // A forwarded list is not the tray source: the server still has to
        // confirm whether anything is unread before the signal moves.
        assert!(
            state.tray_has_unread(),
            "the tray signal must stay put until the server poll answers"
        );
        state.apply_event(unread_with_thread(false));
        assert!(!state.tray_has_unread());
    }

    #[test]
    fn incomplete_threads_reload_leaves_the_tray_signal_with_the_server() {
        let mut state = state_with_channels();
        state.threads.tray_signal = TraySignal::Unread;

        let (generation, _) = state.begin_threads_load(true).unwrap();
        state.apply_event(UiEvent::ThreadsLoaded(Ok((
            generation,
            true,
            ThreadsPage {
                threads: vec![],
                total: 5,
            },
        ))));
        // The list is pageable but that never lifts or clears the signal by
        // itself; only the server does.
        state.threads.tray_signal = TraySignal::Read;
        assert!(!state.tray_has_unread());
        state.threads.tray_signal = TraySignal::Unknown;
        assert!(
            !state.tray_has_unread(),
            "an empty local list is not unread"
        );
    }

    #[test]
    fn stale_threads_snapshot_does_not_resurrect_a_read_thread() {
        let mut state = state_with_channels();
        state.threads.threads = vec![user_thread("t1", "a", 20)];
        state.threads.threads_loaded = true;
        state.threads.threads_has_more = false;

        // Mark the thread read up to its last reply.
        state.select_thread(user_thread("t1", "a", 20));
        let action = state.mark_current_thread_read().unwrap();
        state.apply_event(UiEvent::ThreadMarkedRead {
            thread_id: "t1".to_owned(),
            timestamp: match action {
                Action::MarkThreadRead { timestamp, .. } => timestamp,
                _ => panic!("expected a read-mark action"),
            },
        });

        // A server refresh that still reports the thread unread races with the
        // read commit. The local watermark must keep the row read; the `@N`
        // badge must not flicker back.
        let (generation, _) = state.begin_threads_load(true).unwrap();
        state.apply_event(UiEvent::ThreadsLoaded(Ok((
            generation,
            true,
            ThreadsPage {
                threads: vec![user_thread("t1", "a", 20)],
                total: 1,
            },
        ))));

        assert!(
            !state.threads.threads[0].is_unread(),
            "a stale unread snapshot must not resurrect a thread already read locally"
        );
    }

    #[test]
    fn switching_team_clears_the_threads_list() {
        let mut state = state_with_channels();
        state.threads.threads = vec![user_thread("t1", "a", 20)];
        state.threads.threads_loaded = true;
        state.prepare_load_channels("b".to_owned());
        assert!(state.threads.threads.is_empty());
        assert!(!state.threads.threads_loaded);
        assert!(state.thread.selected_thread.is_none());
    }

    #[test]
    fn older_posts_keep_the_previous_first_post_as_scroll_anchor() {
        let mut state = state_with_channels();
        state.posts.posts = vec![post("newer", "a", 20), post("latest", "a", 30)];
        state.prepend_older_posts(vec![post("older", "a", 10)]);
        assert_eq!(state.posts.scroll_anchor_post_id.as_deref(), Some("newer"));
        assert_eq!(
            state
                .posts
                .posts
                .iter()
                .map(|post| post.id.as_str())
                .collect::<Vec<_>>(),
            vec!["older", "newer", "latest"]
        );
    }

    #[test]
    fn duplicate_older_posts_do_not_move_the_scroll_anchor() {
        let mut state = state_with_channels();
        state.posts.posts = vec![post("newer", "a", 20)];
        state.prepend_older_posts(vec![post("newer", "a", 20)]);
        assert!(state.posts.scroll_anchor_post_id.is_none());
    }

    #[test]
    fn older_thread_replies_keep_the_previous_first_reply_as_scroll_anchor() {
        let mut state = state_with_channels();
        state.thread.thread_posts = vec![reply("newer", "root", 20)];
        state.prepend_older_thread(
            "root",
            ThreadPage {
                posts: vec![reply("older", "root", 10)],
                has_older: false,
            },
        );
        assert_eq!(
            state.thread.thread_scroll_anchor_post_id.as_deref(),
            Some("newer")
        );
    }

    #[test]
    fn drafts_are_kept_per_channel() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.draft = "draft for a".to_owned();
        state.prepare_load_posts("b".to_owned());
        assert!(state.draft.is_empty());
        state.draft = "draft for b".to_owned();
        state.prepare_load_posts("a".to_owned());
        assert_eq!(state.draft, "draft for a");
        state.prepare_load_posts("b".to_owned());
        assert_eq!(state.draft, "draft for b");
    }

    #[test]
    fn refreshed_page_removes_deleted_posts_inside_its_window() {
        let mut state = state_with_channels();
        state.posts.posts = vec![
            post("old", "a", 10),
            post("first", "a", 20),
            post("deleted", "a", 25),
            post("kept", "a", 30),
            post("newer", "a", 40),
        ];
        state.merge_refreshed_posts(
            "a",
            PostsPage {
                posts: vec![post("first", "a", 20), post("kept", "a", 30)],
                has_older: true,
            },
        );
        assert_eq!(
            state
                .posts
                .posts
                .iter()
                .map(|post| post.id.as_str())
                .collect::<Vec<_>>(),
            vec!["old", "first", "kept", "newer"]
        );
    }

    #[test]
    fn short_refresh_removes_absent_posts_before_its_window() {
        let mut state = state_with_channels();
        state.posts.posts = vec![
            post("old", "a", 10),
            post("kept", "a", 30),
            post("newer", "a", 40),
        ];
        state.merge_refreshed_posts(
            "a",
            PostsPage {
                posts: vec![post("kept", "a", 30)],
                has_older: false,
            },
        );
        assert_eq!(
            state
                .posts
                .posts
                .iter()
                .map(|post| post.id.as_str())
                .collect::<Vec<_>>(),
            vec!["kept", "newer"]
        );
    }

    #[test]
    fn channel_read_requests_are_throttled() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.posts.posts = vec![post("p1", "a", 10)];
        assert!(state.mark_current_channel_read().is_some());
        state.apply_event(UiEvent::ReadMarkSucceeded {
            channel_id: "a".to_owned(),
            post_id: "p1".to_owned(),
            create_at: 10,
        });
        state.posts.posts.push(post("p2", "a", 20));
        assert!(state.mark_current_channel_read().is_none());
        assert!(
            state
                .channel_read_retry_delay()
                .is_some_and(|delay| delay <= READ_REQUEST_INTERVAL)
        );
        state.unread.last_read_request_at.insert(
            "a".to_owned(),
            Instant::now() - READ_REQUEST_INTERVAL - Duration::from_millis(1),
        );
        assert!(state.channel_read_retry_delay().is_none());
        assert!(state.mark_current_channel_read().is_some());
    }

    #[test]
    fn realtime_refresh_is_postponed_until_the_client_is_no_longer_busy() {
        let mut state = state_with_channels();
        state.selected_channel = Some("a".to_owned());
        state.begin_operation(OperationKind::Posts);
        state.apply_event(UiEvent::WebSocketConnected { reconnect: false });
        assert!(state.take_pending_refresh_posts().is_none());
        state.finish_operation(OperationKind::Posts);
        assert_eq!(
            state.take_pending_refresh_posts(),
            Some(Action::RefreshPosts("a".to_owned()))
        );
    }

    #[test]
    fn api_errors_set_the_explicit_error_status_flag() {
        let mut state = state_with_channels();
        state.set_status("Realtime отключён; переподключение");
        assert!(!state.status_is_error);
        state.apply_event(UiEvent::PostsLoaded(Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        })));
        assert!(state.status_is_error);
        assert!(state.status.contains("boom"));
    }
}
