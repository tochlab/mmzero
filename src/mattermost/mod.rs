//! Mattermost API client, request plumbing, data models and realtime parsing.

pub const PAGE_SIZE: usize = 50;
pub const THREADS_PAGE_SIZE: usize = 50;
/// Fallback author label used everywhere a user's display name is unknown.
pub const UNKNOWN_USER: &str = "Unknown user";

mod client;
mod error;
mod models;
mod realtime;

// Public API, kept identical to the previous single-module layout so no call
// site outside this module changes.
pub use client::{ApiClient, FileVariant, normalize_server_url};
pub use error::ApiError;
pub use models::{
    Channel, ChannelUnread, CustomStatus, FileAttachment, MentionUser, Post, PostsPage, Team,
    ThreadPage, ThreadsPage, UnreadSnapshot, UserProfile, UserThread,
};
pub use realtime::{RealtimeEvent, parse_realtime_event};

// Items used only by the tests; the non-test build has no consumer of these
// re-exports.
#[cfg(test)]
pub(crate) use client::{
    CreatePost, MAX_CACHED_USER_NAMES, MAX_CONCURRENT_REQUESTS, Timeouts, USER_NAME_TTL,
    UploadResponse, UploadedFileId, lock_unpoisoned, older_thread_query, thread_query,
    thread_read_path, threads_query, trim_user_names, upload_file_ids,
};
#[cfg(test)]
pub(crate) use error::JSON_BODY_LIMIT;
#[cfg(test)]
pub(crate) use models::{
    ChannelMember, ChannelUnreadResponse, PostList, PostMetadata, ThreadsResponse, UserPresence,
    count_unread_root_posts, thread_page, unread_count,
};

#[cfg(test)]
mod tests;
