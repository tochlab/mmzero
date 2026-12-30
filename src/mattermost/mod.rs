pub const PAGE_SIZE: usize = 50;
pub const THREADS_PAGE_SIZE: usize = 50;

pub const UNKNOWN_USER: &str = "Unknown user";

mod client;
mod error;
mod models;
mod permalink;
mod realtime;

pub(crate) use client::CUSTOM_EMOJI_CATALOG_LIMIT;
pub use client::{ApiClient, FileVariant, normalize_server_url};
pub use error::ApiError;
pub use models::{
    Channel, ChannelUnread, CustomEmoji, CustomStatus, FileAttachment, MentionUser,
    MessageAttachment, OwnStatus, Post, PostsPage, PresenceStatus, Reaction, RecentEmoji, Team,
    ThreadPage, ThreadsPage, UnreadSnapshot, UserPresence, UserProfile, UserThread,
};
pub use permalink::{MessagePermalink, build_message_permalink, parse_message_permalink};
pub use realtime::{RealtimeEvent, parse_realtime_event};

#[cfg(test)]
pub(crate) use client::{
    CreatePost, MAX_CACHED_USER_NAMES, MAX_CONCURRENT_REQUESTS, Timeouts, USER_NAME_TTL,
    UploadResponse, UploadedFileId, lock_unpoisoned, older_thread_query, thread_following_path,
    thread_query, thread_read_path, threads_query, trim_user_names, upload_file_ids,
};
#[cfg(test)]
pub(crate) use error::JSON_BODY_LIMIT;
#[cfg(test)]
pub(crate) use models::{
    ChannelMember, ChannelUnreadResponse, PostList, PostMetadata, ThreadsResponse,
    count_unread_posts, count_unread_root_posts, thread_page, unread_count,
};

#[cfg(test)]
#[path = "../tests/mattermost/mod.rs"]
mod tests;
