use super::*;

const UNREAD_WINDOW_AFTER: usize = 200;

impl ApiClient {
    pub(super) async fn channel_post_list(
        &self,
        channel_id: &str,
        query: &[(&str, &str)],
    ) -> Result<PostList, ApiError> {
        self.get_json(
            &format!("channels/{}/posts", path_segment(channel_id)),
            query,
        )
        .await
    }

    fn root_posts(posts: PostList) -> Vec<Post> {
        posts
            .ordered_posts()
            .into_iter()
            .filter(|post| post.root_id.is_empty())
            .collect()
    }

    pub async fn posts(&self, channel_id: &str) -> Result<PostsPage, ApiError> {
        let per_page = (PAGE_SIZE + 1).to_string();
        let posts = self
            .channel_post_list(
                channel_id,
                &[
                    ("page", "0"),
                    ("per_page", per_page.as_str()),
                    ("collapsedThreads", "true"),
                ],
            )
            .await?;

        let mut roots = Self::root_posts(posts);
        let has_older = roots.len() > PAGE_SIZE;
        if roots.len() > PAGE_SIZE {
            roots.truncate(PAGE_SIZE);
        }
        Ok(PostsPage {
            posts: self.hydrate_posts(roots).await?,
            has_older,
        })
    }
    pub async fn unread_posts(
        &self,
        channel_id: &str,
        limit_before: usize,
    ) -> Result<Vec<Post>, ApiError> {
        let user_id = self.current_user_id()?;
        let before = limit_before.to_string();
        let after = UNREAD_WINDOW_AFTER.to_string();
        let posts: PostList = self
            .get_json(
                &format!(
                    "users/{}/channels/{}/posts/unread",
                    path_segment(user_id),
                    path_segment(channel_id)
                ),
                &[
                    ("limit_before", before.as_str()),
                    ("limit_after", after.as_str()),
                    ("collapsedThreads", "true"),
                ],
            )
            .await?;
        let mut posts = self.hydrate_posts(Self::root_posts(posts)).await?;
        posts.sort_by_key(|post| post.create_at);
        Ok(posts)
    }
    pub async fn pinned_posts(&self, channel_id: &str) -> Result<Vec<Post>, ApiError> {
        let posts: PostList = self
            .get_json(
                &format!("channels/{}/pinned", path_segment(channel_id)),
                &[],
            )
            .await?;
        self.hydrate_posts(posts.ordered_posts()).await
    }
    pub async fn post(&self, post_id: &str) -> Result<Post, ApiError> {
        let post: Post = self
            .get_json(&format!("posts/{}", path_segment(post_id)), &[])
            .await?;
        self.hydrate_posts(vec![post])
            .await?
            .pop()
            .ok_or_else(|| ApiError::Internal("post was not returned".to_owned()))
    }
    pub async fn posts_after(
        &self,
        channel_id: &str,
        post_id: &str,
    ) -> Result<Vec<Post>, ApiError> {
        self.channel_posts_around(channel_id, "after", post_id)
            .await
    }
    async fn channel_posts_around(
        &self,
        channel_id: &str,
        key: &str,
        post_id: &str,
    ) -> Result<Vec<Post>, ApiError> {
        let per_page = PAGE_SIZE.to_string();
        let posts = self
            .channel_post_list(
                channel_id,
                &[
                    (key, post_id),
                    ("per_page", per_page.as_str()),
                    ("collapsedThreads", "true"),
                ],
            )
            .await?;
        let mut posts = self.hydrate_posts(Self::root_posts(posts)).await?;
        posts.sort_by_key(|post| post.create_at);
        Ok(posts)
    }
    pub async fn patch_post(&self, post_id: &str, message: &str) -> Result<Post, ApiError> {
        #[derive(Serialize)]
        struct PostPatch<'a> {
            message: &'a str,
        }

