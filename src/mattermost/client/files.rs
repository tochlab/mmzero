use super::*;

const DOWNLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(60 * 60);

impl ApiClient {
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
        let url = self.endpoint(&format!("users/{}/image", path_segment(user_id)))?;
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
                    let _ = read_limited(response, PREVIEW_BYTES_LIMIT).await;
                    return Ok(None);
                }
                let custom = response
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(has_custom_avatar_etag);
                let response = checked(response).await?;
                if !custom {
                    let _ = read_limited(response, PREVIEW_BYTES_LIMIT).await;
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

        let url = self.endpoint(&format!("files/{}", path_segment(file_id)))?;
        let _permit = self.acquire_transfer_permit().await?;
        let response = self.authorized(self.http.get(url))?.send().await?;
        let mut response = checked(response).await?;
        let expected_length = response.content_length();
        let encoded = response
            .headers()
            .contains_key(reqwest::header::CONTENT_ENCODING);
        if let Some(length) = expected_length
            && length > limit as u64
        {
            return Err(ApiError::AttachmentTooLarge { limit });
        }
        let mut written = 0u64;
        let deadline = tokio::time::Instant::now() + DOWNLOAD_TOTAL_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let chunk = tokio::time::timeout(remaining, response.chunk())
                .await
                .map_err(|_| ApiError::DownloadTimedOut)??;
            let Some(chunk) = chunk else {
                break;
            };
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
        if !encoded
            && let Some(expected) = expected_length
            && written < expected
        {
            return Err(ApiError::LocalIo(
                "download ended before the expected size".to_owned(),
            ));
        }
        Ok(written)
    }
}
