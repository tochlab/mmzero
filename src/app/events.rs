use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::task::AbortHandle;

use crate::mattermost::{
    ApiError, Channel, CustomStatus, MentionUser, OwnStatus, Post, Reaction, UserProfile,
};
use crate::state::{Action, OperationKind, UiEvent};
use crate::status::StatusChoice;
use crate::ui;

use super::session::RECENT_EMOJI_RETRY_DELAY;
use super::{App, MAX_EVENTS_PER_FRAME, SessionEnd};

pub(super) enum AppEvent {
    CredentialsAccepted,
    UntrustedCertificate(crate::certificates::UntrustedCertificate),
    MentionUsersLoaded {
        generation: u64,
        result: Result<Vec<MentionUser>, ApiError>,
    },
    UserProfileLoaded {
        user_id: String,
        result: Result<Box<UserProfile>, ApiError>,
    },
    ThreadRootLoaded {
        generation: u64,
        root_id: String,
        result: Result<Post, ApiError>,
    },
    DirectChatOpened {
        request_id: u64,
        author_name: String,
        result: Result<Channel, ApiError>,
    },
    ChannelCreated {
        request_id: u64,
        team_id: String,
        result: Result<Channel, ApiError>,
    },
    UserDirectoryLoaded {
        request_id: u64,
        term: String,
        result: Result<Vec<MentionUser>, ApiError>,
    },
    ImageLoaded {
        key: crate::images::ImageKey,
        result: Result<crate::images::DecodedImage, ApiError>,
    },
    ImageCopied {
        file_name: String,
        result: Result<crate::images::DecodedImage, ApiError>,
    },
    FileDownloaded {
        file_id: String,
        file_name: String,
        result: Result<std::path::PathBuf, crate::download::DownloadError>,
    },
    PostEditFinished {
        request_id: u64,
        post_id: String,
        result: Result<Post, ApiError>,
    },
    PostDeleteFinished {
        request_id: u64,
        post_id: String,
        channel_id: String,
        root_id: Option<String>,
        result: Result<(), ApiError>,
    },
    PermalinkResolved {
        request_id: u64,
        target: crate::mattermost::MessagePermalink,
        result: Result<Post, ApiError>,
    },
    JumpToReply {
        data_generation: u64,
        jump_generation: u64,
        channel_id: String,
        root_id: String,
        reply_id: String,
    },
    UnreadWindowLoaded {
        request_id: u64,
        channel_id: String,
        result: Result<Vec<Post>, ApiError>,
    },
    OwnStatusLoaded {
        request_id: u64,
        result: Result<OwnStatus, ApiError>,
    },
    PresenceUpdated {
        request_id: u64,
        choice: StatusChoice,
        result: Result<(crate::mattermost::PresenceStatus, i64), ApiError>,
    },
    CustomStatusUpdated {
        request_id: u64,
        custom_status: Option<CustomStatus>,
        result: Result<(), ApiError>,
    },
    MembersAdded {
        request_id: u64,
        channel_id: String,
        users: Vec<MentionUser>,
        result: Result<(), ApiError>,
    },
}

pub(super) enum IncomingEvent {
    Domain(UiEvent),
    App(AppEvent),
}

pub(super) const POST_VIEW_HISTORY_TASK_KINDS: [TaskKind; 7] = [
    TaskKind::Posts,
    TaskKind::OlderPosts,
    TaskKind::Thread,
    TaskKind::ThreadRoot,
    TaskKind::JumpPost,
    TaskKind::RefreshPosts,
    TaskKind::UnreadWindow,
];

pub(super) const POST_VIEW_TASK_KINDS: [TaskKind; 8] = [
    TaskKind::Posts,
    TaskKind::OlderPosts,
    TaskKind::Thread,
    TaskKind::ThreadRoot,
    TaskKind::JumpPost,
    TaskKind::RefreshPosts,
    TaskKind::UnreadWindow,
    TaskKind::Permalink,
];

pub(super) const POST_VIEW_SIDE_PANEL_TASK_KINDS: [TaskKind; 2] =
    [TaskKind::Pinned, TaskKind::Members];

