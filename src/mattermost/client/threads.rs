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
