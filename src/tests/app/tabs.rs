use std::sync::Arc;

use crate::settings::{LoadedSettings, SettingsStore, SettingsValues};
use crate::ui::TestContextExt;

use super::*;

fn channel(id: &str) -> Channel {
    Channel {
        id: id.to_owned(),
        display_name: id.to_owned(),
        name: id.to_owned(),
        channel_type: "O".to_owned(),
        ..Channel::default()
    }
}

fn test_app() -> App {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("mmzero-tabs-{}-{unique}", std::process::id()));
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
    let mut app = App::new(
        &ctx,
        runtime,
        LoadedSettings {
            store,
            values: SettingsValues::default(),
            warning: None,
        },
    );
    app.settings.tabs_mode = true;
    app.state
        .set_channels(vec![channel("a"), channel("b"), channel("c")]);
    app
}

#[test]
fn switching_and_closing_tabs_restores_each_chat_state() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    app.state.draft = "draft-a".to_owned();
    let a_id = app.active_tab.unwrap();

    app.open_channel("b".to_owned());
    app.state.selected_channel = Some("b".to_owned());
    app.state.draft = "draft-b".to_owned();
    let b_id = app.active_tab.unwrap();
    assert_eq!(app.tabs.len(), 2);
    assert_ne!(a_id, b_id);

    app.activate_tab(a_id);
    assert_eq!(app.active_tab, Some(a_id));
    assert_eq!(app.state.selected_channel.as_deref(), Some("a"));
    assert_eq!(app.state.draft, "draft-a");

    app.close_tabs_by_ids(vec![a_id]);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active_tab, Some(b_id));
    assert_eq!(app.state.selected_channel.as_deref(), Some("b"));
    assert_eq!(app.state.draft, "draft-b");

    app.close_tabs_by_ids(vec![b_id]);
    assert!(app.tabs.is_empty());
    assert_eq!(app.active_tab, None);
    assert_eq!(app.state.selected_channel, None);
    assert_eq!(app.state.draft, "");
    assert_eq!(app.last_active_tab, None);
    assert!(app.settings.tabs_mode);
}

#[test]
fn thread_tabs_are_separate_and_back_returns_to_the_channel_tab() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    app.state.draft = "draft-a".to_owned();
    let channel_tab = app.active_tab.unwrap();

    app.open_thread_tab("a".to_owned(), "root".to_owned(), None, None);
    let thread_tab = app.active_tab.unwrap();
    assert_ne!(channel_tab, thread_tab);
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.state.thread.selected_thread.as_deref(), Some("root"));
    assert!(matches!(
        app.tabs
            .iter()
            .find(|tab| tab.id == thread_tab)
            .unwrap()
            .kind,
        TabKind::Thread { .. }
    ));

    app.go_back_to_channel("a".to_owned());
    assert_eq!(app.active_tab, Some(channel_tab));
    assert_eq!(app.state.thread.selected_thread, None);
    assert_eq!(app.state.draft, "draft-a");

    app.activate_tab(thread_tab);
    app.tabs_on_post_deleted("root");
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active_tab, Some(channel_tab));
}

#[test]
fn closing_a_thread_tab_returns_to_the_channel_tab() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    let channel_tab = app.active_tab.unwrap();
    app.open_thread_tab("a".to_owned(), "root".to_owned(), None, None);
    let thread_tab = app.active_tab.unwrap();
    assert_ne!(channel_tab, thread_tab);

    app.close_thread_tab_to_channel("a".to_owned(), "root".to_owned());
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active_tab, Some(channel_tab));
    assert_eq!(app.state.selected_channel.as_deref(), Some("a"));
    assert_eq!(app.state.thread.selected_thread, None);
}

#[test]
fn leaving_a_channel_removes_its_tabs_without_affecting_the_active_chat() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    app.open_channel("b".to_owned());
    app.state.selected_channel = Some("b".to_owned());
    let b_id = app.active_tab.unwrap();
    app.tabs_on_channel_left("a");
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active_tab, Some(b_id));
    assert_eq!(app.state.selected_channel.as_deref(), Some("b"));

    app.tabs_on_channel_left("b");
    assert!(app.tabs.is_empty());
    assert_eq!(app.active_tab, None);
    assert_eq!(app.state.selected_channel, None);
}

#[test]
fn back_to_channel_uses_the_active_thread_tab_team() {
    let mut app = test_app();
    app.state.selected_team = Some("team-a".to_owned());
    app.open_thread_tab("a".to_owned(), "root".to_owned(), None, None);
    app.state.selected_team = Some("team-b".to_owned());
    app.go_back_to_channel("a".to_owned());
    let channel_tab = app
        .tabs
        .iter()
        .find(|tab| matches!(&tab.kind, TabKind::Channel { channel_id } if channel_id == "a"))
        .unwrap();
    assert_eq!(channel_tab.team_id.as_deref(), Some("team-a"));
}

#[test]
fn deleting_a_post_clears_an_inactive_tab_edit() {
    let mut app = test_app();
    app.state.api = Some(
        crate::mattermost::ApiClient::new("https://chat.example.org")
            .unwrap()
            .with_user_id_for_test("me"),
    );
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    app.open_edit_post("root".to_owned(), "a".to_owned(), "original".to_owned());
    app.open_thread_tab("a".to_owned(), "root".to_owned(), None, None);
    app.handle_post_deleted_across_tabs("root", None);
    app.go_back_to_channel("a".to_owned());
    assert!(app.edit_post.is_none());
}