pub(super) const JUMP_POST_TASK_KINDS: [TaskKind; 4] = [
    TaskKind::JumpPost,
    TaskKind::Posts,
    TaskKind::OlderPosts,
    TaskKind::RefreshPosts,
];

#[derive(Clone)]
pub(super) struct EventSender {
    pub(super) tx: tokio::sync::mpsc::Sender<(u64, IncomingEvent)>,
    pub(super) ctx: egui::Context,
    pub(super) generation: u64,
    pub(super) overflow: Arc<AtomicBool>,
}

impl EventSender {
    pub(super) fn send(&self, event: UiEvent) {
        self.send_event(IncomingEvent::Domain(event));
    }

    pub(super) fn send_app(&self, event: AppEvent) {
        self.send_event(IncomingEvent::App(event));
    }

    fn send_event(&self, event: IncomingEvent) {
        if self.tx.try_send((self.generation, event)).is_err() {
            self.overflow.store(true, Ordering::Relaxed);
        }
        self.ctx.request_repaint();
    }

    pub(super) fn at_generation(&self, generation: u64) -> Self {
        Self {
            tx: self.tx.clone(),
            ctx: self.ctx.clone(),
            generation,
            overflow: self.overflow.clone(),
        }
    }

    pub(super) fn request_repaint_after(&self, delay: Duration) {
        self.ctx.request_repaint_after(delay);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TaskScope {
    Session,
    Team,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum TaskKind {
    Login,
    Channels,
    Posts,
    OlderPosts,
    Thread,
    ThreadRoot,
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
    Members,
    AddMembers,
    JumpPost,
    Permalink,
    UnreadWindow,
    CustomEmoji,
    CustomEmojiLookup,
    CopyImage,
    RecentEmojiLoad,
    RecentEmojiSave,
    Profile,
    Presence,
    CustomStatuses,
    ReactorNames,
    OwnStatusLoad,
    OwnStatusUpdate,
    Mute,
    LeaveChannel,
    Pin,
    Reaction,
    ThreadRead,
    ChannelRead,
    EditPost,
    DeletePost,
    Logout,
    ThreadFollow,
    Favorites,
    FavoriteToggle,
    Realtime,
}

impl TaskKind {
    fn scope(self) -> TaskScope {
        match self {
            Self::Channels
            | Self::Posts
            | Self::OlderPosts
            | Self::Thread
            | Self::ThreadRoot
            | Self::Threads
            | Self::TrayThreads
            | Self::RefreshPosts
            | Self::Unread
            | Self::Navigation
            | Self::Mentions
            | Self::DirectChat
            | Self::CreateChannel
            | Self::UserDirectory
            | Self::Pinned
            | Self::Members
            | Self::AddMembers
            | Self::JumpPost
            | Self::UnreadWindow
            | Self::Mute
            | Self::LeaveChannel
            | Self::Pin
            | Self::ThreadRead
            | Self::ChannelRead
            | Self::ThreadFollow
            | Self::Favorites
            | Self::FavoriteToggle => TaskScope::Team,

            Self::Login
            | Self::SendPost
            | Self::Permalink
            | Self::CustomEmoji
            | Self::CustomEmojiLookup
            | Self::CopyImage
            | Self::RecentEmojiLoad
            | Self::RecentEmojiSave
            | Self::Profile
            | Self::Presence
            | Self::CustomStatuses
            | Self::ReactorNames
            | Self::OwnStatusLoad
            | Self::OwnStatusUpdate
            | Self::Reaction
            | Self::EditPost
            | Self::DeletePost
            | Self::Logout
            | Self::Realtime => TaskScope::Session,
        }
    }

    fn operation(self) -> Option<OperationKind> {
        match self {
            Self::Login => Some(OperationKind::Login),
            Self::Channels => Some(OperationKind::Channels),
            Self::Posts => Some(OperationKind::Posts),
            Self::OlderPosts => Some(OperationKind::OlderPosts),
            Self::Thread => Some(OperationKind::Thread),
            Self::SendPost => Some(OperationKind::SendPost),
            _ => None,
        }
    }
}

struct TaskEntry {
    kind: TaskKind,
    handle: AbortHandle,
}

#[derive(Default)]
pub(super) struct Tasks {
    next_id: u64,
    entries: HashMap<u64, TaskEntry>,
}

impl Tasks {
    fn insert(&mut self, kind: TaskKind, handle: AbortHandle) {
        self.next_id = self.next_id.wrapping_add(1);
        self.entries
            .insert(self.next_id, TaskEntry { kind, handle });
    }

    fn take_kind(&mut self, kind: TaskKind) -> Vec<AbortHandle> {
        let ids = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.kind == kind)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        ids.into_iter()
            .filter_map(|id| self.entries.remove(&id))
            .map(|entry| entry.handle)
            .collect()
    }

    fn take_scope(&mut self, scope: TaskScope) -> Vec<(TaskKind, AbortHandle)> {
        let ids = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.kind.scope() == scope)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        ids.into_iter()
            .filter_map(|id| self.entries.remove(&id))
            .map(|entry| (entry.kind, entry.handle))
            .collect()
    }

    fn take_finished(&mut self) -> Vec<TaskKind> {
        let finished = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.handle.is_finished())
            .map(|(id, entry)| (*id, entry.kind))
            .collect::<Vec<_>>();
        finished
            .into_iter()
            .map(|(id, kind)| {
                self.entries.remove(&id);
                kind
            })
            .collect()
    }

