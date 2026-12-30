use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use zeroize::{Zeroize, Zeroizing};

use crate::certificates::{TrustedCertificate, UntrustedCertificate, certificate_origin};
use crate::mattermost::PAGE_SIZE;
use crate::mattermost::error::{ApiError, MAX_RETRIES, checked, decode, read_limited, retry_delay};
use crate::mattermost::models::{
    Channel, ChannelMember, ChannelUnread, ChannelUnreadResponse, CustomEmoji, FileAttachment,
    MentionUser, Post, PostList, PostsPage, Preference, PresenceStatus, Reaction, RecentEmoji,
    SharedString, Team, ThreadPage, ThreadsPage, ThreadsResponse, UnreadSnapshot, User,
    UserProfile, UserStatus, UserThread, count_unread_posts, intern_posts, thread_page,
    unread_count,
};
use crate::mattermost::realtime::clamp_post_message;

mod channels;
mod emoji;
mod files;
mod posts;
mod realtime;
mod threads;
mod tls;
mod users;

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

pub(crate) const CUSTOM_EMOJI_CATALOG_LIMIT: usize =
    CUSTOM_EMOJI_PAGE_SIZE * MAX_CUSTOM_EMOJI_PAGES;

const RECENT_EMOJI_CATEGORY: &str = "recent_emojis";

pub(crate) const FAVORITE_CHANNEL_CATEGORY: &str = "favorite_channel";

const API_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const READ_TIMEOUT: Duration = Duration::from_secs(30);

const PREVIEW_TOTAL_TIMEOUT: Duration = Duration::from_secs(60);

const ORIGINAL_TOTAL_TIMEOUT: Duration = Duration::from_secs(300);

const UPLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(600);

const MAX_MEMBERSHIP_FILTER_UNREAD: i64 = 200;
const MAX_POSTS_SINCE: usize = 1_000;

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
        let id = path_segment(id);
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
    pub(crate) user_names: Arc<Mutex<UserNameCache>>,

    user_lookup_lock: Arc<tokio::sync::Mutex<()>>,
    tls: Arc<tls::ClientTls>,
}

#[derive(Default)]
pub(crate) struct UserNameCache {
    pub(crate) display: HashMap<String, (SharedString, Instant)>,
    pub(crate) message: HashMap<String, (SharedString, Instant)>,
}

impl ApiClient {
    #[cfg(test)]
    pub fn new(server_url: &str) -> Result<Self, ApiError> {
        Self::new_with_trusted_certificates(server_url, &[])
    }

