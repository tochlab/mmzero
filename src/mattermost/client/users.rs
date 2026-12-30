use super::*;
use crate::mattermost::{CustomStatus, OwnStatus};

const MAX_SEARCH_LIMIT: usize = 200;

impl ApiClient {
    pub async fn teams(&self) -> Result<Vec<Team>, ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        self.get_json(&format!("users/{user_id}/teams"), &[]).await
    }
    pub async fn channels(&self, team_id: &str) -> Result<Vec<Channel>, ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let team_id = path_segment(team_id);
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
            .get_json(&format!("users/{}/channels", path_segment(user_id)), &[])
            .await?;
        channels.retain(Channel::is_direct);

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
                    .get_json(
                        &format!("channels/{}/members", path_segment(&channel_id)),
                        &[],
                    )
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
        let names = lock_unpoisoned(&self.user_names);
        for channel in &mut channels {
            match channel.channel_type.as_str() {
                "D" => {
                    if let Some(peer_id) = channel.peer_id(user_id) {
                        channel.peer_name =
                            names.message.get(peer_id).map(|(name, _)| name.to_string());
                    }
                }
                "G" => {
                    let mut member_names = group_members
                        .get(&channel.id)
                        .into_iter()
                        .flatten()
                        .filter_map(|member_id| {
                            names
                                .display
                                .get(member_id)
                                .map(|(name, _)| name.to_string())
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
        Ok(mention_users_from(users))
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
                    limit: limit.clamp(1, MAX_SEARCH_LIMIT),
                },
            )
            .await?;
        Ok(mention_users_from(users))
    }
    pub async fn search_users_by_name(
        &self,
        term: &str,
        team_id: &str,
        limit: usize,
    ) -> Result<Vec<MentionUser>, ApiError> {
        const MAX_SEARCH_TOKENS: usize = 4;
        let tokens = term
            .split_whitespace()
            .map(|token| token.trim_start_matches('@'))
            .filter(|token| !token.is_empty())
            .take(MAX_SEARCH_TOKENS)
            .collect::<Vec<_>>();
        if tokens.is_empty() {
            return Ok(Vec::new());
        }
        if tokens.len() == 1 {
            return self.search_users(tokens[0], team_id, limit).await;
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
            const MAX_MEMBER_PAGES: usize = MAX_MENTION_USERS / MEMBERS_PAGE_SIZE;
            let mut ids = Vec::new();
            let mut page = 0usize;
            loop {
                let page_text = page.to_string();
                let per_page_text = MEMBERS_PAGE_SIZE.to_string();
                let members: Vec<ChannelMember> = self
                    .get_json(
                        &format!("channels/{}/members", path_segment(channel_id)),
                        &[
                            ("page", page_text.as_str()),
                            ("per_page", per_page_text.as_str()),
                        ],
                    )
                    .await?;
                let count = members.len();
                let before = ids.len();
                let remaining = MAX_MENTION_USERS.saturating_sub(ids.len());
                ids.extend(
                    members
                        .into_iter()
                        .map(|member| member.user_id)
                        .filter(|id| !id.is_empty())
                        .take(remaining),
                );
                if count < MEMBERS_PAGE_SIZE
                    || ids.len() >= MAX_MENTION_USERS
                    || ids.len() == before
                    || page + 1 >= MAX_MEMBER_PAGES
                {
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
    async fn fetch_users_by_ids(&self, user_ids: &[String]) -> Result<Vec<User>, ApiError> {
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
            users.extend(page?);
        }
        Ok(users)
    }

    async fn users_by_ids(&self, user_ids: &[String]) -> Result<Vec<MentionUser>, ApiError> {
        let users = self.fetch_users_by_ids(user_ids).await?;
        let mut users = users
            .into_iter()
            .filter(|user| !user.is_deactivated())
            .map(User::into_mention_user)
            .collect::<Vec<_>>();
        users.sort_by_key(|user| user.display_name.to_lowercase());
        users.dedup_by(|first, second| first.id == second.id);
        Ok(users)
    }
    pub async fn user_custom_statuses(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<(String, Option<CustomStatus>)>, ApiError> {
        let user_ids = unique_nonempty_ids(user_ids);
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }
        let users = self.fetch_users_by_ids(&user_ids).await?;
        Ok(users
            .into_iter()
            .map(|user| {
                let custom_status = user.custom_status();
                (user.id, custom_status)
            })
            .collect())
    }

    pub async fn user_statuses(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<(String, PresenceStatus)>, ApiError> {
        let user_ids = unique_nonempty_ids(user_ids);
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }
        let statuses: Vec<UserStatus> = self
            .post_json_retrying("users/status/ids", &user_ids)
            .await?;
        Ok(statuses
            .into_iter()
            .filter(|status| !status.user_id.is_empty())
            .map(|status| (status.user_id.clone(), status.presence_status()))
            .filter(|(_, status)| *status != PresenceStatus::Unknown)
            .collect())
    }

    pub async fn own_status(&self) -> Result<OwnStatus, ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let status_path = format!("users/{user_id}/status");
        let user_path = format!("users/{user_id}");
        let (status, user) = tokio::join!(
            self.get_json::<UserStatus>(&status_path, &[]),
            self.get_json::<User>(&user_path, &[])
        );
        let status = match status {
            Err(error) if error.is_unauthorized() => return Err(error),
            result => result,
        };
        let user = match user {
            Err(error) if error.is_unauthorized() => return Err(error),
            result => result,
        };
        let status = status?;
        let user = user?;
        Ok(OwnStatus {
            presence: status.presence_status(),
            dnd_end_time: status.dnd_end_time(),
            custom_status: user.custom_status(),
        })
    }

    pub async fn set_own_status(
        &self,
        status: &str,
        dnd_end_time: i64,
    ) -> Result<(PresenceStatus, i64), ApiError> {
        #[derive(Serialize)]
        struct UpdateStatus<'a> {
            user_id: &'a str,
            status: &'a str,
            dnd_end_time: i64,
        }
        let user_id = self.current_user_id()?;
        let path = format!("users/{}/status", path_segment(user_id));
        let updated: UserStatus = self
            .put_json(
                &path,
                &UpdateStatus {
                    user_id,
                    status,
                    dnd_end_time,
                },
            )
            .await?;
        Ok((updated.presence_status(), updated.dnd_end_time()))
    }

    pub async fn set_own_custom_status(
        &self,
        emoji: &str,
        text: &str,
        expires_at: Option<&str>,
    ) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct UpdateCustomStatus<'a> {
            emoji: &'a str,
            text: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            duration: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            expires_at: Option<&'a str>,
        }
        let user_id = path_segment(self.current_user_id()?);
        let path = format!("users/{user_id}/status/custom");
        let body = UpdateCustomStatus {
            emoji,
            text,
            duration: expires_at.map(|_| "date_and_time"),
            expires_at,
        };
        self.send_request(&|client| {
            Ok(client
                .authorized_json(client.http.put(client.endpoint(&path)?))?
                .json(&body))
        })
        .await?;
        Ok(())
    }

    pub async fn clear_own_custom_status(&self) -> Result<(), ApiError> {
        let user_id = path_segment(self.current_user_id()?);
        let path = format!("users/{user_id}/status/custom");
        self.send_request(&|client| {
            client.authorized_json(client.http.delete(client.endpoint(&path)?))
        })
        .await?;
        Ok(())
    }

    pub async fn user_profile(&self, user_id: &str) -> Result<UserProfile, ApiError> {
        let user_id = path_segment(user_id);
        let profile_path = format!("users/{user_id}");
        let status_path = format!("users/{user_id}/status");
        let (profile, status) = tokio::join!(
            self.get_json::<User>(&profile_path, &[]),
            self.get_json::<UserStatus>(&status_path, &[])
        );
        let status = match status {
            Ok(status) => Some(status),
            Err(error) if error.is_unauthorized() => return Err(error),
            Err(_) => None,
        };
        let profile = profile?;
        Ok(profile.into_user_profile(status))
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
                        .display
                        .get(*user_id)
                        .is_some_and(|(_, resolved)| now.duration_since(*resolved) < USER_NAME_TTL)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        if missing.is_empty() {
            return Ok(());
        }

        let users = self.fetch_users_by_ids(&missing).await?;
        let mut names = lock_unpoisoned(&self.user_names);
        for user in users {
            let name = SharedString::from(user.message_author_name());
            if name.as_str() != crate::mattermost::UNKNOWN_USER {
                names
                    .message
                    .insert(user.id.clone(), (name.clone(), Instant::now()));
            }
            names.display.insert(user.id, (name, Instant::now()));
        }
        trim_user_names(&mut names.display);
        trim_user_names(&mut names.message);
        Ok(())
    }
    pub(super) async fn resolve_message_authors(
        &self,
        user_ids: &HashSet<String>,
    ) -> Result<(), ApiError> {
        let _guard = self.user_lookup_lock.lock().await;
        let now = Instant::now();
        let missing = {
            let names = lock_unpoisoned(&self.user_names);
            user_ids
                .iter()
                .filter(|user_id| {
                    !names
                        .message
                        .get(*user_id)
                        .is_some_and(|(_, resolved)| now.duration_since(*resolved) < USER_NAME_TTL)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        if missing.is_empty() {
            return Ok(());
        }
        let users = self.fetch_users_by_ids(&missing).await?;
        let mut names = lock_unpoisoned(&self.user_names);
        for user in users {
            if let Some(name) = trimmed_name(&SharedString::from(user.message_author_name())) {
                names.message.insert(user.id, (name, Instant::now()));
            }
        }
        trim_user_names(&mut names.message);
        Ok(())
    }
    pub async fn user_display_names(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<(String, String)>, ApiError> {
        let ids: HashSet<String> = user_ids
            .iter()
            .filter(|user_id| !user_id.is_empty())
            .cloned()
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.resolve_users(&ids).await?;
        let names = lock_unpoisoned(&self.user_names);
        Ok(ids
            .iter()
            .filter_map(|user_id| {
                names
                    .display
                    .get(user_id)
                    .map(|(name, _)| (user_id.clone(), name.to_string()))
            })
            .collect())
    }
    pub(super) fn message_name_shared(&self, user_id: &str) -> Option<SharedString> {
        let mut names = lock_unpoisoned(&self.user_names);
        let expired = names
            .message
            .get(user_id)
            .is_some_and(|(_, resolved)| resolved.elapsed() >= USER_NAME_TTL);
        if expired {
            names.message.remove(user_id);
            return None;
        }
        names.message.get(user_id).map(|(name, _)| name.clone())
    }
    pub(super) fn remember_message_name(&self, user_id: &str, name: &str) {
        let Some(name) = trimmed_name(&SharedString::from(name)) else {
            return;
        };
        if name.as_str() == crate::mattermost::UNKNOWN_USER {
            return;
        }
        let mut names = lock_unpoisoned(&self.user_names);
        names
            .message
            .insert(user_id.to_owned(), (name, Instant::now()));
        trim_user_names(&mut names.message);
    }
}

fn mention_users_from(users: Vec<User>) -> Vec<MentionUser> {
    users
        .into_iter()
        .filter(|user| !user.username.trim().is_empty())
        .map(User::into_mention_user)
        .collect()
}

fn unique_nonempty_ids(user_ids: &[String]) -> Vec<String> {
    user_ids
        .iter()
        .filter(|user_id| !user_id.is_empty())
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect()
}
