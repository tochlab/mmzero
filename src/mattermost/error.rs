use std::time::Duration;

use reqwest::StatusCode;
use serde::Deserialize;
use thiserror::Error;

pub(crate) const MAX_RETRIES: usize = 2;

pub(crate) const JSON_BODY_LIMIT: usize = 32 * 1024 * 1024;

const ERROR_BODY_LIMIT: usize = 64 * 1024;
const MAX_RATE_LIMIT_WAIT_SECONDS: u64 = 30;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("invalid server URL: {0}")]
    InvalidUrl(String),
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("could not decode server response: {0}")]
    Decode(String),
    #[error("authentication required or the Mattermost session has expired")]
    Unauthorized,
    #[error("invalid username or password")]
    InvalidCredentials,
    #[error(
        "Mattermost rate-limited the request; retry after {} seconds",
        .retry_after.unwrap_or(0)
    )]
    RateLimited { retry_after: Option<u64> },
    #[error("Mattermost returned {status}: {message}")]
    Server { status: StatusCode, message: String },
    #[error("attachment is too large (limit {limit} bytes)")]
    AttachmentTooLarge { limit: usize },
    #[error("server response is too large (limit {limit} bytes)")]
    ResponseTooLarge { limit: usize },
    #[error("internal error: {0}")]
    Internal(String),
    #[error("local file error: {0}")]
    LocalIo(String),
    #[error("download did not finish in time")]
    DownloadTimedOut,
    #[error("Mattermost did not return an id for every uploaded file")]
    InvalidUploadResponse,
    #[error("websocket error: {0}")]
    WebSocket(String),
}

impl ApiError {
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized)
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Server { status, .. } if *status == StatusCode::NOT_FOUND)
    }

    pub fn is_preview_unavailable(&self) -> bool {
        matches!(
            self,
            Self::Server { status, .. }
                if matches!(
                    *status,
                    StatusCode::BAD_REQUEST
                        | StatusCode::NOT_FOUND
                        | StatusCode::NOT_IMPLEMENTED
                )
        )
    }

    pub(crate) fn is_retryable(&self) -> bool {
        if matches!(self, Self::DownloadTimedOut) {
            return false;
        }
        if let Self::RateLimited {
            retry_after: Some(seconds),
        } = self
            && *seconds > MAX_RATE_LIMIT_WAIT_SECONDS
        {
            return false;
        }
        matches!(self, Self::RateLimited { .. } | Self::Network(_))
            || matches!(
                self,
                Self::Server { status, .. }
                    if status.is_server_error()
                        && *status != reqwest::StatusCode::NOT_IMPLEMENTED
            )
    }

    pub(crate) fn retry_delay(&self) -> Option<Duration> {
        match self {
            Self::RateLimited {
                retry_after: Some(seconds),
            } => Some(Duration::from_secs(*seconds)),
            _ => None,
        }
    }
}

pub(crate) fn retry_delay(error: &ApiError, attempt: usize) -> Duration {
    let explicit = error.retry_delay();
    let base = explicit.unwrap_or_else(|| Duration::from_millis(250 * (1u64 << attempt.min(4))));
    let jitter = Duration::from_millis(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_millis()
            .into(),
    );
    if explicit.is_some() {
        base + jitter
    } else {
        (base + jitter).min(Duration::from_secs(5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_retry_after_is_not_capped_to_five_seconds() {
        let delay = retry_delay(
            &ApiError::RateLimited {
                retry_after: Some(7),
            },
            1,
        );
        assert!(delay >= Duration::from_secs(7));
    }

    #[test]
    fn rate_limit_beyond_the_wait_budget_is_not_retried() {
        assert!(
            !ApiError::RateLimited {
                retry_after: Some(MAX_RATE_LIMIT_WAIT_SECONDS + 1),
            }
            .is_retryable()
        );
    }
}

async fn read_capped<F>(
    mut response: reqwest::Response,
    limit: usize,
    too_large: F,
) -> Result<Vec<u8>, ApiError>
where
    F: FnOnce(usize) -> ApiError,
{
    if let Some(length) = response.content_length()
        && length > limit as u64
    {
        return Err(too_large(limit));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(too_large(limit));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(crate) async fn read_limited(
    response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ApiError> {
    read_capped(response, limit, |limit| ApiError::AttachmentTooLarge {
        limit,
    })
    .await
}

async fn read_error_body(mut response: reqwest::Response) -> String {
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        if bytes.len().saturating_add(chunk.len()) > ERROR_BODY_LIMIT {
            return String::new();
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) async fn checked(response: reqwest::Response) -> Result<reqwest::Response, ApiError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let body = read_error_body(response).await;
    let parsed = serde_json::from_str::<MattermostError>(&body).ok();
    let message = parsed
        .as_ref()
        .map(|error| {
            if error.request_id.trim().is_empty() {
                error.message.clone()
            } else {
                format!("{} (request_id: {})", error.message, error.request_id)
            }
        })
        .unwrap_or_else(|| {
            status
                .canonical_reason()
                .unwrap_or("request failed")
                .to_owned()
        });
    if status == StatusCode::UNAUTHORIZED {
        return Err(ApiError::Unauthorized);
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(ApiError::RateLimited { retry_after });
    }
    Err(ApiError::Server { status, message })
}

pub(crate) async fn decode<T: for<'de> Deserialize<'de>>(
    response: reqwest::Response,
) -> Result<T, ApiError> {
    let bytes = read_capped(response, JSON_BODY_LIMIT, |limit| {
        ApiError::ResponseTooLarge { limit }
    })
    .await?;
    serde_json::from_slice(&bytes).map_err(|error| ApiError::Decode(error.to_string()))
}

#[derive(Deserialize)]
struct MattermostError {
    message: String,
    #[serde(default)]
    request_id: String,
}
