use super::*;

use crate::settings::{LoadedSettings, SettingsStore, SettingsValues};
use crate::ui::TestContextExt;

fn test_app() -> App {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("mmzero-events-{}-{unique}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let store = SettingsStore::at_path(dir.join("mmzero.ini"));
    let ctx = egui::Context::default();
    let _ = ctx.run_test_ui(egui::RawInput::default(), |_| {});
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    App::new(
        &ctx,
        runtime,
        LoadedSettings {
            store,
            values: SettingsValues::default(),
            warning: None,
        },
    )
}

#[test]
fn dropped_recent_emoji_save_result_does_not_block_retries() {
    let mut app = test_app();
    app.state.api = Some(crate::mattermost::ApiClient::new("https://chat.example.org").unwrap());
    assert!(app.state.recent_emoji.increment("smile"));
    let saved = app.state.recent_emoji.value();
    app.recent_emoji_save_snapshot = Some(saved);
    app.events_overflow
        .store(true, std::sync::atomic::Ordering::Relaxed);
    app.recover_from_dropped_events();
    assert!(app.recent_emoji_save_snapshot.is_none());
    assert!(app.recent_emoji_save_due.is_some());
    assert!(app.state.recent_emoji.dirty);
}

#[test]
fn events_are_tagged_with_the_session_generation() {
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let overflow = Arc::new(AtomicBool::new(false));
    let sender = EventSender {
        tx,
        ctx: egui::Context::default(),
        generation: 7,
        overflow,
    };
    sender.send(UiEvent::ChannelsChanged);
    let (generation, event) = rx.try_recv().unwrap();
    assert_eq!(generation, 7);
    assert!(matches!(
        event,
        IncomingEvent::Domain(UiEvent::ChannelsChanged)
    ));

    sender.at_generation(8).send(UiEvent::ChannelsChanged);
    assert_eq!(rx.try_recv().unwrap().0, 8);
}

#[test]
fn a_full_queue_records_an_overflow_instead_of_growing() {
    let (tx, _rx) = tokio::sync::mpsc::channel(1);
    let overflow = Arc::new(AtomicBool::new(false));
    let sender = EventSender {
        tx,
        ctx: egui::Context::default(),
        generation: 7,
        overflow: overflow.clone(),
    };
    sender.send(UiEvent::ChannelsChanged);
    sender.send(UiEvent::ChannelsChanged);
    assert!(overflow.load(Ordering::Relaxed));
}

#[test]
fn the_task_registry_tracks_concurrent_tasks_of_one_kind() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut tasks = Tasks::default();
    let first = runtime.spawn(std::future::pending::<()>());
    let second = runtime.spawn(std::future::pending::<()>());
    tasks.insert(TaskKind::Reaction, first.abort_handle());
    tasks.insert(TaskKind::Reaction, second.abort_handle());
    assert_eq!(tasks.take_kind(TaskKind::Reaction).len(), 2);
    assert!(tasks.take_kind(TaskKind::Reaction).is_empty());
}

#[test]
fn task_kinds_map_to_state_operations() {
    assert_eq!(TaskKind::Login.operation(), Some(OperationKind::Login));
    assert_eq!(TaskKind::Thread.operation(), Some(OperationKind::Thread));
    assert_eq!(TaskKind::Unread.operation(), None);
    assert_eq!(TaskKind::RefreshPosts.operation(), None);
}

#[test]
fn team_tasks_cover_the_forgotten_thread_follow() {
    assert_eq!(TaskKind::ThreadFollow.scope(), TaskScope::Team);
    assert_eq!(TaskKind::FavoriteToggle.scope(), TaskScope::Team);
    assert_eq!(TaskKind::Channels.scope(), TaskScope::Team);
    assert_eq!(TaskKind::Mentions.scope(), TaskScope::Team);

    assert_eq!(TaskKind::SendPost.scope(), TaskScope::Session);
    assert_eq!(TaskKind::EditPost.scope(), TaskScope::Session);
    assert_eq!(TaskKind::Reaction.scope(), TaskScope::Session);
    assert_eq!(TaskKind::CustomEmojiLookup.scope(), TaskScope::Session);
    assert_eq!(TaskKind::Realtime.scope(), TaskScope::Session);
}

#[test]
fn taking_a_scope_removes_only_its_tasks() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut tasks = Tasks::default();
    for kind in [
        TaskKind::ThreadFollow,
        TaskKind::Channels,
        TaskKind::SendPost,
    ] {
        tasks.insert(
            kind,
            runtime.spawn(std::future::pending::<()>()).abort_handle(),
        );
    }

    let taken = tasks.take_scope(TaskScope::Team);

    assert_eq!(taken.len(), 2);
    assert_eq!(tasks.take_kind(TaskKind::SendPost).len(), 1);
    assert!(tasks.take_kind(TaskKind::ThreadFollow).is_empty());
    assert!(tasks.take_kind(TaskKind::Channels).is_empty());
}
