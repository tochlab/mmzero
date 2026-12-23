use super::*;

impl ApiClient {
    pub async fn user_threads(
        &self,
        team_id: &str,
        per_page: usize,
        page: usize,
    ) -> Result<ThreadsPage, ApiError> {
        self.user_threads_with_known_replies(team_id, per_page, page, &HashMap::new())
            .await
    }
    pub async fn user_threads_with_known_replies(
        &self,
        team_id: &str,
        per_page: usize,
        page: usize,
        known_replies: &HashMap<String, i64>,
    ) -> Result<ThreadsPage, ApiError> {
        let user_id = self.current_user_id()?;
        let query = threads_query(per_page, page);
        let query = query
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect::<Vec<_>>();
        let response: ThreadsResponse = self
            .get_json(
                &format!(
                    "users/{}/teams/{}/threads",
                    path_segment(user_id),
                    path_segment(team_id)
                ),
                &query,
            )
            .await?;

        let mut threads = response.threads;
        self.prepare_posts(threads.iter_mut().map(|thread| &mut thread.post))
            .await?;

        intern_posts(threads.iter_mut().map(|thread| &mut thread.post));

        self.hydrate_thread_attachments(&mut threads).await?;
        self.load_latest_thread_replies(&mut threads, known_replies)
            .await?;

        Ok(ThreadsPage {
            threads,
            total: response.total,
        })
    }
    async fn load_latest_thread_replies(
        &self,
        threads: &mut [UserThread],
        known_replies: &HashMap<String, i64>,
    ) -> Result<(), ApiError> {
        use futures_util::stream::{self, StreamExt};

        const LATEST_REPLY_CONCURRENCY: usize = 4;
        let targets = threads
            .iter()
            .enumerate()
            .filter_map(|(index, thread)| {
                let has_replies =
                    thread.reply_count > 0 || thread.last_reply_at > thread.post.create_at;
                let needs_load = has_replies
                    && known_replies
                        .get(&thread.id)
                        .is_none_or(|known_at| *known_at < thread.last_reply_at);
                needs_load.then(|| (index, thread.id.clone()))
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return Ok(());
        }
        let results = stream::iter(targets)
            .map(
                |(index, root_id)| async move { (index, self.latest_thread_reply(&root_id).await) },
            )
            .buffer_unordered(LATEST_REPLY_CONCURRENCY)
            .collect::<Vec<_>>()
            .await;
        let mut found = Vec::new();
        for (index, result) in results {
            match result {
                Ok(Some(reply)) => found.push((index, reply)),
                Ok(None) => {}
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {}
            }
        }
        let (indices, mut replies): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        if replies.is_empty() {
            return Ok(());
        }
        self.hydrate_posts_in_order(&mut replies).await?;
        for (index, reply) in indices.into_iter().zip(replies) {
            threads[index].last_reply = Some(reply);
        }
        Ok(())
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
