use std::collections::HashMap;
use std::future::Future;
use std::sync::mpsc;
use std::time::Duration;

use eframe::egui;
use tokio::task::AbortHandle;

use crate::mattermost::Post;
use crate::state::{Action, OperationKind, UiEvent};
use crate::ui;

use super::session::RECENT_EMOJI_RETRY_DELAY;
use super::{App, chat};

#[derive(Clone)]
pub(super) struct EventSender {
    pub(super) tx: mpsc::Sender<(u64, UiEvent)>,
    pub(super) ctx: egui::Context,
    pub(super) generation: u64,
}

impl EventSender {
    pub(super) fn send(&self, event: UiEvent) {
        let _ = self.tx.send((self.generation, event));
        self.ctx.request_repaint();
    }

    pub(super) fn at_generation(&self, generation: u64) -> Self {
        Self {
            tx: self.tx.clone(),
            ctx: self.ctx.clone(),
            generation,
        }
    }

    pub(super) fn request_repaint_after(&self, delay: Duration) {
        self.ctx.request_repaint_after(delay);
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum TaskKind {
    Login,
    Channels,
    Posts,
    OlderPosts,
    Thread,
    SendPost,
    Threads,
    TrayThreads,
    RefreshPosts,
    Unread,
    Navigation,
    Mentions,
    DirectChat,
    CreateChannel,
    UserDirectory,
    Pinned,
    JumpPost,
    CustomEmoji,
    RecentEmojiLoad,
    RecentEmojiSave,
}

impl TaskKind {
    fn operation(self) -> Option<OperationKind> {
        match self {
            Self::Login => Some(OperationKind::Login),
            Self::Channels => Some(OperationKind::Channels),
            Self::Posts => Some(OperationKind::Posts),
            Self::OlderPosts => Some(OperationKind::OlderPosts),
            Self::Thread => Some(OperationKind::Thread),
            Self::SendPost => Some(OperationKind::SendPost),
            Self::Threads
            | Self::TrayThreads
            | Self::RefreshPosts
            | Self::Unread
            | Self::Navigation
            | Self::DirectChat
            | Self::CreateChannel
            | Self::UserDirectory
            | Self::Pinned
            | Self::JumpPost => None,
            Self::Mentions => None,
            Self::CustomEmoji => None,
            Self::RecentEmojiLoad => None,
            Self::RecentEmojiSave => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Tasks {
    handles: HashMap<TaskKind, AbortHandle>,
}

impl Tasks {
    pub(super) fn abort(&mut self, kind: TaskKind) -> bool {
        if let Some(handle) = self.handles.remove(&kind) {
            handle.abort();
            true
        } else {
            false
        }
    }

    pub(super) fn abort_all(&mut self) {
        for (_, handle) in self.handles.drain() {
            handle.abort();
        }
    }
}

impl App {
    pub(super) fn spawn_task<F>(&mut self, kind: TaskKind, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let handle = self.runtime.spawn(future);
        if let Some(previous) = self.tasks.handles.insert(kind, handle.abort_handle()) {
            previous.abort();

            if let Some(operation) = kind.operation() {
                self.state.finish_operation(operation);
            }
        }
    }

    pub(super) fn cancel_task(&mut self, kind: TaskKind) {
        if self.tasks.abort(kind)
            && let Some(operation) = kind.operation()
        {
            self.state.finish_operation(operation);
        }
    }

    pub(super) fn settle_tasks(&mut self) {
        let finished = self
            .tasks
            .handles
            .iter()
            .filter(|(_, handle)| handle.is_finished())
            .map(|(kind, _)| *kind)
            .collect::<Vec<_>>();
        for kind in finished {
            self.tasks.handles.remove(&kind);
            if let Some(operation) = kind.operation() {
                self.state.finish_operation(operation);
            }
        }
    }

    pub(super) fn drain_events(&mut self) {
        while let Ok((generation, event)) = self.rx.try_recv() {
            if generation != self.state.login_generation {
                continue;
            }
            if self.state.api.is_none() && !retains_without_session(&event) {
                continue;
            }
            if let UiEvent::UserProfileLoaded { user_id, result } = event {
                match result {
                    Ok(profile) => self.profiles.complete(&user_id, profile),
                    Err(error) if error.is_unauthorized() => {
                        let actions = self.state.expire_session();
                        self.handle_actions(actions);
                    }
                    Err(_) => self.profiles.fail(&user_id),
                }
                continue;
            }
            if let UiEvent::ChannelCreated {
                request_id,
                team_id,
                result,
            } = event
            {
                self.handle_channel_created(request_id, team_id, result);
                continue;
            }
            if let UiEvent::UserDirectoryLoaded {
                request_id,
                term,
                result,
            } = event
            {
                self.handle_user_directory_loaded(request_id, term, result);
                continue;
            }
            if let UiEvent::DirectChatOpened { request_id, .. } = &event
                && *request_id != self.direct_chat_request_id
            {
                continue;
            }
            if let UiEvent::DirectChatOpened {
                request_id,
                author_name,
                result,
            } = event
            {
                let waiting = self.is_waiting_for_direct_chat(request_id);
                self.profile_card = None;
                match result {
                    Ok(mut channel) => {
                        let channel_id = channel.id.clone();

                        channel.peer_name = Some(author_name.clone());
                        if !self
                            .state
                            .direct_channels
                            .iter()
                            .any(|existing| existing.id == channel_id)
                        {
                            self.state.direct_channels.push(channel);
                            self.state.rebuild_labels_and_sort();
                        } else if let Some(existing) = self
                            .state
                            .direct_channels
                            .iter_mut()
                            .find(|existing| existing.id == channel_id)
                        {
                            existing.peer_name = Some(author_name.clone());
                            self.state.rebuild_labels_and_sort();
                        }
                        self.state.close_thread();
                        self.state
                            .set_status(format!("Opened direct chat with {author_name}"));
                        self.focus_composer = true;
                        if waiting {
                            self.complete_direct_chat();
                        }
                        self.load_posts(channel_id);
                    }
                    Err(error) if error.is_unauthorized() => {
                        let actions = self.state.expire_session();
                        self.handle_actions(actions);
                    }
                    Err(error) => {
                        let message = format!("Could not open direct chat: {error}");
                        if waiting {
                            self.fail_direct_chat(request_id, message);
                        } else {
                            self.state.set_error_status(message);
                        }
                    }
                }
                continue;
            }
            if let UiEvent::MentionUsersLoaded { generation, result } = event {
                if generation != self.mention_generation || !self.mention_loading {
                    continue;
                }
                self.mention_loading = false;
                match result {
                    Ok(users) => {
                        self.mention_users = Some(users);
                    }
                    Err(error) => {
                        if error.is_unauthorized() {
                            let actions = self.state.expire_session();
                            self.handle_actions(actions);
                        } else {
                            self.mention_error = Some("Could not load chat members".to_owned());
                            self.mention_error_at = Some(std::time::Instant::now());
                        }
                    }
                }
                continue;
            }
            let event = match event {
                UiEvent::ImageLoaded { key, result } => {
                    self.complete_image(key, result);
                    continue;
                }
                UiEvent::FileDownloaded {
                    file_id,
                    file_name,
                    result,
                } => {
                    self.complete_download(file_id, file_name, result);
                    continue;
                }
                event => event,
            };
            let reset_composer = match &event {
                UiEvent::PostSent(Ok(post), sent, _, _)
                    if self.state.selected_channel.as_deref() == Some(&post.channel_id)
                        && post.root_id.is_empty()
                        && self.state.draft.trim() == sent.as_str() =>
                {
                    true
                }
                UiEvent::PostSent(Ok(post), sent, _, _)
                    if self.state.selected_channel.as_deref() == Some(&post.channel_id)
                        && self.state.thread.selected_thread.as_deref() == Some(&post.root_id)
                        && !post.root_id.is_empty()
                        && self.state.thread.thread_draft.trim() == sent.as_str() =>
                {
                    true
                }
                _ => false,
            };
            let starting_login = match &event {
                UiEvent::LoggedIn {
                    generation,
                    result: Ok(_),
                } => Some(*generation),
                _ => None,
            };
            let save_credentials = matches!(event, UiEvent::CredentialsAccepted);
            let read_mark = match &event {
                UiEvent::ReadMarkSucceeded {
                    channel_id,
                    create_at,
                    ..
                } => Some((channel_id.clone(), *create_at)),
                _ => None,
            };

            match &event {
                UiEvent::PostsLoaded(Ok((generation, page))) => {
                    if *generation == self.state.data_generation
                        && let Some(channel_id) = self.state.selected_channel.clone()
                    {
                        for post in &page.posts {
                            self.cache_preview(&channel_id, post);
                        }
                    }
                }
                UiEvent::PostsRefreshed(Ok((generation, refresh_generation, page))) => {
                    if *generation == self.state.data_generation
                        && *refresh_generation == self.state.refresh_generation
                        && let Some(channel_id) = self.state.selected_channel.clone()
                    {
                        for post in &page.posts {
                            self.cache_preview(&channel_id, post);
                        }
                    }
                }
                UiEvent::WebSocketPost { post, .. } | UiEvent::PostSent(Ok(post), _, _, _) => {
                    self.cache_preview(&post.channel_id, post);
                }
                UiEvent::PostDeleted {
                    post_id,
                    channel_id,
                } => {
                    self.previews.remove_post(channel_id, post_id);
                }
                _ => {}
            }

            if let UiEvent::FilesSelected {
                composer_key,
                result,
            } = &event
            {
                match result {
                    Ok(paths) => {
                        if !paths.is_empty() {
                            let selected =
                                self.attachments.entry(composer_key.clone()).or_default();
                            let (added, skipped) = chat::merge_attachments(selected, paths);
                            if skipped > 0 {
                                self.state.set_status(format!(
                                    "Attached {added} file(s); {skipped} skipped \
                                     (only files are accepted, at most {} per message)",
                                    chat::MAX_ATTACHMENTS
                                ));
                            }
                        }
                    }
                    Err(error) => self.state.set_error_status(error.clone()),
                }
            }
            if let UiEvent::AttachmentPickerClosed { composer_key } = &event
                && self.attachments.get(composer_key).is_none_or(Vec::is_empty)
            {
                self.state
                    .set_status("File picker closed without selecting files");
            }
            if let UiEvent::PostSent(Ok(_), _, composer_key, sent_files) = &event {
                if let Some(selected) = self.attachments.get_mut(composer_key) {
                    for sent in sent_files {
                        if let Some(index) = selected.iter().position(|path| path == sent) {
                            selected.remove(index);
                        }
                    }
                    if selected.is_empty() {
                        self.attachments.remove(composer_key);
                    }
                }

                for sent in sent_files {
                    chat::delete_pasted_image(sent);
                }
            }

            let custom_emoji_changed = matches!(
                &event,
                UiEvent::CustomEmojiLoaded { .. } | UiEvent::CustomEmojiAdded(_)
            );
            let recent_emoji_used = if let UiEvent::ReactionToggled {
                emoji_name,
                added: true,
                result: Ok(()),
                ..
            } = &event
            {
                Some(emoji_name.clone())
            } else {
                None
            };
            let actions = self.state.apply_event(event);
            if custom_emoji_changed {
                self.heights.clear();
            }
            if let Some(emoji_name) = recent_emoji_used {
                self.state.recent_emoji.increment(&emoji_name);
                self.schedule_recent_emoji_save();
            }
            if self.state.recent_emoji.dirty && self.recent_emoji_save_due.is_none() {
                self.schedule_recent_emoji_save_in(RECENT_EMOJI_RETRY_DELAY);
            }
            if reset_composer {
                ui::reset_composer_panel_height(&self.events.ctx);
            }

            let known_channels = self
                .state
                .channels
                .iter()
                .chain(self.state.direct_channels.iter())
                .map(|channel| channel.id.as_str())
                .collect::<std::collections::HashSet<_>>();
            self.previews
                .retain_channels(known_channels.iter().copied());

            if let Some((channel_id, create_at)) = read_mark {
                let marker = self.read_markers.entry(channel_id).or_insert(create_at);
                *marker = (*marker).max(create_at);
            }
            if save_credentials {
                self.persist_settings();
            }
            if let Some(generation) = starting_login
                && generation == self.state.login_generation
            {
                ui::clear_text_edit_state(
                    &self.events.ctx,
                    egui::Id::unique(ui::LOGIN_PASSWORD_ID),
                );
                self.start_realtime();
                self.emoji_loader.set_api(self.state.api.clone());
            }
            self.refresh_read_markers();
            self.handle_actions(actions);
        }
    }

    fn cache_preview(&mut self, channel_id: &str, post: &Post) {
        self.previews.record(channel_id, post);
    }

    fn refresh_read_markers(&mut self) {
        for (channel_id, unread) in &self.state.unread.unread {
            if unread.last_viewed_at <= 0 {
                continue;
            }
            let marker = self
                .read_markers
                .entry(channel_id.clone())
                .or_insert(unread.last_viewed_at);
            *marker = (*marker).max(unread.last_viewed_at);
        }
    }

    fn handle_actions(&mut self, actions: Vec<Action>) {
        for action in actions {
            self.handle_action(action);
        }
    }

    pub(super) fn handle_action(&mut self, action: Action) {
        match action {
            Action::LoadChannels(team_id) => self.load_channels(team_id),
            Action::LoadPosts(channel_id) => self.load_posts(channel_id),
            Action::LoadThread(root_id) => self.load_thread(root_id),
            Action::LoadOlderPosts => self.load_older_posts(),
            Action::LoadOlderThread => self.load_older_thread(),
            Action::RefreshPosts(channel_id) => self.refresh_posts(channel_id),
            Action::RefreshUnread => self.refresh_unread(),
            Action::RefreshTrayThreads => self.refresh_tray_threads(),
            Action::RefreshNavigation => self.refresh_navigation(),
            Action::LoadCustomEmoji => self.load_custom_emoji(),
            Action::LoadRecentEmoji => self.load_recent_emoji(),
            Action::MarkChannelRead {
                channel_id,
                previous_channel_id,
                post_id,
                create_at,
            } => self.mark_channel_read(channel_id, previous_channel_id, post_id, create_at),
            Action::SendPost {
                channel_id,
                root_id,
                message,
                composer_key,
                files,
            } => self.send_post(channel_id, root_id, message, composer_key, files),
            Action::CreateChannel {
                request_id,
                team_id,
                name,
                display_name,
                channel_type,
            } => self.create_channel(request_id, team_id, name, display_name, channel_type),
            Action::LoadUserDirectory {
                team_id,
                term,
                request_id,
            } => self.load_user_directory(team_id, term, request_id),
            Action::RefreshThreads => self.schedule_threads_refresh(),
            Action::LoadMoreThreads => self.refresh_threads(false),
            Action::SetChannelMuted { channel_id, muted } => {
                self.set_channel_muted(channel_id, muted)
            }
            Action::TogglePinned { channel_id } => self.toggle_pinned(channel_id),
            Action::LoadPinned { channel_id } => self.load_pinned(channel_id),
            Action::JumpToPost {
                channel_id,
                post_id,
            } => self.jump_to_post(channel_id, post_id),
            Action::SetPostPinned {
                channel_id,
                post_id,
                pinned,
            } => self.set_post_pinned(channel_id, post_id, pinned),
            Action::ToggleReaction {
                post_id,
                emoji_name,
                own,
            } => self.toggle_reaction(post_id, emoji_name, own),
            Action::MarkThreadRead {
                thread_id,
                timestamp,
            } => self.mark_thread_read(thread_id, timestamp),
            Action::ExpireSession => {
                let _ = self.realtime_stop.send(true);
                self.tasks.abort_all();
                self.reset_session_ui();
            }
        }
    }
}

fn retains_without_session(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::LoggedIn { .. } | UiEvent::CredentialsAccepted
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_tagged_with_the_session_generation() {
        let (tx, rx) = mpsc::channel();
        let sender = EventSender {
            tx,
            ctx: egui::Context::default(),
            generation: 7,
        };
        sender.send(UiEvent::ChannelsChanged);
        let (generation, event) = rx.try_recv().unwrap();
        assert_eq!(generation, 7);
        assert!(matches!(event, UiEvent::ChannelsChanged));

        sender.at_generation(8).send(UiEvent::ChannelsChanged);
        assert_eq!(rx.try_recv().unwrap().0, 8);
    }

    #[test]
    fn events_without_a_session_keep_only_login_related_items() {
        assert!(retains_without_session(&UiEvent::CredentialsAccepted));
        assert!(retains_without_session(&UiEvent::LoggedIn {
            generation: 0,
            result: Err(crate::mattermost::ApiError::Unauthorized),
        }));
        assert!(!retains_without_session(&UiEvent::ChannelsChanged));
        assert!(!retains_without_session(&UiEvent::PostDeleted {
            post_id: "post".to_owned(),
            channel_id: "channel".to_owned(),
        }));
    }

    #[test]
    fn task_kinds_map_to_state_operations() {
        assert_eq!(TaskKind::Login.operation(), Some(OperationKind::Login));
        assert_eq!(TaskKind::Thread.operation(), Some(OperationKind::Thread));
        assert_eq!(TaskKind::Unread.operation(), None);
        assert_eq!(TaskKind::RefreshPosts.operation(), None);
    }
}