    pub(super) fn abort_all(&mut self) {
        for (_, entry) in self.entries.drain() {
            entry.handle.abort();
        }
    }
}

impl App {
    pub(super) fn spawn_task<F>(&mut self, kind: TaskKind, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let previous = self.tasks.take_kind(kind);
        self.finish_aborted_tasks(kind, previous);
        let handle = self.runtime.spawn(future);
        self.tasks.insert(kind, handle.abort_handle());
    }

    pub(super) fn spawn_tracked_task<F>(&mut self, kind: TaskKind, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let handle = self.runtime.spawn(future);
        self.tasks.insert(kind, handle.abort_handle());
    }

    fn finish_aborted_tasks(&mut self, kind: TaskKind, handles: Vec<AbortHandle>) {
        if let Some(operation) = kind.operation() {
            for handle in handles {
                handle.abort();
                self.state.finish_operation(operation);
            }
        } else {
            for handle in handles {
                handle.abort();
            }
        }
    }

    pub(super) fn cancel_task(&mut self, kind: TaskKind) {
        let handles = self.tasks.take_kind(kind);
        self.finish_aborted_tasks(kind, handles);
    }

    pub(super) fn cancel_team_tasks(&mut self) {
        for (kind, handle) in self.tasks.take_scope(TaskScope::Team) {
            handle.abort();
            if let Some(operation) = kind.operation() {
                self.state.finish_operation(operation);
            }
        }
    }

    pub(super) fn settle_tasks(&mut self) {
        for kind in self.tasks.take_finished() {
            if let Some(operation) = kind.operation() {
                self.state.finish_operation(operation);
            }
        }
    }

