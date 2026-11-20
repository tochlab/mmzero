//! Event pump and task registry.
//!
//! Worker tasks report back through an [`EventSender`]; the UI thread drains
//! those events once per frame in [`App::drain_events`] and turns the returned
//! actions into new tasks. This module also owns the bookkeeping that makes
//! cancellation and operation counters agree with each other.

use std::collections::HashMap;
use std::future::Future;
use std::sync::mpsc;
use std::time::Duration;

use eframe::egui;
use tokio::task::AbortHandle;

use crate::mattermost::Post;
use crate::state::{Action, OperationKind, UiEvent};
use crate::ui;

use super::{App, chat};

/// Sends a [`UiEvent`] to the UI thread.
///
/// Events carry the login generation they belong to, so a response that arrives
/// after the session ended (logout, expiry, a new login) can be discarded
/// instead of leaking into the next session.
#[derive(Clone)]
pub(super) struct EventSender {
    pub(super) tx: mpsc::Sender<(u64, UiEvent)>,
    pub(super) ctx: egui::Context,
    pub(super) generation: u64,
}

impl EventSender {
    pub(super) fn send(&self, event: UiEvent) {
        // A closed receiver only means the window is shutting down.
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

/// One slot per kind of in-flight request. Starting a new task of the same kind
/// aborts the previous one, so a slow response can never overwrite fresh data.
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
            | Self::DirectChat => None,
            Self::Mentions => None,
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
            // The previous task will never report completion, so its operation
            // slot has to be released here. Counts are aggregated per kind, so
            // this also correctly releases the slot of a replaced task.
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

    /// Releases operation slots of tasks that have completed on their own.
    /// An aborted task never sends a completion event, which is why completion
    /// is derived from the task handle instead of from a message on the wire.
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
            // Events from a previous login (or a session that expired while the
            // request was in flight) must not affect the new session.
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
            if let UiEvent::DirectChatOpened { request_id, .. } = &event
                && *request_id != self.direct_chat_request_id
            {
                continue;
            }
            if let UiEvent::DirectChatOpened {
                author_name,
                result,
                ..
            } = event
            {
                self.profile_card = None;
                match result {
                    Ok(mut channel) => {
                        let channel_id = channel.id.clone();
                        // The freshly returned channel has no peer label; set it
                        // so the direct-chat header shows the full name at once,
                        // not a fallback until the next navigation refresh.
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
                        self.load_posts(channel_id);
                    }
                    Err(error) if error.is_unauthorized() => {
                        let actions = self.state.expire_session();
                        self.handle_actions(actions);
                    }
                    Err(error) => {
                        self.state
                            .set_error_status(format!("Could not open direct chat: {error}"));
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
                // Remove the sent files from the composer's attachment list.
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
                // Pasted images are our own temporary files; delete them now
                // that they have been uploaded. User-selected files are kept.
                for sent in sent_files {
                    chat::delete_pasted_image(sent);
                }
            }
            // `PostSent(Err(..))` is reported by `AppState::apply_event` via
            // `handle_api_error`, so no extra error status is needed here.
            let actions = self.state.apply_event(event);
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
                // Drop the password editor's undo history, which may hold
                // copies of the secret.
                ui::clear_text_edit_state(
                    &self.events.ctx,
                    egui::Id::unique(ui::LOGIN_PASSWORD_ID),
                );
                self.start_realtime();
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
            Action::RefreshThreads => self.schedule_threads_refresh(),
            Action::LoadMoreThreads => self.refresh_threads(false),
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

/// Login-related events are the only ones that make sense before a session
/// exists; everything else belongs to a server connection and is dropped.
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