        let post: Post = self
            .put_json(
                &format!("posts/{}/patch", path_segment(post_id)),
                &PostPatch { message },
            )
            .await?;
        self.hydrate_post(post).await
    }
    pub async fn delete_post(&self, post_id: &str) -> Result<(), ApiError> {
        let path = format!("posts/{}", path_segment(post_id));
        self.send_request(&|client| {
            client.authorized_json(client.http.delete(client.endpoint(&path)?))
        })
        .await?;
        Ok(())
    }
    pub async fn set_post_pinned(&self, post_id: &str, pinned: bool) -> Result<(), ApiError> {
        let action = if pinned { "pin" } else { "unpin" };
        let path = format!("posts/{}/{action}", path_segment(post_id));
        self.send_request(&|client| {
            Ok(client
                .authorized_json(client.http.post(client.endpoint(&path)?))?
                .json(&serde_json::json!({})))
        })
        .await?;
        Ok(())
    }
    pub async fn add_reaction(
        &self,
        post_id: &str,
        emoji_name: &str,
    ) -> Result<Reaction, ApiError> {
        let user_id = self.current_user_id()?.to_owned();
        self.post_json(
            "reactions",
            &serde_json::json!({
                "user_id": user_id,
                "post_id": post_id,
                "emoji_name": emoji_name,
            }),
        )
        .await
    }
    pub async fn remove_reaction(&self, post_id: &str, emoji_name: &str) -> Result<(), ApiError> {
        let user_id = self.current_user_id()?.to_owned();
        let path = format!(
            "users/{}/posts/{}/reactions/{}",
            path_segment(&user_id),
            path_segment(post_id),
            path_segment(emoji_name)
        );
        self.send_request(&|client| {
            client.authorized_json(client.http.delete(client.endpoint(&path)?))
        })
        .await?;
        Ok(())
    }
    async fn post_thread_list(
        &self,
        root_id: &str,
        query: &[(&'static str, String)],
    ) -> Result<PostList, ApiError> {
        let query = query_refs(query);
        self.get_json(&format!("posts/{}/thread", path_segment(root_id)), &query)
            .await
    }
    pub async fn thread_posts(&self, post_id: &str) -> Result<ThreadPage, ApiError> {
        let query = thread_query(PAGE_SIZE + 2);
        let posts = self.post_thread_list(post_id, &query).await?;
        let posts = self.hydrate_posts(posts.ordered_posts()).await?;
        Ok(thread_page(posts, post_id))
    }
    pub async fn latest_thread_reply(&self, root_id: &str) -> Result<Option<Post>, ApiError> {
        let query = thread_query(2);
        let posts = self.post_thread_list(root_id, &query).await?;
        Ok(posts
            .ordered_posts()
            .into_iter()
            .filter(|post| post.root_id == root_id)
            .max_by_key(|post| post.create_at))
    }
    pub async fn older_thread_posts(
        &self,
        root_id: &str,
        before: &str,
        before_create_at: i64,
    ) -> Result<ThreadPage, ApiError> {
        let query = older_thread_query(before, before_create_at);
        let posts = self.post_thread_list(root_id, &query).await?;
        let posts = self.hydrate_posts(posts.ordered_posts()).await?;
        Ok(thread_page(posts, root_id))
    }
    pub async fn older_posts(&self, channel_id: &str, before: &str) -> Result<Vec<Post>, ApiError> {
        self.channel_posts_around(channel_id, "before", before)
            .await
    }
    pub async fn post_file_infos(&self, post_id: &str) -> Result<Vec<FileAttachment>, ApiError> {
        self.get_json(&format!("posts/{}/files/info", path_segment(post_id)), &[])
            .await
    }
    pub(super) async fn prepare_posts<'a>(
        &self,
        posts: impl IntoIterator<Item = &'a mut Post>,
    ) -> Result<(), ApiError> {
        let mut posts = posts.into_iter().collect::<Vec<_>>();
        for post in &mut posts {
            clamp_post_message(&mut post.message);
            post.props.clamp();
            post.clamp_metadata();
        }
        let user_ids = posts
            .iter()
            .filter(|post| !post.user_id.is_empty())
            .map(|post| post.user_id.to_string())
            .collect::<HashSet<_>>();

        if let Err(error) = self.resolve_message_authors(&user_ids).await
            && error.is_unauthorized()
        {
            return Err(error);
        }
        let names = lock_unpoisoned(&self.user_names);
        for post in posts {
            post.username = names
                .message
                .get(post.user_id.as_ref())
                .map(|(name, _)| name.clone())
                .or_else(|| trimmed_name(&post.username))
                .unwrap_or_else(|| SharedString::from(crate::mattermost::UNKNOWN_USER));
        }
        Ok(())
    }

    async fn hydrate_posts(&self, mut posts: Vec<Post>) -> Result<Vec<Post>, ApiError> {
        self.hydrate_posts_in_order(&mut posts).await?;

        posts.reverse();
        Ok(posts)
    }
    pub(super) async fn hydrate_posts_in_order(&self, posts: &mut [Post]) -> Result<(), ApiError> {
        self.prepare_posts(posts.iter_mut()).await?;
        self.hydrate_attachments(posts).await
    }
    async fn hydrate_attachments(&self, posts: &mut [Post]) -> Result<(), ApiError> {
        self.hydrate_missing_files(
            posts,
            |post| post,
            |post, files| {
                post.metadata.files = files;
            },
        )
        .await?;
        for post in posts {
            post.clamp_metadata();
        }
        Ok(())
    }
    pub(super) async fn hydrate_thread_attachments(
        &self,
        threads: &mut [UserThread],
    ) -> Result<(), ApiError> {
        self.hydrate_missing_files(
            threads,
            |thread| &thread.post,
            |thread, files| {
                thread.post.metadata.files = files;
            },
        )
        .await?;
        for thread in threads {
            thread.post.clamp_metadata();
        }
        Ok(())
    }
    async fn hydrate_missing_files<T>(
        &self,
        items: &mut [T],
        post: impl Fn(&T) -> &Post,
        mut apply: impl FnMut(&mut T, Vec<FileAttachment>),
    ) -> Result<(), ApiError> {
        let missing = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let post = post(item);
                (post.metadata.files.is_empty() && !post.file_ids.is_empty())
                    .then(|| (index, post.id.to_string()))
            })
            .collect();
        for (index, files) in self.fetch_missing_file_infos(missing).await? {
            apply(&mut items[index], files);
        }
        Ok(())
    }
    async fn fetch_missing_file_infos(
        &self,
        missing: Vec<(usize, String)>,
    ) -> Result<Vec<(usize, Vec<FileAttachment>)>, ApiError> {
        use futures_util::stream::{self, StreamExt};

        if missing.is_empty() {
            return Ok(Vec::new());
        }
        let results = stream::iter(missing)
            .map(|(index, post_id)| async move { (index, self.post_file_infos(&post_id).await) })
            .buffer_unordered(4)
            .collect::<Vec<_>>()
            .await;
        let mut fetched = Vec::new();
        for (index, result) in results {
            match result {
                Ok(files) => fetched.push((index, files)),
                Err(error) if error.is_unauthorized() => return Err(error),
                Err(_) => {}
            }
        }
        Ok(fetched)
    }
    pub async fn hydrate_post(&self, mut post: Post) -> Result<Post, ApiError> {
        self.prepare_posts(std::iter::once(&mut post)).await?;
        let mut posts = [post];
        self.hydrate_attachments(&mut posts).await?;
        Ok(posts.into_iter().next().expect("one post"))
    }
    pub async fn create_post_with_files(
        &self,
        channel_id: &str,
        message: &str,
        file_ids: &[String],
    ) -> Result<Post, ApiError> {
        self.create_post_with_root(channel_id, message, None, file_ids)
            .await
    }
    pub async fn reply_to_post_with_files(
        &self,
        channel_id: &str,
        root_id: &str,
        message: &str,
        file_ids: &[String],
    ) -> Result<Post, ApiError> {
        self.create_post_with_root(channel_id, message, Some(root_id), file_ids)
            .await
    }
    pub async fn upload_files(
        &self,
        channel_id: &str,
        paths: &[std::path::PathBuf],
    ) -> Result<Vec<String>, ApiError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut form = reqwest::multipart::Form::new().text("channel_id", channel_id.to_owned());
        for path in paths {
            let metadata = tokio::fs::metadata(path)
                .await
                .map_err(|error| ApiError::LocalIo(error.to_string()))?;
            if !metadata.is_file() {
                return Err(ApiError::LocalIo("selected path is not a file".to_owned()));
            }
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("attachment")
                .to_owned();
            let part = reqwest::multipart::Part::stream_with_length(
                reqwest::Body::wrap_stream(file_stream(path.clone())),
                metadata.len(),
            )
            .file_name(file_name)
            .mime_str("application/octet-stream")
            .map_err(|error| ApiError::Internal(error.to_string()))?;
            form = form.part("files", part);
        }

        let _permit = self.acquire_transfer_permit().await?;
        let response = self
            .authorized(self.http.post(self.endpoint("files")?))?
            .timeout(self.timeouts.upload_total)
            .multipart(form)
            .send()
            .await?;
        let uploaded: UploadResponse = decode(checked(response).await?).await?;
        upload_file_ids(uploaded, paths.len())
    }
    async fn create_post_with_root(
        &self,
        channel_id: &str,
        message: &str,
        root_id: Option<&str>,
        file_ids: &[String],
    ) -> Result<Post, ApiError> {
        let mut post: Post = self
            .post_json(
                "posts",
                &CreatePost {
                    channel_id,
                    message,
                    root_id,
                    file_ids,
                },
            )
            .await?;
        clamp_post_message(&mut post.message);
        post.props.clamp();
        post.clamp_metadata();
        let username = if !post.username.trim().is_empty() {
            post.username.to_string()
        } else {
            self.username.clone().unwrap_or_default()
        };
        post.username = self
            .message_name_shared(post.user_id.as_ref())
            .unwrap_or_else(|| SharedString::from(username));
        let mut posts = [post];
        self.hydrate_attachments(&mut posts).await?;
        Ok(posts.into_iter().next().expect("one post"))
    }
}