    fn recover_from_dropped_events(&mut self) {
        if !self.events_overflow.swap(false, Ordering::Relaxed) {
            return;
        }
        if self.state.api.is_none() {
            self.state.clear_pending_requests();
            return;
        }
        self.recover_edit_after_event_overflow();
        self.recover_delete_after_event_overflow();
        self.recover_create_chat_after_event_overflow();
        self.recover_add_members_after_event_overflow();
        if let Some(pending) = self.pending_send.take() {
            self.cancel_task(TaskKind::SendPost);
            if let Some(selected) = self.attachments.get_mut(&pending.composer_key) {
                for sent in &pending.files {
                    if let Some(index) = selected.iter().position(|path| path == sent) {
                        selected.remove(index);
                    }
                }
                if selected.is_empty() {
                    self.attachments.remove(&pending.composer_key);
                }
            }
            for sent in &pending.files {
                crate::attachments::delete_pasted_image(sent);
            }
            ui::reset_composer_panel_height(&self.events.ctx);
        }
        for (_, handle) in self.downloads_in_flight.drain() {
            handle.abort();
        }
        self.images.abandon_pending();
        self.cancel_task(TaskKind::Profile);
        self.profiles.abandon_loading();
        if let Some(card) = self.overlays.profile_card.as_ref() {
            let user_id = card.user_id.clone();
            self.load_user_profile(user_id);
        }
        self.cancel_task(TaskKind::Mentions);
        self.mention_loading = false;
        self.mention_error = self
            .mention_users
            .is_none()
            .then(|| "Could not load chat members".to_owned());
        self.mention_error_at = None;
        self.requests.mention = self.requests.mention.wrapping_add(1);
        self.cancel_task(TaskKind::RecentEmojiSave);
        if self.recent_emoji_save_snapshot.take().is_some() {
            self.recent_emoji_save_due = None;
            self.state.recent_emoji.dirty = true;
            self.schedule_recent_emoji_save_in(RECENT_EMOJI_RETRY_DELAY);
        }
        self.state.clear_pending_requests();
        self.clear_pinned_pending_across_tabs();
        self.pending_permalink = None;
        self.pending_thread_focus = None;
        self.state.set_error_status(
            "Some realtime updates could not be delivered; reloading the current view",
        );
        let mut actions = vec![
            Action::RefreshNavigation,
            Action::RefreshUnread,
            Action::RefreshThreads,
            Action::LoadFavorites,
            Action::LoadCustomEmoji,
            Action::LoadRecentEmoji,
            Action::LoadOwnStatus,
        ];
        if self.state.posts.latest_loaded
            && let Some(channel_id) = self.state.selected_channel.clone()
        {
            actions.push(Action::RefreshPosts(channel_id));
        }
        if self.edit_post.is_none()
            && let Some(root_id) = self.state.thread.selected_thread.clone()
        {
            actions.push(Action::LoadThread(root_id));
        }
        if let Some(channel_id) = self.state.pinned.channel_id.clone() {
            actions.push(Action::LoadPinned { channel_id });
        }
        if self.state.members.open
            && let Some(channel_id) = self.state.members.channel_id.clone()
        {
            actions.push(Action::LoadMembers { channel_id });
        }
        self.handle_actions(actions);
    }

