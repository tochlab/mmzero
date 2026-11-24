use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use zeroize::{Zeroize, Zeroizing};

use crate::mattermost::PAGE_SIZE;
use crate::mattermost::error::{ApiError, MAX_RETRIES, checked, decode, read_limited, retry_delay};
use crate::mattermost::models::{
    Channel, ChannelMember, ChannelUnread, ChannelUnreadResponse, CustomEmoji, FileAttachment,
    MentionUser, Post, PostList, PostsPage, Preference, Reaction, RecentEmoji, SharedString, Team,
    ThreadPage, ThreadsPage, ThreadsResponse, UnreadSnapshot, User, UserProfile, UserStatus,
    UserThread, count_unread_root_posts, intern_posts, thread_page, unread_count,
};
use crate::mattermost::realtime::clamp_post_message;

pub(crate) const USER_LOOKUP_BATCH: usize = 100;

pub(crate) const USER_NAME_TTL: Duration = Duration::from_secs(3600);

pub(crate) const MAX_CACHED_USER_NAMES: usize = 10_000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);

const PREVIEW_BYTES_LIMIT: usize = 8 * 1024 * 1024;
const ORIGINAL_BYTES_LIMIT: usize = 32 * 1024 * 1024;

pub(crate) const MAX_CONCURRENT_REQUESTS: usize = 8;

const MAX_CONCURRENT_TRANSFERS: usize = 4;

const CUSTOM_EMOJI_PAGE_SIZE: usize = 200;

const MAX_CUSTOM_EMOJI_PAGES: usize = 10;

const RECENT_EMOJI_CATEGORY: &str = "recent_emojis";

const API_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const READ_TIMEOUT: Duration = Duration::from_secs(30);

const PREVIEW_TOTAL_TIMEOUT: Duration = Duration::from_secs(60);

const ORIGINAL_TOTAL_TIMEOUT: Duration = Duration::from_secs(300);

const UPLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(600);

const MAX_MEMBERSHIP_FILTER_UNREAD: i64 = 200;

const TRAY_THREADS_PAGE_SIZE: usize = 200;

const TRAY_THREADS_MAX_PAGES: usize = 5;

pub type WebSocketStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileVariant {
    Preview,

    Original,

    UserAvatar,

    CustomEmoji,
}

impl FileVariant {
    pub(crate) fn byte_limit(self) -> usize {
        match self {
            Self::Preview | Self::UserAvatar | Self::CustomEmoji => PREVIEW_BYTES_LIMIT,
            Self::Original => ORIGINAL_BYTES_LIMIT,
        }
    }

    pub(crate) fn path(self, id: &str) -> String {
        match self {
            Self::Preview => format!("files/{id}/preview"),
            Self::Original => format!("files/{id}"),
            Self::UserAvatar => format!("users/{id}/image"),
            Self::CustomEmoji => format!("emoji/{id}/image"),
        }
    }

    fn total_timeout(self, timeouts: &Timeouts) -> Duration {
        match self {
            Self::Preview | Self::UserAvatar | Self::CustomEmoji => timeouts.preview_total,
            Self::Original => timeouts.original_total,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Timeouts {
    pub(crate) connect: Duration,
    pub(crate) read: Duration,
    pub(crate) request: Duration,
    pub(crate) preview_total: Duration,
    pub(crate) original_total: Duration,
    pub(crate) upload_total: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: CONNECT_TIMEOUT,
            read: READ_TIMEOUT,
            request: API_REQUEST_TIMEOUT,
            preview_total: PREVIEW_TOTAL_TIMEOUT,
            original_total: ORIGINAL_TOTAL_TIMEOUT,
            upload_total: UPLOAD_TOTAL_TIMEOUT,
        }
    }
}

#[derive(Clone)]
pub struct ApiClient {
    http: Client,
    pub(crate) api_base: Url,
    pub(crate) rate_limit: Arc<tokio::sync::Semaphore>,
    transfer_permits: Arc<tokio::sync::Semaphore>,
    timeouts: Timeouts,
    token: Option<Zeroizing<String>>,
    user_id: Option<String>,
    username: Option<String>,
    pub(crate) user_names: Arc<Mutex<HashMap<String, (SharedString, Instant)>>>,

    user_message_names: Arc<Mutex<HashMap<String, (SharedString, Instant)>>>,

    user_lookup_lock: Arc<tokio::sync::Mutex<()>>,
}

impl ApiClient {
    pub fn new(server_url: &str) -> Result<Self, ApiError> {
        let normalized = normalize_server_url(server_url);
        let mut base =
            Url::parse(&normalized).map_err(|error| ApiError::InvalidUrl(error.to_string()))?;
        if base.scheme() != "https" {
            return Err(ApiError::InvalidUrl(
                "URL must use https:// (plain http:// is not supported)".to_owned(),
            ));
        }
        if base.query().is_some() || base.fragment().is_some() {
            return Err(ApiError::InvalidUrl(
                "URL must not contain a query or fragment".to_owned(),
            ));
        }
        let path = base.path().trim_end_matches('/');
        let api_path = if path.ends_with("/api/v4") {
            path.to_owned()
        } else if path.is_empty() || path == "/" {
            "/api/v4".to_owned()
        } else {
            format!("{path}/api/v4")
        };
        base.set_path(&format!("{api_path}/"));
        Self::from_base(base, Timeouts::default())
    }

    fn from_base(api_base: Url, timeouts: Timeouts) -> Result<Self, ApiError> {
        let http = Client::builder()
            .user_agent(concat!("mmzero/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(timeouts.connect)
            .read_timeout(timeouts.read)
            .gzip(true)
            .redirect(Policy::none())
            .build()?;
        Ok(Self {
            http,
            api_base,
            rate_limit: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_REQUESTS)),
            transfer_permits: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_TRANSFERS)),
            timeouts,
            token: None,
            user_id: None,
            username: None,
            user_names: Arc::new(Mutex::new(HashMap::new())),
            user_message_names: Arc::new(Mutex::new(HashMap::new())),
            user_lookup_lock: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(api_base: Url, timeouts: Timeouts) -> Result<Self, ApiError> {
        Self::from_base(api_base, timeouts)
    }

    #[cfg(test)]
    pub fn with_user_id_for_test(mut self, user_id: &str) -> Self {
        self.user_id = Some(user_id.to_owned());
        self
    }

    #[cfg(test)]
    pub(crate) fn with_token_for_test(mut self, token: &str) -> Self {
        self.token = Some(Zeroizing::new(token.to_owned()));
        self
    }

    pub async fn login(&mut self, username: &str, password: &str) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct LoginRequest<'a> {
            login_id: &'a str,
            password: &'a str,
        }

        let response = {
            let _permit = self.acquire_permit().await?;
            self.http
                .post(self.endpoint("users/login")?)
                .timeout(self.timeouts.request)
                .json(&LoginRequest {
                    login_id: username,
                    password,
                })
                .send()
                .await?
        };

