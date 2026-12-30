use super::*;

const POSTS_SINCE_PAGE_SIZE: usize = 200;
const POSTS_SINCE_MAX_PAGES: usize = 10;

impl ApiClient {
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
    pub async fn mark_channel_viewed(
        &self,
        channel_id: &str,
        previous_channel_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        self.send_request(&|client| {
            let path = format!("channels/members/{user_id}/view");
            Ok(client
                .authorized_json(client.http.post(client.endpoint(&path)?))?
                .json(&ViewChannel {
                    channel_id,
                    prev_channel_id: previous_channel_id,
                }))
        })
        .await?;
        Ok(())
    }
    pub async fn set_channel_muted(&self, channel_id: &str, muted: bool) -> Result<(), ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let channel_id = path_segment(channel_id);
        let path = format!("channels/{channel_id}/members/{user_id}/notify_props");
        self.send_request(&|client| {
            Ok(client
                .authorized_json(client.http.put(client.endpoint(&path)?))?
                .json(&serde_json::json!({
                    "mark_unread": if muted { "mention" } else { "all" }
                })))
        })
        .await?;
        Ok(())
    }
    pub async fn leave_channel(&self, channel_id: &str) -> Result<(), ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let channel_id = path_segment(channel_id);
        let path = format!("channels/{channel_id}/members/{user_id}");
        self.send_request(&|client| {
            client.authorized_json(client.http.delete(client.endpoint(&path)?))
        })
        .await?;
        Ok(())
    }
    pub async fn add_channel_members(
        &self,
        channel_id: &str,
        user_ids: &[String],
    ) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct AddChannelMembers<'a> {
            user_ids: &'a [String],
        }
        let channel_id = path_segment(channel_id);
        let path = format!("channels/{channel_id}/members");
        self.send_request(&|client| {
            Ok(client
                .authorized_json(client.http.post(client.endpoint(&path)?))?
                .json(&AddChannelMembers { user_ids }))
        })
        .await?;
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
                let path = format!(
                    "users/{}/teams/{}/channels/members",
                    path_segment(&current_user_id),
                    path_segment(&team_id)
                );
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
                        snapshot.desktop.insert(
                            member.channel_id.clone(),
                            member.notify_props.desktop.clone(),
                        );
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

                    snapshot.states.insert(
                        member.channel_id,
                        ChannelUnread {
                            msg_count,
                            mention_count,
                            last_viewed_at: member.last_viewed_at,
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
                let encoded_user = path_segment(&user_id);
                let encoded_channel = path_segment(&channel_id);
                let unread: Result<ChannelUnreadResponse, ApiError> = client
                    .get_json(
                        &format!("users/{encoded_user}/channels/{encoded_channel}/unread"),
                        &[],
                    )
                    .await;
                let member: Result<ChannelMember, ApiError> = client
                    .get_json(
                        &format!("channels/{encoded_channel}/members/{encoded_user}"),
                        &[],
                    )
                    .await;
                (channel_id, unread, member)
            }
        }))
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await;
        for (channel_id, result, member) in results {
            let last_viewed_at = member
                .as_ref()
                .map(|member| member.last_viewed_at)
                .unwrap_or(0);
            match result {
                Ok(unread) => {
                    let msg_count = unread.msg_count_root.unwrap_or(unread.msg_count);
                    snapshot.states.insert(
                        channel_id.clone(),
                        ChannelUnread {
                            msg_count: msg_count.max(0),
                            mention_count: unread.channel_mention_count(),
                            last_viewed_at,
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
                Ok(member) => {
                    snapshot
                        .desktop
                        .insert(channel_id.clone(), member.notify_props.desktop.clone());
                    if member.notify_props.is_muted() {
                        if let Some(unread) = snapshot.states.get_mut(&channel_id) {
                            unread.msg_count = 0;
                        }
                        snapshot.muted.insert(channel_id);
                    }
                }
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {
                    snapshot.states.remove(&channel_id);
                    snapshot.failed.insert(channel_id.clone());
                    snapshot.membership_failed.insert(channel_id);
                }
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
                Ok(Some(posts)) => {
                    let count = count_unread_posts(&posts, since, current_user_id);
                    if let Some(unread) = snapshot.states.get_mut(&channel_id) {
                        unread.msg_count = count;
                        unread.membership_filtered = true;
                    }
                }
                Ok(None) => {}
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {}
            }
        }
        Ok(())
    }
    async fn posts_since(
        &self,
        channel_id: &str,
        since: i64,
    ) -> Result<Option<Vec<Post>>, ApiError> {
        let since = since.to_string();
        let per_page = POSTS_SINCE_PAGE_SIZE.to_string();
        let mut seen = HashSet::new();
        let mut all = Vec::new();
        for page in 0..POSTS_SINCE_MAX_PAGES {
            let page = page.to_string();
            let posts = self
                .channel_post_list(
                    channel_id,
                    &[
                        ("since", since.as_str()),
                        ("page", page.as_str()),
                        ("per_page", per_page.as_str()),
                        ("collapsedThreads", "true"),
                        ("skipFetchThreads", "true"),
                    ],
                )
                .await?;
            let batch = posts.ordered_posts();
            if batch.is_empty() {
                return Ok(Some(all));
            }
            let mut added = 0usize;
            for post in batch {
                if seen.insert(post.id.clone()) {
                    all.push(post);
                    added += 1;
                }
            }
            if all.len() >= MAX_POSTS_SINCE {
                return Ok(None);
            }
            if added == 0 {
                return Ok(None);
            }
        }
        Ok(None)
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
                let threads_path = format!(
                    "users/{}/teams/{}/threads",
                    path_segment(&user_id),
                    path_segment(&team_id)
                );
                if muted_channels.is_empty() {
                    let page = client
                        .get_json::<ThreadsResponse>(
                            &threads_path,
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

                let mut seen = HashSet::new();
                for page_number in 0..TRAY_THREADS_MAX_PAGES {
                    let mut query = threads_query(TRAY_THREADS_PAGE_SIZE, page_number);
                    query.push(("unread", "true".to_owned()));
                    let query = query_refs(&query);
                    let page: ThreadsResponse = client.get_json(&threads_path, &query).await?;
                    if page.threads.is_empty() {
                        return Ok::<bool, ApiError>(false);
                    }
                    let mut added = 0usize;
                    for thread in page.threads {
                        if !seen.insert(thread.id.clone()) {
                            continue;
                        }
                        added += 1;
                        if thread.is_unread_for(&muted_channels) {
                            return Ok::<bool, ApiError>(true);
                        }
                    }
                    if added == 0 || (page.total > 0 && seen.len() >= page.total as usize) {
                        return Ok::<bool, ApiError>(false);
                    }
                }
                Ok::<bool, ApiError>(false)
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

    pub async fn favorite_channel_ids(&self, team_id: &str) -> Result<HashSet<String>, ApiError> {
        let categories = self.category_favorite_channel_ids(team_id).await;
        let legacy = self.legacy_favorite_channel_ids().await;
        match (categories, legacy) {
            (Ok(mut ids), Ok(more)) => {
                ids.extend(more);
                Ok(ids)
            }
            (Ok(ids), Err(error)) | (Err(error), Ok(ids)) => {
                if error.is_unauthorized() {
                    Err(error)
                } else {
                    Ok(ids)
                }
            }
            (Err(categories_error), Err(legacy_error)) => {
                if categories_error.is_unauthorized() {
                    Err(categories_error)
                } else if legacy_error.is_unauthorized() {
                    Err(legacy_error)
                } else {
                    Err(categories_error)
                }
            }
        }
    }

    pub async fn set_channel_favorite(
        &self,
        channel_id: &str,
        favorite: bool,
    ) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?;
        let preference = serde_json::json!({
            "user_id": user_id,
            "category": FAVORITE_CHANNEL_CATEGORY,
            "name": channel_id,
            "value": "true",
        });
        let path = if favorite {
            format!("users/{}/preferences", path_segment(user_id))
        } else {
            format!("users/{}/preferences/delete", path_segment(user_id))
        };
        self.send_request(&|client| {
            let request = if favorite {
                client.http.put(client.endpoint(&path)?)
            } else {
                client.http.post(client.endpoint(&path)?)
            };
            Ok(client
                .authorized_json(request)?
                .json(std::slice::from_ref(&preference)))
        })
        .await?;
        Ok(())
    }

    async fn category_favorite_channel_ids(
        &self,
        team_id: &str,
    ) -> Result<HashSet<String>, ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let team_id = path_segment(team_id);
        let path = format!("users/{user_id}/teams/{team_id}/channels/categories");
        let response: serde_json::Value = self.get_json(&path, &[]).await?;
        Ok(favorite_channel_ids_from_categories(&response))
    }

    async fn legacy_favorite_channel_ids(&self) -> Result<HashSet<String>, ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let path = format!("users/{user_id}/preferences/{FAVORITE_CHANNEL_CATEGORY}");
        let preferences: Vec<Preference> = self.get_json(&path, &[]).await?;
        Ok(preferences
            .into_iter()
            .filter(|preference| preference.value == "true")
            .map(|preference| preference.name)
            .collect())
    }
}

fn favorite_channel_ids_from_categories(value: &serde_json::Value) -> HashSet<String> {
    let mut ids = HashSet::new();
    collect_favorite_channel_ids(value, &mut ids);
    ids
}

fn collect_favorite_channel_ids(value: &serde_json::Value, ids: &mut HashSet<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("type").and_then(serde_json::Value::as_str) == Some("favorites")
                && let Some(channels) = map.get("channel_ids").and_then(serde_json::Value::as_array)
            {
                ids.extend(
                    channels
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned),
                );
            }
            if let Some(categories) = map.get("categories") {
                collect_favorite_channel_ids(categories, ids);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_favorite_channel_ids(item, ids);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "../../tests/mattermost/client/channels.rs"]
mod tests;
