use super::*;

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
}