        let response = match checked(response).await {
            Ok(response) => response,
            Err(ApiError::Unauthorized) => return Err(ApiError::InvalidCredentials),
            Err(error) => return Err(error),
        };
        let token = response
            .headers()
            .get("Token")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or(ApiError::Unauthorized)?;
        let user = decode::<User>(response).await?;
        if let Some(mut previous) = self.token.take() {
            previous.zeroize();
        }
        self.token = Some(Zeroizing::new(token));
        let message_name = user.message_author_name();
        let user_id = user.id;
        self.user_id = Some(user_id.clone());
        self.remember_message_name(&user_id, &message_name);
        self.username = Some(user.username);
        Ok(())
    }

    pub async fn logout(&self) -> Result<(), ApiError> {
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(self.http.post(self.endpoint("users/logout")?))?
                .json(&serde_json::json!({}))
                .send()
                .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub fn user_id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    pub async fn teams(&self) -> Result<Vec<Team>, ApiError> {
        let user_id = self.current_user_id()?;
        self.get_json(&format!("users/{user_id}/teams"), &[]).await
    }

    pub async fn channels(&self, team_id: &str) -> Result<Vec<Channel>, ApiError> {
        let user_id = self.current_user_id()?;
        let mut channels: Vec<Channel> = self
            .get_json(&format!("users/{user_id}/teams/{team_id}/channels"), &[])
            .await?;
        channels.retain(Channel::is_team_channel);
        Ok(channels)
    }

    pub async fn direct_channels(&self) -> Result<Vec<Channel>, ApiError> {
        use futures_util::stream::{self, StreamExt};

        let user_id = self.current_user_id()?;
        let mut channels: Vec<Channel> = self
            .get_json(&format!("users/{user_id}/channels"), &[])
            .await?;
        channels.retain(|channel| matches!(channel.channel_type.as_str(), "D" | "G"));

        let direct_peers = channels
            .iter()
            .filter(|channel| channel.channel_type == "D")
            .filter_map(|channel| channel.peer_id(user_id).map(str::to_owned))
            .collect::<HashSet<_>>();
        let group_channel_ids = channels
            .iter()
            .filter(|channel| channel.channel_type == "G")
            .map(|channel| channel.id.clone())
            .collect::<Vec<_>>();
        let membership_results =
            stream::iter(group_channel_ids.into_iter().map(|channel_id| async move {
                let members: Vec<ChannelMember> = self
                    .get_json(&format!("channels/{channel_id}/members"), &[])
                    .await?;
                Ok::<_, ApiError>((channel_id, members))
            }))
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        let mut memberships = Vec::new();
        for result in membership_results {
            match result {
                Ok(membership) => memberships.push(membership),
                Err(error) if error.is_unauthorized() => return Err(error),

                Err(_) => {}
            }
        }

        let mut group_members = HashMap::new();
        let mut user_ids = direct_peers;
        for (channel_id, members) in memberships {
            let member_ids = members
                .into_iter()
                .map(|member| member.user_id)
                .filter(|member_id| member_id != user_id)
                .collect::<Vec<_>>();
            user_ids.extend(member_ids.iter().cloned());
            group_members.insert(channel_id, member_ids);
        }

        if let Err(error) = self.resolve_users(&user_ids).await
            && error.is_unauthorized()
        {
            return Err(error);
        }
        let names = lock_unpoisoned(&self.user_names).clone();

        let message_names = lock_unpoisoned(&self.user_message_names).clone();
        for channel in &mut channels {
            match channel.channel_type.as_str() {
                "D" => {
                    if let Some(peer_id) = channel.peer_id(user_id) {
                        channel.peer_name =
                            message_names.get(peer_id).map(|(name, _)| name.to_string());
                    }
                }
                "G" => {
                    let mut member_names = group_members
                        .get(&channel.id)
                        .into_iter()
                        .flatten()
                        .filter_map(|member_id| {
                            names.get(member_id).map(|(name, _)| name.to_string())
                        })
                        .collect::<Vec<_>>();
                    member_names.sort_by_key(|name| name.to_lowercase());
                    member_names.dedup();
                    channel.member_names = member_names;
                }
                _ => {}
            }
        }
        Ok(channels)
    }

    pub async fn direct_channel(&self, other_user_id: &str) -> Result<Channel, ApiError> {
        let current_user_id = self.current_user_id()?;
        if other_user_id.is_empty() || other_user_id == current_user_id {
            return Err(ApiError::Internal(
                "a direct chat requires a different user".to_owned(),
            ));
        }
        let mut user_ids = [current_user_id, other_user_id];
        user_ids.sort_unstable();
        self.post_json("channels/direct", &user_ids).await
    }

    pub async fn create_channel(
        &self,
        team_id: &str,
        name: &str,
        display_name: &str,
        channel_type: &str,
    ) -> Result<Channel, ApiError> {
        if !matches!(channel_type, "O" | "P") {
            return Err(ApiError::Internal(
                "a channel must be public or private".to_owned(),
            ));
        }
        self.post_json(
            "channels",
            &CreateChannel {
                team_id,
                name,
                display_name,
                channel_type,
            },
        )
        .await
    }

    pub async fn team_users_page(
        &self,
        team_id: &str,
        page: usize,
        per_page: usize,
    ) -> Result<Vec<MentionUser>, ApiError> {
        let page = page.to_string();
        let per_page = per_page.clamp(1, 200).to_string();
        let users: Vec<User> = self
            .get_json(
                "users",
                &[
                    ("in_team", team_id),
                    ("active", "true"),
                    ("page", page.as_str()),
                    ("per_page", per_page.as_str()),
                ],
            )
            .await?;
        Ok(users
            .into_iter()
            .filter(|user| !user.username.trim().is_empty())
            .map(User::into_mention_user)
            .collect())
    }

    pub async fn search_users(
        &self,
        term: &str,
        team_id: &str,
        limit: usize,
    ) -> Result<Vec<MentionUser>, ApiError> {
        let users: Vec<User> = self
            .post_json(
                "users/search",
                &SearchUsers {
                    term,
                    team_id,
                    limit: limit.clamp(1, 100),
                },
            )
            .await?;
        Ok(users
            .into_iter()
            .filter(|user| !user.username.trim().is_empty())
            .map(User::into_mention_user)
            .collect())
    }

    pub async fn search_users_by_name(
        &self,
        term: &str,
        team_id: &str,
        limit: usize,
    ) -> Result<Vec<MentionUser>, ApiError> {
        let tokens = term.split_whitespace().collect::<Vec<_>>();
        if tokens.is_empty() {
            return Ok(Vec::new());
        }
        if tokens.len() == 1 {
            return self.search_users(term, team_id, limit).await;
        }
        let mut users = Vec::new();
        for token in tokens {
            users.extend(self.search_users(token, team_id, limit).await?);
        }
        users.sort_by(|first, second| first.id.cmp(&second.id));
        users.dedup_by(|first, second| first.id == second.id);
        Ok(users)
    }

    pub async fn mention_users(
        &self,
        channel_id: &str,
        direct_peer_id: Option<&str>,
    ) -> Result<Vec<MentionUser>, ApiError> {
        let current_user_id = self.current_user_id()?.to_owned();

        let mut user_ids = if let Some(peer_id) = direct_peer_id {
            vec![peer_id.to_owned()]
        } else {
            const MEMBERS_PAGE_SIZE: usize = 200;
            const MAX_MENTION_USERS: usize = 10_000;
            let mut ids = Vec::new();
            let mut page = 0usize;
            loop {
                let page_text = page.to_string();
                let per_page_text = MEMBERS_PAGE_SIZE.to_string();
                let members: Vec<ChannelMember> = self
                    .get_json(
                        &format!("channels/{channel_id}/members"),
                        &[
                            ("page", page_text.as_str()),
                            ("per_page", per_page_text.as_str()),
                        ],
                    )
                    .await?;
                let count = members.len();
                let remaining = MAX_MENTION_USERS.saturating_sub(ids.len());
                ids.extend(
                    members
                        .into_iter()
                        .map(|member| member.user_id)
                        .filter(|id| !id.is_empty())
                        .take(remaining),
                );
                if count < MEMBERS_PAGE_SIZE || ids.len() >= MAX_MENTION_USERS {
                    break;
                }
                page += 1;
            }
            ids.truncate(MAX_MENTION_USERS);
            ids
        };
        if !user_ids.iter().any(|id| id == &current_user_id) {
            user_ids.push(current_user_id);
        }
        user_ids.sort();
        user_ids.dedup();
        let mut users = self.users_by_ids(&user_ids).await?;

        users.retain(|user| !user.username.is_empty());
        Ok(users)
    }

    async fn users_by_ids(&self, user_ids: &[String]) -> Result<Vec<MentionUser>, ApiError> {
        use futures_util::stream::{self, StreamExt};

        let chunks = user_ids
            .chunks(USER_LOOKUP_BATCH)
            .map(<[String]>::to_vec)
            .collect::<Vec<_>>();
        let pages = stream::iter(chunks)
            .map(|chunk| async move {
                let page: Vec<User> = self.post_json_retrying("users/ids", &chunk).await?;
                Ok::<_, ApiError>(page)
            })
            .buffer_unordered(MAX_CONCURRENT_REQUESTS)
            .collect::<Vec<_>>()
            .await;
        let mut users = Vec::with_capacity(user_ids.len());
        for page in pages {
            users.extend(page?.into_iter().map(User::into_mention_user));
        }
        users.sort_by_key(|user| user.display_name.to_lowercase());
        users.dedup_by(|first, second| first.id == second.id);
        Ok(users)
    }

    pub async fn user_profile(&self, user_id: &str) -> Result<UserProfile, ApiError> {
        let profile_path = format!("users/{user_id}");
        let status_path = format!("users/{user_id}/status");
        let (profile, status) = tokio::join!(
            self.get_json::<User>(&profile_path, &[]),
            self.get_json::<UserStatus>(&status_path, &[])
        );
        let profile = profile?;

        let status = match status {
            Ok(status) => Some(status),
            Err(error) if error.is_unauthorized() => return Err(error),
            Err(_) => None,
        };
        Ok(profile.into_user_profile(status))
    }

    pub async fn mark_channel_viewed(
        &self,
        channel_id: &str,
        previous_channel_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?;
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(
                self.http
                    .post(self.endpoint(&format!("channels/members/{user_id}/view"))?),
            )?
            .json(&ViewChannel {
                channel_id,
                prev_channel_id: previous_channel_id,
            })
            .send()
            .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub async fn user_threads(
        &self,
        team_id: &str,
        per_page: usize,
        before: Option<&str>,
    ) -> Result<ThreadsPage, ApiError> {
        let user_id = self.current_user_id()?;
        let query = threads_query(per_page, before);
        let query = query
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect::<Vec<_>>();
        let response: ThreadsResponse = self
            .get_json(&format!("users/{user_id}/teams/{team_id}/threads"), &query)
            .await?;

        let mut threads = response.threads;
        for thread in &mut threads {
            clamp_post_message(&mut thread.post.message);
        }
        let user_ids = threads
            .iter()
            .filter(|thread| !thread.post.user_id.is_empty())
            .map(|thread| thread.post.user_id.to_string())
            .collect::<HashSet<_>>();

        if let Err(error) = self.resolve_message_authors(&user_ids).await
            && error.is_unauthorized()
        {
            return Err(error);
        }
        {
            let names = lock_unpoisoned(&self.user_message_names);
            for thread in &mut threads {
                thread.post.username = names
                    .get(thread.post.user_id.as_ref())
                    .map(|(name, _)| name.clone())
                    .or_else(|| trimmed_name(&thread.post.username))
                    .unwrap_or_else(|| SharedString::from(crate::mattermost::UNKNOWN_USER));
            }
        }

        intern_posts(threads.iter_mut().map(|thread| &mut thread.post));

        self.hydrate_thread_attachments(&mut threads).await?;

        Ok(ThreadsPage {
            threads,
            total: response.total,
        })
    }

    pub async fn mark_thread_read(
        &self,
        team_id: &str,
        thread_id: &str,
        timestamp: i64,
    ) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?;
        let path = thread_read_path(user_id, team_id, thread_id, timestamp);
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(self.http.put(self.endpoint(&path)?))?
                .send()
                .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub async fn set_channel_muted(&self, channel_id: &str, muted: bool) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?;
        let path = format!("channels/{channel_id}/members/{user_id}/notify_props");
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(self.http.put(self.endpoint(&path)?))?
                .json(&serde_json::json!({
                    "mark_unread": if muted { "mention" } else { "all" }
                }))
                .send()
                .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub async fn unread_snapshot(
        &self,
        channels: &[Channel],
        team_id: Option<&str>,
        all_team_ids: &[String],
    ) -> Result<UnreadSnapshot, ApiError> {
        use futures_util::stream::{self, StreamExt};

        let current_user_id = self.current_user_id()?.to_owned();
        let wanted = channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<HashSet<_>>();
        let channel_totals = channels
            .iter()
            .map(|channel| {
                (
                    channel.id.as_str(),
                    (channel.total_msg_count, channel.total_msg_count_root),
                )
            })
            .collect::<HashMap<_, _>>();
        let mut snapshot = UnreadSnapshot::default();

        let mut team_ids = all_team_ids.to_vec();
        if let Some(team_id) = team_id
            && !team_ids.iter().any(|id| id == team_id)
        {
            team_ids.push(team_id.to_owned());
        }
        let client = self.clone();
        let member_results = stream::iter(team_ids.into_iter().map(|team_id| {
            let client = client.clone();
            let current_user_id = current_user_id.clone();
            async move {
                let path = format!("users/{current_user_id}/teams/{team_id}/channels/members");
                let result = client.get_json::<Vec<ChannelMember>>(&path, &[]).await;
                (team_id, result)
            }
        }))
        .buffer_unordered(4)
        .collect::<Vec<_>>()
        .await;

        let mut selected_members = None;
        for (loaded_team_id, result) in member_results {
            match result {
                Ok(members) => {
                    for member in &members {
                        if member.notify_props.is_muted() {
                            snapshot.muted.insert(member.channel_id.clone());
                        }
                    }
                    if Some(loaded_team_id.as_str()) == team_id {
                        selected_members = Some(members);
                    }
                }
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {}
            }
        }

        if let Some(members) = selected_members {
            for member in members {
                if wanted.contains(member.channel_id.as_str()) {
                    let (total_all, total_root) = channel_totals
                        .get(member.channel_id.as_str())
                        .copied()
                        .unwrap_or((0, None));
                    let (total, viewed, mention_count) = match (total_root, member.msg_count_root) {
                        (Some(root), Some(viewed_root)) => {
                            (root, viewed_root, member.mention_count_root)
                        }
                        _ => (total_all, member.msg_count, member.mention_count),
                    };
                    let msg_count = unread_count(total, viewed, &member.notify_props.mark_unread);

                    let all_msg_count = unread_count(
                        total_all,
                        member.msg_count,
                        &member.notify_props.mark_unread,
                    );
                    snapshot.states.insert(
                        member.channel_id,
                        ChannelUnread {
                            msg_count,
                            mention_count,
                            last_viewed_at: member.last_viewed_at,
                            all_msg_count,
                            membership_filtered: false,
                        },
                    );
                }
            }
        }

        let missing = channels
            .iter()
            .filter(|channel| !snapshot.states.contains_key(&channel.id))
            .map(|channel| (channel.id.clone(), current_user_id.clone()))
            .collect::<Vec<_>>();
        let client = self.clone();
        let results = stream::iter(missing.into_iter().map(|(channel_id, user_id)| {
            let client = client.clone();
            async move {
                let unread: Result<ChannelUnreadResponse, ApiError> = client
                    .get_json(
                        &format!("users/{user_id}/channels/{channel_id}/unread"),
                        &[],
                    )
                    .await;
                let member: Result<ChannelMember, ApiError> = client
                    .get_json(&format!("channels/{channel_id}/members/{user_id}"), &[])
                    .await;
                (channel_id, unread, member)
            }
        }))
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await;
        for (channel_id, result, member) in results {
            match result {
                Ok(unread) => {
                    let msg_count = unread.msg_count_root.unwrap_or(unread.msg_count);
                    snapshot.states.insert(
                        channel_id.clone(),
                        ChannelUnread {
                            msg_count: msg_count.max(0),
                            mention_count: unread.channel_mention_count(),
                            last_viewed_at: 0,
                            all_msg_count: unread.msg_count.max(0),
                            membership_filtered: false,
                        },
                    );
                }
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {
                    snapshot.failed.insert(channel_id.clone());
                }
            }
            match member {
                Ok(member) if member.notify_props.is_muted() => {
                    if let Some(unread) = snapshot.states.get_mut(&channel_id) {
                        unread.msg_count = 0;
                        unread.all_msg_count = 0;
                    }
                    snapshot.muted.insert(channel_id);
                }
                Err(error) if error.is_unauthorized() => return Err(error),
                Ok(_) | Err(_) => {}
            }
        }
        self.exclude_membership_system_posts(&mut snapshot, channels, &current_user_id)
            .await?;

        match self.has_unread_threads(all_team_ids, &snapshot.muted).await {
            Ok(unread) => snapshot.thread_unread = Some(unread),
            Err(error) if error.is_unauthorized() => return Err(error),
            Err(_) => {}
        }
        Ok(snapshot)
    }

    async fn exclude_membership_system_posts(
        &self,
        snapshot: &mut UnreadSnapshot,
        channels: &[Channel],
        current_user_id: &str,
    ) -> Result<(), ApiError> {
        use futures_util::stream::{self, StreamExt};

        let channels = channels
            .iter()
            .map(|channel| (channel.id.as_str(), channel))
            .collect::<HashMap<_, _>>();
        let candidates = snapshot
            .states
            .iter()
            .filter_map(|(channel_id, unread)| {
                let channel = channels.get(channel_id.as_str())?;
                if !channel.is_team_channel()
                    || unread.msg_count <= 0
                    || unread.msg_count > MAX_MEMBERSHIP_FILTER_UNREAD
                    || unread.last_viewed_at <= 0
                {
                    return None;
                }
                Some((channel_id.clone(), unread.last_viewed_at))
            })
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return Ok(());
        }

        let client = self.clone();
        let results = stream::iter(candidates.into_iter().map(|(channel_id, since)| {
            let client = client.clone();
            async move {
                let result = client.posts_since(&channel_id, since).await;
                (channel_id, since, result)
            }
        }))
        .buffer_unordered(4)
        .collect::<Vec<_>>()
        .await;
        for (channel_id, since, result) in results {
            match result {
                Ok(posts) => {
                    let count = count_unread_root_posts(&posts, since, current_user_id);
                    if let Some(unread) = snapshot.states.get_mut(&channel_id) {
                        unread.msg_count = count;
                        unread.membership_filtered = true;
                    }
                }
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {}
            }
        }
        Ok(())
    }

    async fn posts_since(&self, channel_id: &str, since: i64) -> Result<Vec<Post>, ApiError> {
        let since = since.to_string();
        let posts: PostList = self
            .get_json(
                &format!("channels/{channel_id}/posts"),
                &[
                    ("since", since.as_str()),
                    ("collapsedThreads", "true"),
                    ("skipFetchThreads", "true"),
                ],
            )
            .await?;
        Ok(posts.ordered_posts())
    }

    pub async fn has_unread_threads(
        &self,
        team_ids: &[String],
        muted_channels: &HashSet<String>,
    ) -> Result<bool, ApiError> {
        use futures_util::stream::{self, StreamExt};

        if team_ids.is_empty() {
            return Ok(false);
        }
        let user_id = self.current_user_id()?.to_owned();
        let client = self.clone();
        let muted_channels = muted_channels.clone();
        let results = stream::iter(team_ids.iter().cloned().map(|team_id| {
            let client = client.clone();
            let user_id = user_id.clone();
            let muted_channels = muted_channels.clone();
            async move {
                if muted_channels.is_empty() {
                    let page = client
                        .get_json::<ThreadsResponse>(
                            &format!("users/{user_id}/teams/{team_id}/threads"),
                            &[
                                ("unread", "true"),
                                ("totalsOnly", "true"),
                                ("per_page", "1"),
                            ],
                        )
                        .await?;
                    return Ok::<bool, ApiError>(
                        page.total_unread_threads > 0 || !page.threads.is_empty(),
                    );
                }

                let mut before = None;
                for _ in 0..TRAY_THREADS_MAX_PAGES {
                    let mut query = threads_query(TRAY_THREADS_PAGE_SIZE, before.as_deref());
                    query.push(("unread", "true".to_owned()));
                    let query = query
                        .iter()
                        .map(|(key, value)| (*key, value.as_str()))
                        .collect::<Vec<_>>();
                    let page: ThreadsResponse = client
                        .get_json(&format!("users/{user_id}/teams/{team_id}/threads"), &query)
                        .await?;
                    if page
                        .threads
                        .iter()
                        .any(|thread| thread.is_unread_for(&muted_channels))
                    {
                        return Ok::<bool, ApiError>(true);
                    }
                    if page.threads.len() < TRAY_THREADS_PAGE_SIZE {
                        return Ok::<bool, ApiError>(false);
                    }
                    before = page.threads.last().map(|thread| thread.id.clone());
                    if before.is_none() {
                        return Ok::<bool, ApiError>(false);
                    }
                }
                Ok::<bool, ApiError>(true)
            }
        }))
        .buffer_unordered(4)
        .collect::<Vec<_>>()
        .await;
        let mut unread = false;
        for result in results {
            unread |= result?;
        }
        Ok(unread)
    }

    pub async fn connect_websocket(&self) -> Result<WebSocketStream, ApiError> {
        let mut socket_url = self.api_base.clone();
        socket_url
            .set_scheme("wss")
            .map_err(|_| ApiError::InvalidUrl("unsupported websocket scheme".to_owned()))?;
        socket_url = socket_url
            .join("websocket")
            .map_err(|error| ApiError::InvalidUrl(error.to_string()))?;
        let token = self.token.as_deref().ok_or(ApiError::Unauthorized)?;
        let connection = tokio::time::timeout(
            CONNECT_TIMEOUT,
            tokio_tungstenite::connect_async(socket_url.as_str()),
        )
        .await
        .map_err(|_| ApiError::WebSocket("timed out connecting to websocket".to_owned()))?
        .map_err(|error| ApiError::WebSocket(error.to_string()))?;
        let mut socket = connection.0;
        socket
            .send(WsMessage::Text(
                serde_json::json!({
                    "seq": 1,
                    "action": "authentication_challenge",
                    "data": { "token": token }
                })
                .to_string()
                .into(),
            ))
            .await
            .map_err(|error| ApiError::WebSocket(error.to_string()))?;

        let deadline = tokio::time::Instant::now() + AUTH_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(ApiError::WebSocket(
                    "timed out waiting for websocket authentication".to_owned(),
                ));
            }
            let incoming = tokio::time::timeout(remaining, socket.next())
                .await
                .map_err(|_| {
                    ApiError::WebSocket("timed out waiting for websocket authentication".to_owned())
                })?;
            match incoming {
                Some(Ok(WsMessage::Text(text))) => {
                    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                        continue;
                    };
                    if value.get("seq_reply").is_some() {
                        if value
                            .get("status")
                            .and_then(|status| status.as_str())
                            .is_some_and(|status| status.eq_ignore_ascii_case("OK"))
                        {
                            return Ok(socket);
                        }
                        return Err(ApiError::Unauthorized);
                    }
                }
                Some(Ok(WsMessage::Ping(payload))) => {
                    socket
                        .send(WsMessage::Pong(payload))
                        .await
                        .map_err(|error| ApiError::WebSocket(error.to_string()))?;
                }
                Some(Ok(WsMessage::Close(frame))) => {
                    return Err(ApiError::WebSocket(format!(
                        "websocket closed during authentication: {frame:?}"
                    )));
                }
                Some(Err(error)) => {
                    return Err(ApiError::WebSocket(error.to_string()));
                }
                None => {
                    return Err(ApiError::WebSocket(
                        "websocket closed during authentication".to_owned(),
                    ));
                }
                _ => {}
            }
        }
    }

    pub async fn posts(&self, channel_id: &str) -> Result<PostsPage, ApiError> {
        let posts: PostList = self
            .get_json(
                &format!("channels/{channel_id}/posts"),
                &[
                    ("page", "0"),
                    ("per_page", &PAGE_SIZE.to_string()),
                    ("collapsedThreads", "true"),
                ],
            )
            .await?;

        let has_older = posts.order.len() >= PAGE_SIZE;
        let posts = posts
            .ordered_posts()
            .into_iter()
            .filter(|post| post.root_id.is_empty())
            .collect();
        Ok(PostsPage {
            posts: self.hydrate_posts(posts).await?,
            has_older,
        })
    }

    pub async fn pinned_posts(&self, channel_id: &str) -> Result<Vec<Post>, ApiError> {
        let posts: PostList = self
            .get_json(&format!("channels/{channel_id}/pinned"), &[])
            .await?;
        self.hydrate_posts(posts.ordered_posts()).await
    }

    pub async fn post(&self, post_id: &str) -> Result<Post, ApiError> {
        let post: Post = self.get_json(&format!("posts/{post_id}"), &[]).await?;
        self.hydrate_posts(vec![post])
            .await?
            .pop()
            .ok_or_else(|| ApiError::Internal("post was not returned".to_owned()))
    }

    pub async fn posts_before(
        &self,
        channel_id: &str,
        post_id: &str,
    ) -> Result<Vec<Post>, ApiError> {
        self.channel_posts_around(channel_id, "before", post_id)
            .await
    }

    pub async fn posts_after(
        &self,
        channel_id: &str,
        post_id: &str,
    ) -> Result<Vec<Post>, ApiError> {
        self.channel_posts_around(channel_id, "after", post_id)
            .await
    }

    async fn channel_posts_around(
        &self,
        channel_id: &str,
        key: &str,
        post_id: &str,
    ) -> Result<Vec<Post>, ApiError> {
        let per_page = PAGE_SIZE.to_string();
        let posts: PostList = self
            .get_json(
                &format!("channels/{channel_id}/posts"),
                &[
                    (key, post_id),
                    ("per_page", per_page.as_str()),
                    ("collapsedThreads", "true"),
                ],
            )
            .await?;
        let posts = posts
            .ordered_posts()
            .into_iter()
            .filter(|post| post.root_id.is_empty())
            .collect::<Vec<_>>();
        let mut posts = self.hydrate_posts(posts).await?;
        posts.sort_by_key(|post| post.create_at);
        Ok(posts)
    }

    pub async fn set_post_pinned(&self, post_id: &str, pinned: bool) -> Result<(), ApiError> {
        let action = if pinned { "pin" } else { "unpin" };
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(
                self.http
                    .post(self.endpoint(&format!("posts/{post_id}/{action}"))?),
            )?
            .json(&serde_json::json!({}))
            .send()
            .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub async fn add_reaction(
        &self,
        post_id: &str,
        emoji_name: &str,
    ) -> Result<Reaction, ApiError> {
        let user_id = self.current_user_id()?.to_owned();
        self.post_json(
            "reactions",
            &serde_json::json!({
                "user_id": user_id,
                "post_id": post_id,
                "emoji_name": emoji_name,
            }),
        )
        .await
    }

    pub async fn remove_reaction(&self, post_id: &str, emoji_name: &str) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?.to_owned();
        let path = format!(
            "users/{}/posts/{}/reactions/{}",
            path_segment(&user_id),
            path_segment(post_id),
            path_segment(emoji_name)
        );
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(self.http.delete(self.endpoint(&path)?))?
                .send()
                .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub async fn custom_emoji_list(&self) -> Result<Vec<CustomEmoji>, ApiError> {
        let mut all = Vec::new();
        for page in 0..MAX_CUSTOM_EMOJI_PAGES {
            let page = page.to_string();
            let per_page = CUSTOM_EMOJI_PAGE_SIZE.to_string();
            let query = [
                ("page", page.as_str()),
                ("per_page", per_page.as_str()),
                ("sort", "name"),
            ];
            let batch: Vec<CustomEmoji> = match self.get_json("emoji", &query).await {
                Ok(batch) => batch,
                Err(ApiError::Server { status, .. })
                    if status == reqwest::StatusCode::NOT_IMPLEMENTED =>
                {
                    break;
                }
                Err(error) => return Err(error),
            };
            let received = batch.len();
            all.extend(batch);
            if received < CUSTOM_EMOJI_PAGE_SIZE {
                break;
            }
        }
        Ok(all)
    }

    pub async fn recent_emoji(&self, user_id: &str) -> Result<Vec<RecentEmoji>, ApiError> {
        let path = format!(
            "users/{}/preferences/{}",
            path_segment(user_id),
            RECENT_EMOJI_CATEGORY
        );
        let preferences: Vec<Preference> = self.get_json(&path, &[]).await?;
        let value = preferences
            .iter()
            .find(|preference| preference.name == user_id)
            .map(|preference| preference.value.as_str())
            .unwrap_or("");
        Ok(serde_json::from_str(value).unwrap_or_default())
    }

    pub async fn save_recent_emoji(&self, user_id: &str, value: &str) -> Result<(), ApiError> {
        let body = serde_json::json!([{
            "user_id": user_id,
            "category": RECENT_EMOJI_CATEGORY,
            "name": user_id,
            "value": value,
        }]);
        let response = {
            let _permit = self.acquire_permit().await?;
            self.authorized_json(
                self.http
                    .put(self.endpoint(&format!("users/{}/preferences", path_segment(user_id)))?),
            )?
            .json(&body)
            .send()
            .await?
        };
        checked(response).await?;
        Ok(())
    }

    pub async fn thread_posts(&self, post_id: &str) -> Result<ThreadPage, ApiError> {
        let query = thread_query(PAGE_SIZE + 2);
        let query = query
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect::<Vec<_>>();
        let posts: PostList = self
            .get_json(&format!("posts/{post_id}/thread"), &query)
            .await?;
        let posts = self.hydrate_posts(posts.ordered_posts()).await?;
        Ok(thread_page(posts, post_id))
    }

    pub async fn older_thread_posts(
        &self,
        root_id: &str,
        before: &str,
        before_create_at: i64,
    ) -> Result<ThreadPage, ApiError> {
        let query = older_thread_query(before, before_create_at);
        let query = query
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect::<Vec<_>>();
        let posts: PostList = self
            .get_json(&format!("posts/{root_id}/thread"), &query)
            .await?;
        let posts = self.hydrate_posts(posts.ordered_posts()).await?;
        Ok(thread_page(posts, root_id))
    }

    pub async fn older_posts(&self, channel_id: &str, before: &str) -> Result<Vec<Post>, ApiError> {
        let posts: PostList = self
            .get_json(
                &format!("channels/{channel_id}/posts"),
                &[
                    ("before", before),
                    ("per_page", &PAGE_SIZE.to_string()),
                    ("collapsedThreads", "true"),
                ],
            )
            .await?;
        let posts = posts
            .ordered_posts()
            .into_iter()
            .filter(|post| post.root_id.is_empty())
            .collect();
        self.hydrate_posts(posts).await
    }

    pub async fn post_file_infos(&self, post_id: &str) -> Result<Vec<FileAttachment>, ApiError> {
        self.get_json(&format!("posts/{post_id}/files/info"), &[])
            .await
    }

    pub async fn file_bytes(
        &self,
        file_id: &str,
        variant: FileVariant,
    ) -> Result<Vec<u8>, ApiError> {
        let url = self.endpoint(&variant.path(file_id))?;
        let limit = variant.byte_limit();
        let total_timeout = variant.total_timeout(&self.timeouts);
        let mut attempt = 0;
        loop {
            let result: Result<Vec<u8>, ApiError> = async {
                let _permit = self.acquire_transfer_permit().await?;
                let response = self
                    .authorized(self.http.get(url.clone()))?
                    .timeout(total_timeout)
                    .send()
                    .await?;
                read_limited(checked(response).await?, limit).await
            }
            .await;
            match result {
                Ok(bytes) => return Ok(bytes),
                Err(error) if error.is_retryable() && attempt < MAX_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(retry_delay(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub async fn user_avatar_bytes(&self, user_id: &str) -> Result<Option<Vec<u8>>, ApiError> {
        let url = self.endpoint(&format!("users/{user_id}/image"))?;
        let mut attempt = 0;
        loop {
            let result: Result<Option<Vec<u8>>, ApiError> = async {
                let _permit = self.acquire_transfer_permit().await?;
                let response = self
                    .authorized(self.http.get(url.clone()))?
                    .timeout(self.timeouts.preview_total)
                    .send()
                    .await?;
                if response.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                let custom = response
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(has_custom_avatar_etag);
                let response = checked(response).await?;
                if !custom {
                    return Ok(None);
                }
                Ok(Some(read_limited(response, PREVIEW_BYTES_LIMIT).await?))
            }
            .await;
            match result {
                Ok(bytes) => return Ok(bytes),
                Err(error) if error.is_retryable() && attempt < MAX_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(retry_delay(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub async fn download_file<W>(
        &self,
        file_id: &str,
        writer: &mut W,
        limit: usize,
    ) -> Result<u64, ApiError>
    where
        W: tokio::io::AsyncWrite + Unpin,
    {
        use tokio::io::AsyncWriteExt as _;

        let url = self.endpoint(&format!("files/{file_id}"))?;
        let _permit = self.acquire_transfer_permit().await?;
        let response = self.authorized(self.http.get(url))?.send().await?;
        let mut response = checked(response).await?;
        if let Some(length) = response.content_length()
            && length > limit as u64
        {
            return Err(ApiError::AttachmentTooLarge { limit });
        }
        let mut written = 0u64;
        while let Some(chunk) = response.chunk().await? {
            written = written.saturating_add(chunk.len() as u64);
            if written > limit as u64 {
                return Err(ApiError::AttachmentTooLarge { limit });
            }
            writer
                .write_all(&chunk)
                .await
                .map_err(|error| ApiError::LocalIo(error.to_string()))?;
        }
        writer
            .flush()
            .await
            .map_err(|error| ApiError::LocalIo(error.to_string()))?;
        Ok(written)
    }

    async fn hydrate_posts(&self, mut posts: Vec<Post>) -> Result<Vec<Post>, ApiError> {
        for post in &mut posts {
            clamp_post_message(&mut post.message);
        }
        let user_ids = posts
            .iter()
            .filter(|post| !post.user_id.is_empty())
            .map(|post| post.user_id.to_string())
            .collect::<HashSet<_>>();

        if let Err(error) = self.resolve_message_authors(&user_ids).await
            && error.is_unauthorized()
        {
            return Err(error);
        }
        {
            let names = lock_unpoisoned(&self.user_message_names);
            for post in &mut posts {
                post.username = names
                    .get(post.user_id.as_ref())
                    .map(|(name, _)| name.clone())
                    .or_else(|| trimmed_name(&post.username))
                    .unwrap_or_else(|| SharedString::from(crate::mattermost::UNKNOWN_USER));
            }
        }
        self.hydrate_attachments(&mut posts).await?;

        posts.reverse();
        Ok(posts)
    }

    async fn hydrate_attachments(&self, posts: &mut [Post]) -> Result<(), ApiError> {
        let missing = posts
            .iter()
            .enumerate()
            .filter(|(_, post)| post.metadata.files.is_empty() && !post.file_ids.is_empty())
            .map(|(index, post)| (index, post.id.to_string()))
            .collect();
        for (index, files) in self.fetch_missing_file_infos(missing).await? {
            posts[index].metadata.files = files;
        }
        Ok(())
    }

    async fn hydrate_thread_attachments(&self, threads: &mut [UserThread]) -> Result<(), ApiError> {
        let missing = threads
            .iter()
            .enumerate()
            .filter(|(_, thread)| {
                thread.post.metadata.files.is_empty() && !thread.post.file_ids.is_empty()
            })
            .map(|(index, thread)| (index, thread.post.id.to_string()))
            .collect();
        for (index, files) in self.fetch_missing_file_infos(missing).await? {
            threads[index].post.metadata.files = files;
        }
        Ok(())
    }

    async fn fetch_missing_file_infos(
        &self,
        missing: Vec<(usize, String)>,
    ) -> Result<Vec<(usize, Vec<FileAttachment>)>, ApiError> {
        use futures_util::stream::{self, StreamExt};

        if missing.is_empty() {
            return Ok(Vec::new());
        }
        let results = stream::iter(missing)
            .map(|(index, post_id)| async move { (index, self.post_file_infos(&post_id).await) })
            .buffer_unordered(4)
            .collect::<Vec<_>>()
            .await;
        let mut fetched = Vec::new();
        for (index, result) in results {
            match result {
                Ok(files) => fetched.push((index, files)),
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {}
            }
        }
        Ok(fetched)
    }

    pub async fn hydrate_post(&self, mut post: Post) -> Result<Post, ApiError> {
        let fallback_name = trimmed_name(&post.username);
        if !post.user_id.is_empty()
            && let Err(error) = self
                .resolve_message_authors(&HashSet::from([post.user_id.to_string()]))
                .await
            && error.is_unauthorized()
        {
            return Err(error);
        }
        post.username = self
            .message_name_shared(post.user_id.as_ref())
            .or(fallback_name)
            .unwrap_or_else(|| SharedString::from(crate::mattermost::UNKNOWN_USER));
        let mut posts = [post];
        self.hydrate_attachments(&mut posts).await?;
        Ok(posts.into_iter().next().expect("one post"))
    }

    pub async fn create_post_with_files(
        &self,
        channel_id: &str,
        message: &str,
        file_ids: &[String],
    ) -> Result<Post, ApiError> {
        self.create_post_with_root(channel_id, message, None, file_ids)
            .await
    }

    pub async fn reply_to_post_with_files(
        &self,
        channel_id: &str,
        root_id: &str,
        message: &str,
        file_ids: &[String],
    ) -> Result<Post, ApiError> {
        self.create_post_with_root(channel_id, message, Some(root_id), file_ids)
            .await
    }

    pub async fn upload_files(
        &self,
        channel_id: &str,
        paths: &[std::path::PathBuf],
    ) -> Result<Vec<String>, ApiError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut form = reqwest::multipart::Form::new().text("channel_id", channel_id.to_owned());
        for path in paths {
            let metadata = tokio::fs::metadata(path)
                .await
                .map_err(|error| ApiError::LocalIo(error.to_string()))?;
            if !metadata.is_file() {
                return Err(ApiError::LocalIo("selected path is not a file".to_owned()));
            }
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("attachment")
                .to_owned();
            let part = reqwest::multipart::Part::stream_with_length(
                reqwest::Body::wrap_stream(file_stream(path.clone())),
                metadata.len(),
            )
            .file_name(file_name)
            .mime_str("application/octet-stream")
            .map_err(|error| ApiError::Internal(error.to_string()))?;
            form = form.part("files", part);
        }

        let _permit = self.acquire_transfer_permit().await?;
        let response = self
            .authorized(self.http.post(self.endpoint("files")?))?
            .timeout(self.timeouts.upload_total)
            .multipart(form)
            .send()
            .await?;
        let uploaded: UploadResponse = decode(checked(response).await?).await?;
        upload_file_ids(uploaded, paths.len())
    }

    async fn create_post_with_root(
        &self,
        channel_id: &str,
        message: &str,
        root_id: Option<&str>,
        file_ids: &[String],
    ) -> Result<Post, ApiError> {
        let mut post: Post = self
            .post_json(
                "posts",
                &CreatePost {
                    channel_id,
                    message,
                    root_id,
                    file_ids,
                },
            )
            .await?;
        let username = if !post.username.trim().is_empty() {
            post.username.to_string()
        } else {
            self.username.clone().unwrap_or_default()
        };
        post.username = self
            .message_name_shared(post.user_id.as_ref())
            .unwrap_or_else(|| SharedString::from(username));
        Ok(post)
    }

    fn message_name_shared(&self, user_id: &str) -> Option<SharedString> {
        let mut names = lock_unpoisoned(&self.user_message_names);
        let expired = names
            .get(user_id)
            .is_some_and(|(_, resolved)| resolved.elapsed() >= USER_NAME_TTL);
        if expired {
            names.remove(user_id);
            return None;
        }
        names.get(user_id).map(|(name, _)| name.clone())
    }

    fn remember_message_name(&self, user_id: &str, name: &str) {
        let Some(name) = trimmed_name(&SharedString::from(name)) else {
            return;
        };
        if name.as_str() == crate::mattermost::UNKNOWN_USER {
            return;
        }
        let mut names = lock_unpoisoned(&self.user_message_names);
        names.insert(user_id.to_owned(), (name, Instant::now()));
        trim_user_names(&mut names);
    }

    pub(crate) async fn resolve_users(&self, user_ids: &HashSet<String>) -> Result<(), ApiError> {
        let _guard = self.user_lookup_lock.lock().await;
        let now = Instant::now();
        let missing = {
            let names = lock_unpoisoned(&self.user_names);
            user_ids
                .iter()
                .filter(|user_id| {
                    !names
                        .get(*user_id)
                        .is_some_and(|(_, resolved)| now.duration_since(*resolved) < USER_NAME_TTL)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        if missing.is_empty() {
            return Ok(());
        }

        for chunk in missing.chunks(USER_LOOKUP_BATCH) {
            let page: Vec<User> = self.post_json_retrying("users/ids", chunk).await?;
            let mut names = lock_unpoisoned(&self.user_names);
            for user in page {
                let name = user.message_author_name();
                let display_name = user.display_name();

                self.remember_message_name(&user.id, &name);
                names.insert(user.id, (SharedString::from(display_name), Instant::now()));
            }
            trim_user_names(&mut names);
        }
        Ok(())
    }

    async fn resolve_message_authors(&self, user_ids: &HashSet<String>) -> Result<(), ApiError> {
        let _guard = self.user_lookup_lock.lock().await;
        let now = Instant::now();
        let missing = {
            let names = lock_unpoisoned(&self.user_message_names);
            user_ids
                .iter()
                .filter(|user_id| {
                    !names
                        .get(*user_id)
                        .is_some_and(|(_, resolved)| now.duration_since(*resolved) < USER_NAME_TTL)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        if missing.is_empty() {
            return Ok(());
        }
        for chunk in missing.chunks(USER_LOOKUP_BATCH) {
            let users: Vec<User> = self.post_json_retrying("users/ids", chunk).await?;
            for user in users {
                self.remember_message_name(&user.id, &user.message_author_name());
            }
        }
        Ok(())
    }

    pub(crate) async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        let url = self.endpoint(path)?;
        let mut attempt = 0;
        loop {
            let result: Result<T, ApiError> = async {
                let _permit = self.acquire_permit().await?;
                let response = self
                    .authorized_json(self.http.get(url.clone()))?
                    .query(query)
                    .send()
                    .await?;
                decode(checked(response).await?).await
            }
            .await;
            match result {
                Ok(value) => return Ok(value),
                Err(error) if error.is_retryable() && attempt < MAX_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(retry_delay(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn post_json<B: Serialize + ?Sized, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        let _permit = self.acquire_permit().await?;
        let response = self
            .authorized_json(self.http.post(self.endpoint(path)?))?
            .json(body)
            .send()
            .await?;
        decode(checked(response).await?).await
    }

    async fn post_json_retrying<B: Serialize + ?Sized, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        let url = self.endpoint(path)?;
        let mut attempt = 0;
        loop {
            let result: Result<T, ApiError> = async {
                let _permit = self.acquire_permit().await?;
                let response = self
                    .authorized_json(self.http.post(url.clone()))?
                    .json(body)
                    .send()
                    .await?;
                decode(checked(response).await?).await
            }
            .await;
            match result {
                Ok(value) => return Ok(value),
                Err(error) if error.is_retryable() && attempt < MAX_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(retry_delay(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn current_user_id(&self) -> Result<&str, ApiError> {
        self.user_id.as_deref().ok_or(ApiError::Unauthorized)
    }

    async fn acquire_permit(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ApiError> {
        self.rate_limit
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| ApiError::Internal("rate limiter is closed".to_owned()))
    }

    async fn acquire_transfer_permit(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ApiError> {
        self.transfer_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| ApiError::Internal("transfer limiter is closed".to_owned()))
    }

    fn authorized(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::RequestBuilder, ApiError> {
        let token = self.token.as_ref().ok_or(ApiError::Unauthorized)?;
        Ok(request.header("Authorization", format!("Bearer {}", token.as_str())))
    }

    fn authorized_json(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::RequestBuilder, ApiError> {
        self.authorized(request)
            .map(|request| request.timeout(self.timeouts.request))
    }

    fn endpoint(&self, path: &str) -> Result<Url, ApiError> {
        self.api_base
            .join(path)
            .map_err(|error| ApiError::InvalidUrl(error.to_string()))
    }
}

fn has_custom_avatar_etag(value: &str) -> bool {
    let value = value.trim().trim_start_matches("W/").trim_matches('"');
    !value.is_empty() && value != "0"
}

fn path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn threads_query(per_page: usize, before: Option<&str>) -> Vec<(&'static str, String)> {
    let mut query = vec![("per_page", per_page.to_string())];
    if let Some(before) = before {
        query.push(("before", before.to_owned()));
    }
    query
}

pub(crate) fn thread_query(per_page: usize) -> Vec<(&'static str, String)> {
    vec![
        ("perPage", per_page.to_string()),
        ("direction", "up".to_owned()),
    ]
}

pub(crate) fn older_thread_query(
    before: &str,
    before_create_at: i64,
) -> Vec<(&'static str, String)> {
    vec![
        ("fromPost", before.to_owned()),
        ("fromCreateAt", before_create_at.to_string()),
        ("direction", "up".to_owned()),
        ("perPage", (PAGE_SIZE + 2).to_string()),
    ]
}

pub(crate) fn thread_read_path(
    user_id: &str,
    team_id: &str,
    thread_id: &str,
    timestamp: i64,
) -> String {
    let read_at = timestamp.saturating_add(1);
    format!("users/{user_id}/teams/{team_id}/threads/{thread_id}/read/{read_at}")
}

pub(crate) fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn trim_user_names(names: &mut HashMap<String, (SharedString, Instant)>) {
    let now = Instant::now();
    names.retain(|_, (_, resolved)| now.saturating_duration_since(*resolved) < USER_NAME_TTL);
    if names.len() > MAX_CACHED_USER_NAMES {
        let mut entries: Vec<_> = names.drain().collect();

        entries.sort_by_key(|(_, (_, resolved))| *resolved);
        let excess = entries.len() - MAX_CACHED_USER_NAMES;
        entries.drain(..excess);
        names.extend(entries);
    }
}

fn trimmed_name(username: &SharedString) -> Option<SharedString> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed == username.as_str() {
        Some(username.clone())
    } else {
        Some(SharedString::from(trimmed))
    }
}

pub fn normalize_server_url(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    }
}

#[derive(Serialize)]
struct ViewChannel<'a> {
    channel_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    prev_channel_id: Option<&'a str>,
}

#[derive(Serialize)]
struct CreateChannel<'a> {
    team_id: &'a str,
    name: &'a str,
    display_name: &'a str,
    #[serde(rename = "type")]
    channel_type: &'a str,
}

#[derive(Serialize)]
struct SearchUsers<'a> {
    term: &'a str,
    team_id: &'a str,
    limit: usize,
}

#[derive(Serialize)]
pub(crate) struct CreatePost<'a> {
    pub(crate) channel_id: &'a str,
    pub(crate) message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) root_id: Option<&'a str>,
    #[serde(skip_serializing_if = "slice_is_empty")]
    pub(crate) file_ids: &'a [String],
}

fn slice_is_empty(slice: &&[String]) -> bool {
    slice.is_empty()
}

#[derive(Deserialize)]
pub(crate) struct UploadResponse {
    pub(crate) file_infos: Vec<UploadedFileId>,
}

#[derive(Deserialize)]
pub(crate) struct UploadedFileId {
    pub(crate) id: String,
}

pub(crate) fn upload_file_ids(
    response: UploadResponse,
    expected: usize,
) -> Result<Vec<String>, ApiError> {
    if response.file_infos.len() != expected
        || response
            .file_infos
            .iter()
            .any(|file| file.id.trim().is_empty())
    {
        return Err(ApiError::InvalidUploadResponse);
    }
    Ok(response
        .file_infos
        .into_iter()
        .map(|file| file.id)
        .collect())
}

fn file_stream(
    path: std::path::PathBuf,
) -> impl futures_util::Stream<Item = Result<Vec<u8>, std::io::Error>> {
    use tokio::io::AsyncReadExt as _;

    struct PendingFile {
        path: Option<std::path::PathBuf>,
        file: Option<tokio::fs::File>,
    }

    futures_util::stream::try_unfold(
        PendingFile {
            path: Some(path),
            file: None,
        },
        |mut state| async move {
            let file = if let Some(file) = state.file.as_mut() {
                file
            } else {
                let path = state
                    .path
                    .take()
                    .expect("path is present until the file is opened");
                state.file = Some(tokio::fs::File::open(path).await?);
                state.file.as_mut().expect("file was just opened")
            };
            let mut buffer = vec![0_u8; 64 * 1024];
            let read = file.read(&mut buffer).await?;
            if read == 0 {
                return Ok::<_, std::io::Error>(None);
            }
            buffer.truncate(read);
            Ok::<_, std::io::Error>(Some((buffer, state)))
        },
    )
}
