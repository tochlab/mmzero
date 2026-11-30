use super::*;

impl ApiClient {
    pub async fn user_threads(
        &self,
        team_id: &str,
        per_page: usize,
        page: usize,
    ) -> Result<ThreadsPage, ApiError> {
        let user_id = self.current_user_id()?;
        let query = threads_query(per_page, page);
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
            let names = lock_unpoisoned(&self.user_names);
            for thread in &mut threads {
                thread.post.username = names
                    .message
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
    pub async fn set_thread_following(
        &self,
        team_id: &str,
        thread_id: &str,
        following: bool,
    ) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?;
        let path = thread_following_path(user_id, team_id, thread_id);
        self.send_request(&|client| {
            let request = if following {
                client.http.put(client.endpoint(&path)?)
            } else {
                client.http.delete(client.endpoint(&path)?)
            };
            client.authorized_json(request)
        })
        .await?;
        Ok(())
    }

    pub async fn mark_thread_read(
        &self,
        team_id: &str,
        thread_id: &str,
        timestamp: i64,
    ) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?;
        let path = thread_read_path(user_id, team_id, thread_id, timestamp);
        self.send_request(&|client| {
            client.authorized_json(client.http.put(client.endpoint(&path)?))
        })
        .await?;
        Ok(())
    }
}