    pub(super) fn drain_events(&mut self) {
        let mut processed = 0usize;
        for _ in 0..MAX_EVENTS_PER_FRAME {
            let Ok((generation, event)) = self.rx.try_recv() else {
                break;
            };
            processed += 1;
            if generation != self.state.login_generation {
                continue;
            }
            let event = match event {
                IncomingEvent::App(AppEvent::CredentialsAccepted) => {
                    self.persist_settings();
                    continue;
                }
                IncomingEvent::App(event) => {
                    match event {
                        AppEvent::UntrustedCertificate(certificate) if self.state.api.is_none() => {
                            self.open_untrusted_certificate(certificate);
                        }
                        event if self.state.api.is_some() => self.handle_app_event(event),
                        _ => {}
                    }
                    continue;
                }
                IncomingEvent::Domain(event) => {
                    if self.state.api.is_none() && !matches!(event, UiEvent::LoggedIn { .. }) {
                        continue;
                    }
                    event
                }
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
            let read_mark = match &event {
                UiEvent::ReadMarkSucceeded {
                    channel_id,
                    create_at,
                    ..
                } => Some((channel_id.clone(), *create_at)),
                _ => None,
            };
            let channels_loaded = matches!(
                &event,
                UiEvent::ChannelsLoaded {
                    generation,
                    result: Ok(_),
                } if *generation == self.state.channels_generation
            );
            let channels_failed = matches!(
                &event,
                UiEvent::ChannelsLoaded {
                    generation,
                    result: Err(_),
                } if *generation == self.state.channels_generation
            );
            let navigation_loaded = matches!(
                &event,
                UiEvent::NavigationLoaded {
                    generation,
                    result: Ok(_),
                } if *generation == self.state.navigation_generation
            );
            let thread_page_failed = match &event {
                UiEvent::ThreadLoaded {
                    generation,
                    root_id,
                    result: Err(_),
                }
                | UiEvent::OlderThreadLoaded {
                    generation,
                    root_id,
                    result: Err(_),
                } => {
                    *generation == self.state.thread.thread_generation
                        && self.state.thread.selected_thread.as_deref() == Some(root_id)
                }
                _ => false,
            };

            match &event {
                UiEvent::PostsLoaded {
                    generation,
                    result: Ok(page),
                } if *generation == self.state.data_generation => {
                    if let Some(channel_id) = self.state.selected_channel.clone() {
                        for post in &page.posts {
                            self.cache_preview(&channel_id, post);
                        }
                    }
                }
                UiEvent::PostsRefreshed {
                    data_generation,
                    refresh_generation,
                    result: Ok(page),
                } if *data_generation == self.state.data_generation
                    && *refresh_generation == self.state.refresh_generation =>
                {
                    if let Some(channel_id) = self.state.selected_channel.clone() {
                        for post in &page.posts {
                            self.cache_preview(&channel_id, post);
                        }
                    }
                }
                UiEvent::WebSocketPost { post, .. } | UiEvent::PostSent(Ok(post), _, _, _) => {
                    if !self.state.is_post_deleted(post.id.as_str()) {
                        self.cache_preview(&post.channel_id, post);
                    }
                }
                UiEvent::PostDeleted {
                    post_id,
                    channel_id,
                    ..
                } => {
                    self.previews.remove_post(channel_id, post_id);
                    if self
                        .overlays
                        .delete_post
                        .as_ref()
                        .is_some_and(|delete| delete.post_id() == post_id)
                    {
                        self.cancel_delete_post();
                        self.state.set_status("The message was already deleted");
                    }
                    if self
                        .edit_post
                        .as_ref()
                        .is_some_and(|edit| edit.post_id() == post_id)
                    {
                        self.cancel_edit_post();
                        self.state
                            .set_status("The message was deleted before the edit was saved");
                    }
                }
                _ => {}
            }

            if matches!(&event, UiEvent::PostSent(..)) {
                self.pending_send = None;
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
                    crate::attachments::delete_pasted_image(sent);
                }
            } else if let UiEvent::PostSent(Err(_), _, composer_key, sent_files) = &event
                && !self.attachments.contains_key(composer_key)
            {
                for sent in sent_files {
                    crate::attachments::delete_pasted_image(sent);
                }
            }

            let custom_emoji_changed = match &event {
                UiEvent::CustomEmojiLoaded { generation, result } => {
                    result.is_ok() && *generation == self.state.custom_emoji.load.generation
                }
                UiEvent::CustomEmojiAdded(_) => true,
                UiEvent::CustomEmojiLookupFinished {
                    result: Ok(Some(_)),
                    ..
                } => true,
                _ => false,
            };
            let recent_emoji_save_result = match &event {
                UiEvent::RecentEmojiSaved { result } => Some(result.is_ok()),
                _ => None,
            };
            let recent_emoji_used = match &event {
                UiEvent::ReactionToggled {
                    post_id,
                    emoji_name,
                    added: true,
                    result: Ok(()),
                } if self.state.is_reaction_pending(post_id, emoji_name) => {
                    Some(emoji_name.clone())
                }
                _ => None,
            };
            let presence_retry = matches!(
                &event,
                UiEvent::UserStatusesLoaded { result: Err(error), .. }
                    if !error.is_unauthorized()
            );
            let custom_status_retry = matches!(
                &event,
                UiEvent::UserCustomStatusesLoaded { result: Err(error), .. }
                    if !error.is_unauthorized()
            );
            let leave_success = match &event {
                UiEvent::ChannelLeft {
                    channel_id,
                    result: Ok(()),
                } if self.state.is_channel_leave_pending(channel_id) => Some((
                    channel_id.clone(),
                    self.state.selected_channel.as_deref() == Some(channel_id.as_str()),
                    self.state.thread.thread_channel_id.as_deref() == Some(channel_id.as_str()),
                )),
                _ => None,
            };
            let deleted_post = match &event {
                UiEvent::PostDeleted {
                    post_id, root_id, ..
                } => Some((post_id.clone(), root_id.clone())),
                _ => None,
            };
            let edited_post = match &event {
                UiEvent::WebSocketPost { post, edited: true } => Some(post.clone()),
                _ => None,
            };
            let reaction_change = match &event {
                UiEvent::ReactionChanged { reaction, added } => Some((reaction.clone(), *added)),
                UiEvent::ReactionToggled {
                    post_id,
                    emoji_name,
                    added,
                    result: Err(_),
                } if self.state.is_reaction_pending(post_id, emoji_name) => {
                    let user_id = self.state.current_user_id().unwrap_or_default().to_owned();
                    Some((
                        Reaction {
                            user_id: user_id.into(),
                            post_id: post_id.clone().into(),
                            emoji_name: emoji_name.clone(),
                            create_at: 0,
                        },
                        !*added,
                    ))
                }
                _ => None,
            };
            let pin_update = match &event {
                UiEvent::PostPinUpdated {
                    post_id,
                    pinned,
                    result,
                    ..
                } => Some((
                    post_id.clone(),
                    *pinned,
                    result.is_ok(),
                    result
                        .as_ref()
                        .err()
                        .map(|error| (error.is_unauthorized(), error.to_string())),
                )),
                _ => None,
            };
            let pin_pending_active = pin_update
                .as_ref()
                .is_some_and(|(post_id, ..)| self.state.pinned.pending.contains(post_id));
            let pin_pending_tabs = pin_update
                .as_ref()
                .is_some_and(|(post_id, ..)| self.tab_has_pending_pin(post_id));
            let sent_post = match &event {
                UiEvent::PostSent(Ok(post), sent, ..) => Some((post.clone(), sent.clone())),
                _ => None,
            };
            let actions = self.state.apply_event(event);
            if let Some((channel_id, was_selected, had_open_thread)) = leave_success {
                if self.settings.tabs_mode {
                    self.tabs_on_channel_left(&channel_id);
                    self.after_channel_left(&channel_id, false, false);
                } else {
                    if !self.tabs.is_empty() {
                        self.tabs_on_channel_left(&channel_id);
                    }
                    self.after_channel_left(&channel_id, was_selected, had_open_thread);
                }
            }
            if let Some(post) = edited_post
                && !self.tabs.is_empty()
            {
                self.handle_post_edit_across_tabs(&post);
            }
            if let Some((reaction, added)) = reaction_change
                && !self.tabs.is_empty()
            {
                self.handle_reaction_across_tabs(&reaction, added);
            }
            if let Some((post_id, pinned, ok, error)) = pin_update {
                if !self.tabs.is_empty() {
                    if ok {
                        self.handle_post_pin_across_tabs(&post_id, pinned);
                    } else {
                        self.clear_post_pin_pending_across_tabs(&post_id);
                    }
                }
                if !pin_pending_active
                    && pin_pending_tabs
                    && let Some((unauthorized, message)) = error
                {
                    if unauthorized {
                        self.end_session(SessionEnd::Expired);
                    } else {
                        self.state.set_error_status(message);
                    }
                }
            }
            if let Some((post, sent)) = sent_post
                && !self.tabs.is_empty()
            {
                self.handle_post_sent_for_tabs(&post, &sent);
            }
            if let Some((post_id, root_id)) = deleted_post
                && !self.tabs.is_empty()
            {
                self.handle_post_deleted_across_tabs(&post_id, root_id.as_deref());
                self.tabs_on_post_deleted(&post_id);
            }
            if (channels_loaded || navigation_loaded) && !self.tabs.is_empty() {
                self.prune_tabs_for_current_team();
            }
            if custom_emoji_changed {
                self.heights.clear();
                self.markdown.clear();
            }
            if presence_retry {
                self.events
                    .request_repaint_after(crate::state::PRESENCE_RETRY_COOLDOWN);
            }
            if custom_status_retry {
                self.events
                    .request_repaint_after(crate::state::CUSTOM_STATUS_RETRY_COOLDOWN);
            }
            if let Some(emoji_name) = recent_emoji_used {
                self.state.recent_emoji.increment(&emoji_name);
                self.schedule_recent_emoji_save();
            }
            if let Some(saved_ok) = recent_emoji_save_result
                && let Some(saved) = self.recent_emoji_save_snapshot.take()
                && saved_ok
            {
                if self.state.recent_emoji.value() == saved {
                    self.state.recent_emoji.mark_saved();
                } else {
                    self.state.recent_emoji.dirty = true;
                    self.schedule_recent_emoji_save();
                }
            }
            if self.state.recent_emoji.dirty && self.recent_emoji_save_due.is_none() {
                self.schedule_recent_emoji_save_in(RECENT_EMOJI_RETRY_DELAY);
            }
            if reset_composer {
                ui::reset_composer_panel_height(&self.events.ctx);
            }

            if let Some((channel_id, create_at)) = read_mark {
                let marker = self.read_markers.entry(channel_id).or_insert(create_at);
                *marker = (*marker).max(create_at);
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
            self.handle_actions(actions);
            if channels_loaded {
                self.open_pending_permalink_after_load();
            }
            if channels_failed {
                self.pending_permalink = None;
            }
            if thread_page_failed {
                self.pending_thread_focus = None;
                self.state.thread.thread_open_at_unread = false;
            }
        }
        if processed > 0 {
            self.retain_known_previews();
            self.refresh_read_markers();
        }
        if processed == MAX_EVENTS_PER_FRAME {
            self.events.ctx.request_repaint();
        }
        self.recover_from_dropped_events();
    }

    fn handle_app_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::CredentialsAccepted => {}
            AppEvent::UntrustedCertificate(certificate) => {
                self.open_untrusted_certificate(certificate);
            }
            AppEvent::UserProfileLoaded { user_id, result } => match result {
                Ok(profile) => self.profiles.complete(&user_id, *profile),
                Err(error) if error.is_unauthorized() => {
                    self.end_session(SessionEnd::Expired);
                }
                Err(_) => self.profiles.fail(&user_id),
            },
            AppEvent::ThreadRootLoaded {
                generation,
                root_id,
                result,
            } => {
                if generation != self.state.thread.thread_generation
                    || self.state.thread.selected_thread.as_deref() != Some(root_id.as_str())
                {
                    return;
                }
                match result {
                    Ok(root) => {
                        if self.state.is_post_deleted(&root_id) {
                            return;
                        }
                        self.state.remember_own_thread_post(&root);
                        let keep_existing = self
                            .state
                            .thread
                            .thread_root_post
                            .as_ref()
                            .is_some_and(|existing| existing.edit_at > root.edit_at);
                        if !keep_existing {
                            self.state.thread.thread_root_post = Some(root);
                        }
                    }
                    Err(error) if error.is_unauthorized() => {
                        self.end_session(SessionEnd::Expired);
                    }
                    Err(_) => {}
                }
            }
            AppEvent::ChannelCreated {
                request_id,
                team_id,
                result,
            } => self.handle_channel_created(request_id, team_id, result),
            AppEvent::UserDirectoryLoaded {
                request_id,
                term,
                result,
            } => self.handle_user_directory_loaded(request_id, term, result),
            AppEvent::DirectChatOpened {
                request_id,
                author_name,
                result,
            } => {
                if request_id != self.requests.direct_chat {
                    return;
                }
                let waiting = self.is_waiting_for_direct_chat(request_id);
                self.overlays.profile_card = None;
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
                        if !self.settings.tabs_mode {
                            self.state.close_thread();
                        }
                        self.state
                            .set_status(format!("Opened direct chat with {author_name}"));
                        self.focus_composer = true;
                        if waiting {
                            self.complete_direct_chat();
                        }
                        self.open_channel(channel_id);
                    }
                    Err(error) if error.is_unauthorized() => {
                        self.end_session(SessionEnd::Expired);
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
            }
            AppEvent::MentionUsersLoaded { generation, result } => {
                if generation != self.requests.mention || !self.mention_loading {
                    return;
                }
                self.mention_loading = false;
                match result {
                    Ok(users) => {
                        self.mention_users = Some(users);
                    }
                    Err(error) => {
                        if error.is_unauthorized() {
                            self.end_session(SessionEnd::Expired);
                        } else {
                            self.mention_error = Some("Could not load chat members".to_owned());
                            self.mention_error_at = Some(std::time::Instant::now());
                        }
                    }
                }
            }
            AppEvent::ImageLoaded { key, result } => self.complete_image(key, result),
            AppEvent::ImageCopied { file_name, result } => {
                self.complete_image_copy(file_name, result);
            }
            AppEvent::FileDownloaded {
                file_id,
                file_name,
                result,
            } => self.complete_download(file_id, file_name, result),
            AppEvent::PostEditFinished {
                request_id,
                post_id,
                result,
            } => self.finish_post_edit(request_id, post_id, result),
            AppEvent::PostDeleteFinished {
                request_id,
                post_id,
                channel_id,
                root_id,
                result,
            } => self.finish_post_delete(request_id, post_id, channel_id, root_id, result),
            AppEvent::PermalinkResolved {
                request_id,
                target,
                result,
            } => self.complete_permalink(request_id, target, result),
            AppEvent::JumpToReply {
                data_generation,
                jump_generation,
                channel_id,
                root_id,
                reply_id,
            } => {
                if data_generation != self.state.data_generation
                    || jump_generation != self.state.posts.jump_generation
                    || self.state.selected_channel.as_deref() != Some(channel_id.as_str())
                {
                    return;
                }
                self.preserve_active_tab_in_place();
                self.focus_thread_reply(root_id, reply_id);
            }
            AppEvent::UnreadWindowLoaded {
                request_id,
                channel_id,
                result,
            } => self.complete_unread_window(request_id, channel_id, result),
            AppEvent::OwnStatusLoaded { request_id, result } => {
                self.complete_own_status_load(request_id, result);
            }
            AppEvent::PresenceUpdated {
                request_id,
                choice,
                result,
            } => self.complete_presence_update(request_id, choice, result),
            AppEvent::CustomStatusUpdated {
                request_id,
                custom_status,
                result,
            } => self.complete_custom_status_update(request_id, custom_status, result),
            AppEvent::MembersAdded {
                request_id,
                channel_id,
                users,
                result,
            } => self.complete_add_members(request_id, channel_id, users, result),
        }
    }

    pub(super) fn cache_preview(&mut self, channel_id: &str, post: &Post) {
        self.previews.record(channel_id, post);
    }

    fn retain_known_previews(&mut self) {
        let known = self
            .state
            .channels
            .iter()
            .chain(self.state.direct_channels.iter())
            .chain(self.state.open_tab_channels.values())
            .map(|channel| channel.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        self.previews.retain_channels(known.iter().copied());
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

    pub(super) fn handle_actions(&mut self, actions: Vec<Action>) {
        for action in actions {
            self.handle_action(action);
        }
    }

    pub(super) fn handle_action(&mut self, action: Action) {
        match action {
            Action::LoadChannels(team_id) => self.load_channels(team_id),
            Action::LoadPosts(channel_id) => self.open_channel(channel_id),
            Action::LoadLatestPosts(channel_id) => self.load_latest_posts(channel_id),
            Action::LoadThread(root_id) => self.open_thread_action(root_id),
            Action::LoadOlderPosts => self.load_older_posts(),
            Action::LoadOlderThread => self.load_older_thread(),
            Action::RefreshPosts(channel_id) => self.refresh_posts(channel_id),
            Action::RefreshUnread => self.refresh_unread(),
            Action::RefreshTrayThreads => self.refresh_tray_threads(),
            Action::RefreshNavigation => self.refresh_navigation(),
            Action::LoadCustomEmoji => self.load_custom_emoji(),
            Action::LoadRecentEmoji => self.load_recent_emoji(),
            Action::LoadOwnStatus => self.load_own_status(),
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
            Action::LoadFavorites => self.load_favorites(),
            Action::SetChannelFavorite {
                channel_id,
                favorite,
            } => self.set_channel_favorite(channel_id, favorite),
            Action::SetChannelMuted { channel_id, muted } => {
                self.set_channel_muted(channel_id, muted)
            }
            Action::LeaveChannel { channel_id } => self.leave_channel(channel_id),
            Action::TogglePinned { channel_id } => self.toggle_pinned(channel_id),
            Action::LoadPinned { channel_id } => self.load_pinned(channel_id),
            Action::ToggleMembers { channel_id } => self.toggle_members(channel_id),
            Action::LoadMembers { channel_id } => self.load_members(channel_id),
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
            Action::SetThreadFollowing {
                thread_id,
                following,
            } => self.set_thread_following(thread_id, following),
            Action::ExpireSession => self.end_session(SessionEnd::Expired),
        }
    }
}

#[cfg(test)]
#[path = "../tests/app/events.rs"]
mod tests;