    pub fn new_with_trusted_certificates(
        server_url: &str,
        trusted: &[TrustedCertificate],
    ) -> Result<Self, ApiError> {
        let normalized = normalize_server_url(server_url);
        let mut base =
            Url::parse(&normalized).map_err(|error| ApiError::InvalidUrl(error.to_string()))?;
        if base.scheme() != "https" {
            return Err(ApiError::InvalidUrl(
                "URL must use https:// (plain http:// is not supported)".to_owned(),
            ));
        }
        if !base.username().is_empty() || base.password().is_some() {
            return Err(ApiError::InvalidUrl(
                "URL must not contain credentials".to_owned(),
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
        Self::from_base_with_trusted(base, Timeouts::default(), trusted)
    }

    #[cfg(test)]
    fn from_base(api_base: Url, timeouts: Timeouts) -> Result<Self, ApiError> {
        Self::from_base_with_trusted(api_base, timeouts, &[])
    }

    fn from_base_with_trusted(
        api_base: Url,
        timeouts: Timeouts,
        trusted: &[TrustedCertificate],
    ) -> Result<Self, ApiError> {
        let origin = certificate_origin(&api_base);
        let pin = trusted
            .iter()
            .find(|certificate| certificate.origin == origin);
        let tls = Arc::new(tls::ClientTls::new(&origin, pin)?);
        let http = Client::builder()
            .user_agent(concat!("mmzero/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(timeouts.connect)
            .read_timeout(timeouts.read)
            .gzip(true)
            .redirect(Policy::none())
            .use_preconfigured_tls(tls.config.clone())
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
            user_names: Arc::new(Mutex::new(UserNameCache::default())),
            user_lookup_lock: Arc::new(tokio::sync::Mutex::new(())),
            tls,
        })
    }

    pub fn take_untrusted_certificate(&self) -> Option<UntrustedCertificate> {
        self.tls.take_untrusted_certificate()
    }

    pub fn trust_certificate(&self, certificate: &TrustedCertificate) -> bool {
        self.tls.set_trusted_certificate(certificate)
    }

    pub fn forget_trusted_certificate(&self, origin: &str) -> bool {
        self.tls.clear_trusted_certificate(origin)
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
        let token = Zeroizing::new(
            response
                .headers()
                .get("Token")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
                .ok_or(ApiError::Unauthorized)?,
        );
        let user = decode::<User>(response).await?;
        if let Some(mut previous) = self.token.take() {
            previous.zeroize();
        }
        self.token = Some(token);
        let message_name = user.message_author_name();
        let user_id = user.id;
        self.user_id = Some(user_id.clone());
        self.remember_message_name(&user_id, &message_name);
        self.username = Some(user.username);
        Ok(())
    }

    pub async fn logout(&self) -> Result<(), ApiError> {
        self.send_request(&|client| {
            Ok(client
                .authorized_json(client.http.post(client.endpoint("users/logout")?))?
                .json(&serde_json::json!({})))
        })
        .await?;
        Ok(())
    }

    async fn send_request<F>(&self, build: &F) -> Result<reqwest::Response, ApiError>
    where
        F: Fn(&Self) -> Result<reqwest::RequestBuilder, ApiError>,
    {
        let _permit = self.acquire_permit().await?;
        let response = build(self)?.send().await?;
        checked(response).await
    }

    async fn with_retry<T, F, Fut>(&self, retry: bool, mut operation: F) -> Result<T, ApiError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, ApiError>>,
    {
        let mut attempt = 0;
        loop {
            match operation().await {
                Ok(value) => return Ok(value),
                Err(error) if retry && error.is_retryable() && attempt < MAX_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(retry_delay(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn request_json<F, T>(&self, build: F, retry: bool) -> Result<T, ApiError>
    where
        F: Fn(&Self) -> Result<reqwest::RequestBuilder, ApiError>,
        T: for<'de> Deserialize<'de>,
    {
        self.with_retry(retry, || async {
            let response = self.send_request(&build).await?;
            decode(response).await
        })
        .await
    }

    pub fn user_id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    pub fn username(&self) -> Option<&str> {
        self.username.as_deref()
    }

    pub(crate) async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        self.request_json(
            |client| {
                client
                    .authorized_json(client.http.get(client.endpoint(path)?))
                    .map(|request| request.query(query))
            },
            true,
        )
        .await
    }

    async fn post_json<B: Serialize + ?Sized, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        self.post_json_with_retry(path, body, false).await
    }

    async fn post_json_retrying<B: Serialize + ?Sized, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        self.post_json_with_retry(path, body, true).await
    }

    async fn post_json_with_retry<B: Serialize + ?Sized, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
        retry: bool,
    ) -> Result<T, ApiError> {
        self.request_json(
            |client| {
                Ok(client
                    .authorized_json(client.http.post(client.endpoint(path)?))?
                    .json(body))
            },
            retry,
        )
        .await
    }

    async fn put_json<B: Serialize + ?Sized, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        self.request_json(
            |client| {
                Ok(client
                    .authorized_json(client.http.put(client.endpoint(path)?))?
                    .json(body))
            },
            true,
        )
        .await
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
        let header = Zeroizing::new(format!("Bearer {}", token.as_str()));
        Ok(request.header("Authorization", header.as_str()))
    }

    fn authorized_json(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::RequestBuilder, ApiError> {
        self.authorized(request)
            .map(|request| request.timeout(self.timeouts.request))
    }

    pub fn site_base(&self) -> Url {
        let mut base = self.api_base.clone();
        let path = base.path().trim_end_matches('/').to_owned();
        let path = path.strip_suffix("/api/v4").unwrap_or(&path).to_owned();
        base.set_path(if path.is_empty() { "/" } else { &path });
        base.set_query(None);
        base.set_fragment(None);
        base
    }

    fn endpoint(&self, path: &str) -> Result<Url, ApiError> {
        if path.split('/').any(is_dot_path_segment) {
            return Err(ApiError::InvalidUrl(
                "API endpoint contains a dot path segment".to_owned(),
            ));
        }
        let url = self
            .api_base
            .join(path)
            .map_err(|error| ApiError::InvalidUrl(error.to_string()))?;
        if url.origin() != self.api_base.origin()
            || !url.path().starts_with(self.api_base.path())
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ApiError::InvalidUrl(
                "API endpoint escaped the server API base path".to_owned(),
            ));
        }
        Ok(url)
    }
}

fn is_dot_path_segment(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "." | ".." | "%2e" | ".%2e" | "%2e." | "%2e%2e"
    )
}

fn has_custom_avatar_etag(value: &str) -> bool {
    let value = value.trim().trim_start_matches("W/").trim_matches('"');
    !value.is_empty() && value != "0"
}

pub(crate) fn path_segment(value: &str) -> String {
    if value == "." {
        return "%2E".to_owned();
    }
    if value == ".." {
        return "%2E%2E".to_owned();
    }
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

fn query_refs<'a>(query: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    query
        .iter()
        .map(|(key, value)| (*key, value.as_str()))
        .collect()
}

pub(crate) fn threads_query(per_page: usize, page: usize) -> Vec<(&'static str, String)> {
    vec![
        ("per_page", per_page.to_string()),
        ("page", page.to_string()),
    ]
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

pub(crate) fn thread_following_path(user_id: &str, team_id: &str, thread_id: &str) -> String {
    format!(
        "users/{}/teams/{}/threads/{}/following",
        path_segment(user_id),
        path_segment(team_id),
        path_segment(thread_id)
    )
}

pub(crate) fn thread_read_path(
    user_id: &str,
    team_id: &str,
    thread_id: &str,
    timestamp: i64,
) -> String {
    let read_at = timestamp.saturating_add(1);
    format!(
        "users/{}/teams/{}/threads/{}/read/{read_at}",
        path_segment(user_id),
        path_segment(team_id),
        path_segment(thread_id)
    )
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

#[cfg(test)]
#[path = "../../tests/mattermost/client_path.rs"]
mod path_tests;
