use super::*;

impl ApiClient {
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
    pub async fn custom_emoji_by_name(&self, name: &str) -> Result<Option<CustomEmoji>, ApiError> {
        let path = format!("emoji/name/{}", path_segment(name));
        match self.get_json::<CustomEmoji>(&path, &[]).await {
            Ok(emoji) => Ok(Some(emoji)),
            Err(ApiError::Server { status, .. })
                if status == reqwest::StatusCode::NOT_FOUND
                    || status == reqwest::StatusCode::NOT_IMPLEMENTED =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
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
        self.send_request(&|client| {
            Ok(client
                .authorized_json(client.http.put(
                    client.endpoint(&format!("users/{}/preferences", path_segment(user_id)))?,
                ))?
                .json(&body))
        })
        .await?;
        Ok(())
    }
}