#[test]
fn sent_post_is_inserted_into_an_inactive_tab_snapshot() {
    let mut app = test_app();
    app.state.api = Some(crate::mattermost::ApiClient::new("https://chat.example.org").unwrap());
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    app.state.draft = "hello".to_owned();
    let channel_tab = app.active_tab.unwrap();
    app.open_channel("b".to_owned());
    let sent = Post {
        id: "sent".to_owned().into(),
        user_id: "me".to_owned().into(),
        channel_id: "a".to_owned().into(),
        message: "hello".to_owned().into(),
        create_at: 100,
        edit_at: 0,
        root_id: String::new().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: crate::mattermost::PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "Me".to_owned().into(),
    };
    app.handle_post_sent_for_tabs(&sent, "hello");
    app.activate_tab(channel_tab);
    assert_eq!(app.state.draft, "");
    assert!(app.state.posts.posts.iter().any(|post| post.id == "sent"));
}

#[test]
fn classic_navigation_keeps_the_draft_from_a_hidden_tab() {
    let mut app = test_app();
    app.state.api = Some(crate::mattermost::ApiClient::new("https://chat.example.org").unwrap());
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    app.state.draft = "draft-a".to_owned();
    app.set_tabs_mode(false);
    app.open_channel("b".to_owned());
    app.state.draft = "draft-b".to_owned();
    app.open_channel("a".to_owned());
    assert_eq!(app.state.draft, "draft-a");
}

#[test]
fn disabling_and_reenabling_tabs_preserves_the_open_chat() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    app.state.selected_channel = Some("a".to_owned());
    app.state.draft = "draft-a".to_owned();
    app.settings.tabs_mode = true;
    app.set_tabs_mode(false);
    assert!(!app.settings.tabs_mode);
    assert_eq!(app.active_tab, None);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.state.selected_channel.as_deref(), Some("a"));
    assert_eq!(app.state.draft, "draft-a");

    app.set_tabs_mode(true);
    assert!(app.settings.tabs_mode);
    assert_eq!(app.active_tab, Some(app.tabs[0].id));
    assert_eq!(app.state.selected_channel.as_deref(), Some("a"));
    assert_eq!(app.state.draft, "draft-a");
    assert!(app.tabs[0].snapshot.is_none());
}

#[test]
fn keyboard_switching_moves_between_tabs_and_wraps() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    let a_id = app.active_tab.unwrap();
    app.open_channel("b".to_owned());
    let b_id = app.active_tab.unwrap();
    app.open_channel("c".to_owned());
    let c_id = app.active_tab.unwrap();

    app.switch_tab(true);
    assert_eq!(app.active_tab, Some(a_id));
    app.switch_tab(false);
    assert_eq!(app.active_tab, Some(c_id));
    app.switch_tab(false);
    assert_eq!(app.active_tab, Some(b_id));
    app.switch_tab(true);
    assert_eq!(app.active_tab, Some(c_id));
}

#[test]
fn switching_tabs_clears_the_navigation_highlight() {
    let mut app = test_app();
    app.open_channel("a".to_owned());
    let a_id = app.active_tab.unwrap();
    app.highlighted_conversation = Some("a".to_owned());
    app.open_channel("b".to_owned());
    assert_eq!(app.highlighted_conversation, None);
    app.highlighted_conversation = Some("b".to_owned());
    app.activate_tab(a_id);
    assert_eq!(app.highlighted_conversation, None);
}

#[test]
fn tab_titles_mark_channels() {
    let mut app = test_app();
    app.state.set_channels(vec![
        channel("team"),
        Channel {
            channel_type: "G".to_owned(),
            ..channel("group")
        },
    ]);
    app.state.set_direct_channels(vec![Channel {
        channel_type: "D".to_owned(),
        ..channel("dm")
    }]);
    app.open_channel("team".to_owned());
    app.open_channel("group".to_owned());
    app.open_channel("dm".to_owned());
    app.open_thread_tab("team".to_owned(), "root".to_owned(), None, None);
    let displays = app.tab_displays();
    let display = |id: &str| {
        let tab = app
            .tabs
            .iter()
            .find(|tab| tab.kind.channel_id() == id)
            .unwrap();
        displays
            .iter()
            .find(|display| display.id == tab.id)
            .unwrap()
    };

    let team = display("team");
    assert_eq!(team.title, "# team");
    let group = display("group");
    assert_eq!(group.title, "Group chat");
    let dm = display("dm");
    assert_eq!(dm.title, "@ Direct message");
    let thread_tab = app.active_tab.unwrap();
    let thread = displays
        .iter()
        .find(|display| display.id == thread_tab)
        .unwrap();
    assert_eq!(thread.title, "& team");
}

#[test]
fn closing_the_active_tab_selects_a_neighbor() {
    assert_eq!(neighbor_index(Some(1), 2), Some(1));
    assert_eq!(neighbor_index(Some(2), 2), Some(1));
    assert_eq!(neighbor_index(Some(0), 2), Some(0));
    assert_eq!(neighbor_index(Some(0), 0), None);
    assert_eq!(neighbor_index(None, 1), Some(0));
}

#[test]
fn pinning_moves_tabs_left_and_preserves_relative_order() {
    let mut tabs = vec![(1, false), (2, false), (3, false)];
    tabs[1].1 = true;
    tabs.sort_by_key(|(_, pinned)| !*pinned);
    assert_eq!(tabs, vec![(2, true), (1, false), (3, false)]);
    tabs[0].1 = false;
    tabs.sort_by_key(|(_, pinned)| !*pinned);
    assert_eq!(tabs, vec![(2, false), (1, false), (3, false)]);
}

#[test]
fn tab_composer_keys_match_the_classic_composer_keys() {
    assert_eq!(
        TabKind::Channel {
            channel_id: "c1".to_owned()
        }
        .composer_key(),
        "channel:c1"
    );
    assert_eq!(
        TabKind::Thread {
            channel_id: "c1".to_owned(),
            root_id: "r1".to_owned()
        }
        .composer_key(),
        "thread:c1:r1"
    );
}
