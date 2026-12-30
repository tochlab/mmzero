use super::*;
use crate::mattermost::ApiError;
fn channel(id: &str, last_post_at: i64) -> Channel {
    Channel {
        id: id.to_owned(),
        display_name: id.to_owned(),
        name: id.to_owned(),
        channel_type: "O".to_owned(),
        last_post_at,
        total_msg_count_root: Some(0),
        ..Channel::default()
    }
}
fn post(id: &str, channel_id: &str, create_at: i64) -> Post {
    Post {
        id: id.to_owned().into(),
        user_id: "user".to_owned().into(),
        channel_id: channel_id.to_owned().into(),
        message: id.to_owned().into(),
        create_at,
        edit_at: 0,
        root_id: String::new().into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: crate::mattermost::PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "User".to_owned().into(),
    }
}
fn reply(id: &str, root_id: &str, create_at: i64) -> Post {
    Post {
        root_id: root_id.to_owned().into(),
        ..post(id, "a", create_at)
    }
}
fn system_post(id: &str, channel_id: &str, create_at: i64, post_type: &str) -> Post {
    let mut channel_post = post(id, channel_id, create_at);
    channel_post.post_type = post_type.to_owned();
    channel_post
}
fn mention_user(id: &str, name: &str) -> MentionUser {
    MentionUser {
        id: id.to_owned(),
        username: name.to_lowercase(),
        display_name: name.to_owned(),
        first_name: String::new(),
        last_name: String::new(),
        nickname: String::new(),
    }
}
fn direct_channel(id: &str, last_post_at: i64) -> Channel {
    Channel {
        channel_type: "D".to_owned(),
        ..channel(id, last_post_at)
    }
}
fn group_channel(id: &str, last_post_at: i64) -> Channel {
    Channel {
        channel_type: "G".to_owned(),
        ..channel(id, last_post_at)
    }
}
fn state_with_channels() -> AppState {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("a", 10), channel("b", 20)]);
    state.set_direct_channels(vec![direct_channel("dm", 5)]);
    state
}

#[test]
fn preserving_view_team_switch_keeps_the_active_chat_and_tab_metadata() {
    let mut state = state_with_channels();
    state.selected_team = Some("team-a".to_owned());
    state.prepare_load_posts("a".to_owned());
    state.posts.posts = vec![post("p1", "a", 10)];
    state.draft = "keep me".to_owned();
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("a".to_owned());
    state.pinned.loaded = true;
    state.pinned.channel_id = Some("a".to_owned());
    state.members.loaded = true;
    state.members.channel_id = Some("a".to_owned());
    let other = Channel {
        id: "other-team".to_owned(),
        display_name: "Other".to_owned(),
        name: "other".to_owned(),
        channel_type: "O".to_owned(),
        ..Channel::default()
    };
    state.remember_tab_channel(other.clone());
    let data_generation = state.data_generation;
    let generation = state.prepare_load_channels_preserving_view("team-b".to_owned());

    assert_eq!(generation, state.channels_generation);
    assert_eq!(state.data_generation, data_generation);
    assert_eq!(state.selected_channel.as_deref(), Some("a"));
    assert_eq!(state.draft, "keep me");
    assert_eq!(state.posts.posts.len(), 1);
    assert_eq!(state.thread.selected_thread.as_deref(), Some("root"));
    assert!(state.pinned.loaded);
    assert!(state.members.loaded);
    assert_eq!(
        state.channel("other-team").map(|c| c.display_name.as_str()),
        Some("Other")
    );
    assert_eq!(state.channel_label("other-team"), "Other");
    assert!(state.channels.is_empty());
    assert!(state.threads.threads.is_empty());
    assert!(!state.favorites.loaded);
}

#[test]
fn tabs_keep_unread_and_notifications_for_other_teams_known() {
    let mut state = state_with_channels();
    let other = Channel {
        id: "other-team".to_owned(),
        display_name: "Other".to_owned(),
        ..channel("other-team", 0)
    };
    state.remember_tab_channel(other);
    state.unread.unread.insert(
        "other-team".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    let status = state.tray_status();
    assert_eq!(status.conversations, 1);
    assert_eq!(status.mentions, 1);
    assert_eq!(status.badge_count, 1);

    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "other-team".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 10,
            membership_filtered: false,
        },
    );
    snapshot.muted.insert("other-team".to_owned());
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread.unread.contains_key("other-team"));
    assert!(state.is_channel_muted("other-team"));
}

#[test]
fn refresh_pending_blocks_premature_read_marking_and_snapshot_cleanup() {
    let mut state = state_with_channels();
    state.window_active = true;
    state.prepare_load_posts("a".to_owned());
    state.posts.posts = vec![post("p1", "a", 10)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.posts.open_at_unread = false;
    state.posts.refresh_pending = true;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 0,
            membership_filtered: false,
        },
    );

    assert!(state.mark_current_channel_read().is_none());

    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 0,
            membership_filtered: false,
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread.unread.contains_key("a"));
}

#[test]
fn thread_refresh_pending_blocks_read_marking_and_keeps_scroll_position() {
    let mut state = state_with_channels();
    state.window_active = true;
    state.prepare_load_posts("a".to_owned());
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("a".to_owned());
    state.thread.thread_loaded = true;
    state.thread.thread_posts = vec![post("r1", "a", 10)];
    state.thread.thread_viewing_latest = true;
    state.thread.thread_last_reply_at = 10;
    state.thread.thread_refresh_pending = true;
    state.thread.thread_refresh = true;
    assert!(state.mark_current_thread_read().is_none());
    state.thread.thread_viewing_latest = false;

    let generation = state.thread.thread_generation;
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: vec![post("r2", "a", 20)],
            has_older: true,
        }),
    });
    assert!(!state.thread.thread_refresh_pending);
    assert!(!state.thread.thread_refresh);
    assert!(!state.thread.thread_viewing_latest);
    assert!(state.thread.thread_posts.iter().any(|p| p.id == "r1"));
    assert!(state.thread.thread_posts.iter().any(|p| p.id == "r2"));
}

#[test]
fn created_channels_are_added_once_and_replace_existing_entries() {
    let mut state = state_with_channels();
    state.add_channel(channel("new", 0));
    assert!(state.channels.iter().any(|channel| channel.id == "new"));
    assert_eq!(state.channel_label("new"), "new");

    let mut updated = channel("b", 30);
    updated.display_name = "Bee".to_owned();
    state.add_channel(updated);
    assert_eq!(
        state
            .channels
            .iter()
            .filter(|channel| channel.id == "b")
            .count(),
        1
    );
    assert_eq!(state.channel_label("b"), "Bee");
}

fn unread_with_thread(thread_unread: bool) -> UiEvent {
    UiEvent::UnreadRefreshed {
        generation: 0,
        result: Ok(UnreadSnapshot {
            thread_unread: Some(thread_unread),
            ..UnreadSnapshot::default()
        }),
    }
}
#[test]
fn server_unread_snapshot_is_not_wiped_and_prunes_unknown_channels() {
    let mut state = state_with_channels();
    state.unread.unread.insert(
        "stale".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 0,
            ..ChannelUnread::default()
        },
    );
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 3,
            mention_count: 1,
            last_viewed_at: 4,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert_eq!(state.unread_for("a").unwrap().msg_count, 3);
    assert_eq!(state.unread_for("a").unwrap().mention_count, 1);
    assert!(state.unread_for("stale").is_none());
}
#[test]
fn unread_snapshot_does_not_clear_selected_latest_channel_when_window_inactive() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.window_active = false;
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}
#[test]
fn failed_unread_channel_keeps_previous_state() {
    let mut state = state_with_channels();
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 0,
            last_viewed_at: 1,
            ..ChannelUnread::default()
        },
    );
    let mut snapshot = UnreadSnapshot::default();
    snapshot.failed.insert("a".to_owned());
    state.apply_unread_snapshot(snapshot);
    assert_eq!(state.unread_for("a").unwrap().msg_count, 2);
}
#[test]
fn pending_read_channel_is_not_marked_unread_by_snapshot() {
    let mut state = state_with_channels();
    state.unread.pending_read_channels.insert("a".to_owned());
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 0,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread_for("a").is_none());
}
#[test]
fn refreshed_posts_are_deduplicated_sorted_and_replies_are_ignored() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("existing", "a", 10)];
    let mut changed = post("existing", "a", 10);
    changed.message = "edited on the server".to_owned().into();
    changed.reply_count = 3;
    state.merge_refreshed_posts(
        "a",
        PostsPage {
            posts: vec![
                changed,
                post("new", "a", 20),
                reply("reply", "existing", 30),
            ],
            has_older: false,
        },
    );
    let ids = state
        .posts
        .posts
        .iter()
        .map(|post| post.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec!["existing", "new"]);
    assert_eq!(state.posts.posts[0].message, "edited on the server");
    assert_eq!(state.posts.posts[0].reply_count, 3);
}
#[test]
fn older_posts_are_prepended_without_duplicates() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("b", "a", 20)];
    state.prepend_older_posts(vec![post("a", "a", 10), post("b", "a", 20)]);
    let ids = state
        .posts
        .posts
        .iter()
        .map(|post| post.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec!["a", "b"]);
}
#[test]
fn history_is_capped_and_stops_offering_older_pages() {
    let mut state = state_with_channels();
    state.posts.posts = (0..MAX_HISTORY_POSTS)
        .map(|index| post(&format!("old-{index}"), "a", index as i64))
        .collect();
    let older = (0..PAGE_SIZE)
        .map(|index| post(&format!("older-{index}"), "a", -100 + index as i64))
        .collect();
    state.prepend_older_posts(older);
    assert_eq!(state.posts.posts.len(), MAX_HISTORY_POSTS);
    assert!(!state.posts.can_load_older);
    assert!(
        state
            .notice_text()
            .is_some_and(|text| text.contains("limit"))
    );
}
#[test]
fn history_text_budget_keeps_the_newest_posts() {
    let mut posts: Vec<Post> = (0..5)
        .map(|index| {
            let mut post = post(&format!("p{index}"), "a", index);
            post.message = "x".repeat(4 * 1024 * 1024).into();
            post
        })
        .collect();

    enforce_text_budget(&mut posts, MAX_HISTORY_TEXT_BYTES);
    assert_eq!(posts.len(), 4);
    assert_eq!(posts.first().unwrap().id, "p1");
    assert_eq!(posts.last().unwrap().id, "p4");
    let total: usize = posts.iter().map(|post| post.message.len()).sum();
    assert!(total <= MAX_HISTORY_TEXT_BYTES);
}
#[test]
fn realtime_post_in_active_channel_is_added_and_sorted() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.viewing_latest_messages = false;
    state.posts.posts = vec![post("old", "a", 1)];
    state.apply_realtime_post(post("new", "a", 30), false);
    assert_eq!(state.posts.posts.last().unwrap().id, "new");
    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}
#[test]
fn realtime_post_in_latest_active_channel_stays_unread_when_window_is_inactive() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.window_active = false;
    state.posts.viewing_latest_messages = true;
    state.posts.posts = vec![post("old", "a", 1)];
    state.apply_realtime_post(post("new", "a", 30), false);
    assert_eq!(state.posts.posts.last().unwrap().id, "new");
    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}
#[test]
fn realtime_post_in_inactive_known_channel_marks_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.apply_realtime_post(post("new", "b", 30), false);
    assert_eq!(state.unread_for("b").unwrap().msg_count, 1);
}
#[test]
fn realtime_membership_system_posts_do_not_mark_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    for (index, post_type) in [
        "system_join_channel",
        "system_leave_channel",
        "system_add_to_channel",
        "system_remove_from_channel",
        "system_guest_join_channel",
        "system_add_guest_to_chan",
        "system_join_leave",
        "system_add_remove",
    ]
    .into_iter()
    .enumerate()
    {
        state.apply_realtime_post(
            system_post(
                &format!("system-{index}"),
                "b",
                30 + index as i64,
                post_type,
            ),
            false,
        );
        assert!(
            state.unread_for("b").is_none(),
            "{post_type} must not mark the channel unread"
        );
    }
}
#[test]
fn tray_status_separates_direct_and_group_from_channel_messages() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("team", 10)]);
    state.set_direct_channels(vec![direct_channel("dm", 5), group_channel("gm", 5)]);
    state.unread.unread.insert(
        "team".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    let status = state.tray_status();
    assert_eq!(status.badge_count, 0);
    assert!(status.other_unread);
    state.unread.unread.clear();
    state.unread.unread.insert(
        "gm".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    let status = state.tray_status();
    assert_eq!(status.badge_count, 1);
    assert!(!status.other_unread);
    state.unread.unread.clear();
    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    let status = state.tray_status();
    assert_eq!(status.badge_count, 1);
    assert!(!status.other_unread);
    state.unread.unread.insert(
        "team".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    let status = state.tray_status();
    assert_eq!(status.badge_count, 1);
    assert!(status.other_unread);
}
#[test]
fn tray_status_counts_personal_messages_and_mentions() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("team", 10)]);
    state.set_direct_channels(vec![direct_channel("dm", 5), group_channel("gm", 5)]);
    state.unread.unread.insert(
        "team".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 3,
            ..ChannelUnread::default()
        },
    );
    state.unread.unread.insert(
        "gm".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );

    let status = state.tray_status();
    assert_eq!(status.badge_count, 5);
    assert_eq!(status.conversations, 3);
    assert_eq!(status.mentions, 2);
    assert!(status.other_unread);
    assert!(!status.muted);
    assert!(matches!(
        status.badge(),
        Some(TrayBadge::Number {
            value: 5,
            plus: false
        })
    ));
    assert_eq!(status.tooltip(), "mmzero (3 unread, 2 mentions)");

    state.unread.muted = ["team", "dm", "gm"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert!(state.tray_status().muted);
}

#[test]
fn tray_status_uses_a_dot_for_channel_messages_without_mentions() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("team", 10)]);
    state.unread.unread.insert(
        "team".to_owned(),
        ChannelUnread {
            msg_count: 2,
            ..ChannelUnread::default()
        },
    );

    let status = state.tray_status();
    assert_eq!(status.badge_count, 0);
    assert!(status.other_unread);
    assert_eq!(status.conversations, 1);
    assert!(matches!(status.badge(), Some(TrayBadge::Dot)));
    assert_eq!(status.tooltip(), "mmzero (1 unread)");
}

#[test]
fn tray_status_treats_a_thread_signal_without_rows_as_other_unread() {
    let mut state = state_with_channels();
    state.threads.tray_signal = TraySignal::Unread;
    let status = state.tray_status();
    assert!(status.other_unread);
    assert_eq!(status.conversations, 1);
    assert!(matches!(status.badge(), Some(TrayBadge::Dot)));
}

#[test]
fn notification_levels_map_desktop_values() {
    assert_eq!(
        NotificationLevel::from_desktop("all"),
        NotificationLevel::All
    );
    assert_eq!(
        NotificationLevel::from_desktop(" MENTION "),
        NotificationLevel::Mention
    );
    assert_eq!(
        NotificationLevel::from_desktop("none"),
        NotificationLevel::None
    );
    assert_eq!(
        NotificationLevel::from_desktop("default"),
        NotificationLevel::Default
    );
    assert_eq!(
        NotificationLevel::from_desktop(""),
        NotificationLevel::Default
    );
}

#[test]
fn mentions_require_word_boundaries() {
    assert!(message_mentions_me("hello @alice", "alice"));
    assert!(message_mentions_me("@alice: hi", "Alice"));
    assert!(message_mentions_me("thanks @alice.", "alice"));
    assert!(message_mentions_me("(@alice)", "alice"));
    assert!(!message_mentions_me("hello @alice2", "alice"));
    assert!(!message_mentions_me("@alice_b", "alice"));
    assert!(!message_mentions_me("@alice.smith", "alice"));
    assert!(!message_mentions_me("@alice.smith, hi", "alice"));
    assert!(message_mentions_me("@alice.smith hi", "alice.smith"));
    assert!(message_mentions_me("thanks @alice.smith.", "alice.smith"));
    assert!(message_mentions_me("thanks @alice...", "alice"));
    assert!(!message_mentions_me("mail@alice.example", "alice"));
    assert!(!message_mentions_me("hello", "alice"));
}

fn notification_state() -> AppState {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("a", 10)]);
    state.set_direct_channels(vec![direct_channel("dm", 5)]);
    state.window_active = false;
    state
}

#[test]
fn inactive_channel_posts_queue_notifications() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    let mut mentioning = post("p1", "a", 30);
    mentioning.message = "hello @alice".to_owned().into();
    state.apply_realtime_post(mentioning, false);

    let pending = state.take_pending_notifications();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].channel_id, "a");
    assert_eq!(pending[0].title, "a");
    assert_eq!(pending[0].body, "User: hello @alice");
    assert!(pending[0].sound);
    assert!(pending[0].attention);
    assert!(state.take_pending_notifications().is_empty());
}

#[test]
fn channel_root_posts_require_a_mention_even_at_the_all_level() {
    let mut state = notification_state();
    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::All);
    state.apply_realtime_post(post("plain", "a", 30), false);
    assert!(state.take_pending_notifications().is_empty());

    state.username = "alice".to_owned();
    let mut mentioned = post("mention", "a", 40);
    mentioned.message = "hello @alice".to_owned().into();
    state.apply_realtime_post(mentioned, false);
    assert_eq!(state.take_pending_notifications().len(), 1);

    let mut channel_mention = post("channel", "a", 50);
    channel_mention.message = "@channel update".to_owned().into();
    state.apply_realtime_post(channel_mention, false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn notifications_respect_channel_levels() {
    let mut state = notification_state();
    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::None);
    state.apply_realtime_post(post("none", "a", 30), false);
    assert!(state.take_pending_notifications().is_empty());

    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::Mention);
    state.apply_realtime_post(post("plain", "a", 40), false);
    assert!(state.take_pending_notifications().is_empty());

    state.username = "alice".to_owned();
    state.apply_realtime_post(post("mention", "a", 50), false);
    assert!(state.take_pending_notifications().is_empty());

    let mut mentioning = post("mention", "a", 60);
    mentioning.message = "hello @alice".to_owned().into();
    state.apply_realtime_post(mentioning, false);
    let pending = state.take_pending_notifications();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].body, "User: hello @alice");
}

#[test]
fn direct_messages_ignore_the_mention_only_level() {
    let mut state = notification_state();
    state
        .unread
        .notification_levels
        .insert("dm".to_owned(), NotificationLevel::Mention);
    state.apply_realtime_post(post("dm1", "dm", 30), false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn muted_channels_with_the_default_level_do_not_notify() {
    let mut state = notification_state();
    state.unread.muted.insert("a".to_owned());
    state.apply_realtime_post(post("p1", "a", 30), false);
    assert!(state.take_pending_notifications().is_empty());
}

#[test]
fn the_open_chat_does_not_notify_while_the_window_is_active() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    state.window_active = true;
    state.selected_channel = Some("a".to_owned());
    state.apply_realtime_post(post("open", "a", 30), false);
    assert!(state.take_pending_notifications().is_empty());

    state.thread.selected_thread = Some("open-thread".to_owned());
    let mut other = post("other", "a", 40);
    other.message = "ping @alice".to_owned().into();
    state.apply_realtime_post(other, false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn an_open_thread_suppresses_its_own_replies_only() {
    let mut state = notification_state();
    state.window_active = true;
    state.selected_channel = Some("a".to_owned());
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_last_reply_at = 100;
    state.threads.followed_threads.insert("root".to_owned());
    state
        .threads
        .followed_threads
        .insert("other-root".to_owned());

    let mut first_reply = reply("r1", "root", 110);
    first_reply.channel_id = "a".to_owned().into();
    state.apply_realtime_post(first_reply, false);
    assert!(state.take_pending_notifications().is_empty());

    let mut other_reply = reply("r2", "other-root", 120);
    other_reply.channel_id = "a".to_owned().into();
    state.apply_realtime_post(other_reply, false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn unfollowed_thread_replies_do_not_notify() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::All);
    state.apply_realtime_post(reply("r1", "root", 30), false);
    assert!(state.take_pending_notifications().is_empty());

    state.threads.followed_threads.insert("root".to_owned());
    state.apply_realtime_post(reply("r2", "root", 40), false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn unfollowed_thread_replies_notify_when_mentioned() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::Mention);
    let mut mentioned = reply("r1", "root", 30);
    mentioned.message = "ping @alice".to_owned().into();
    state.apply_realtime_post(mentioned, false);
    let pending = state.take_pending_notifications();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].body, "Reply from User: ping @alice");
}

#[test]
fn unfollowed_direct_thread_replies_do_not_notify() {
    let mut state = notification_state();
    state
        .unread
        .notification_levels
        .insert("dm".to_owned(), NotificationLevel::All);
    let mut dm_reply = reply("r1", "root", 30);
    dm_reply.channel_id = "dm".to_owned().into();
    state.apply_realtime_post(dm_reply, false);
    assert!(state.take_pending_notifications().is_empty());
}

#[test]
fn own_root_replies_notify_at_mention_level_without_loaded_root() {
    let mut state = notification_state();
    with_current_user(&mut state, "me");
    state.username = "alice".to_owned();
    let mut root = post("root", "a", 10);
    root.user_id = "me".to_owned().into();
    state.apply_own_post(root);
    state.posts.posts.clear();
    state.threads.threads.clear();
    state.threads.followed_threads.clear();
    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::Mention);
    let mut reply = reply("r", "root", 30);
    reply.user_id = "other".to_owned().into();
    reply.channel_id = "a".to_owned().into();
    state.apply_realtime_post(reply, false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn own_posts_mark_their_thread_as_followed() {
    let mut state = state_with_channels();
    state.apply_own_post(post("root", "a", 10));
    assert!(state.is_thread_followed("root"));

    state.selected_channel = Some("a".to_owned());
    state.apply_own_post(reply("reply", "other-root", 20));
    assert!(state.is_thread_followed("other-root"));
}

#[test]
fn disabled_notifications_and_hidden_previews_are_honoured() {
    let mut state = notification_state();
    state.set_notification_prefs(NotificationPrefs {
        enabled: false,
        show_preview: true,
        sound: true,
        attention: true,
    });
    state.apply_realtime_post(post("p1", "a", 30), false);
    assert!(state.take_pending_notifications().is_empty());

    state.set_notification_prefs(NotificationPrefs {
        enabled: true,
        show_preview: false,
        sound: false,
        attention: false,
    });
    state.username = "alice".to_owned();
    let mut mentioned = post("p2", "a", 40);
    mentioned.message = "ping @alice".to_owned().into();
    state.apply_realtime_post(mentioned, false);
    let pending = state.take_pending_notifications();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].body, "New message");
    assert!(!pending[0].sound);
    assert!(!pending[0].attention);
}

#[test]
fn duplicate_and_system_posts_do_not_notify() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    let mut mentioned = post("p1", "a", 30);
    mentioned.message = "hello @alice".to_owned().into();
    state.apply_realtime_post(mentioned.clone(), false);
    state.apply_realtime_post(mentioned, false);
    let pending = state.take_pending_notifications();
    assert_eq!(pending.len(), 1, "the echo must not notify twice");

    state.apply_realtime_post(system_post("system", "a", 50, "system_join_channel"), false);
    assert!(state.take_pending_notifications().is_empty());

    state.apply_realtime_post(
        system_post("header", "a", 60, "system_header_change"),
        false,
    );
    assert!(state.take_pending_notifications().is_empty());
}

#[test]
fn the_notification_queue_is_bounded() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    for index in 0..(MAX_PENDING_NOTIFICATIONS + 10) {
        let mut mentioning = post(&format!("p{index}"), "a", 100 + index as i64);
        mentioning.message = "hi @alice".to_owned().into();
        state.apply_realtime_post(mentioning, false);
    }
    assert_eq!(
        state.take_pending_notifications().len(),
        MAX_PENDING_NOTIFICATIONS
    );
}

#[test]
fn direct_tab_count_includes_group_conversations_for_top_level_messages() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("team", 10)]);
    state.set_direct_channels(vec![direct_channel("dm", 5), group_channel("gm", 5)]);
    state.unread.unread.insert(
        "gm".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    assert_eq!(state.unread_counts(), (0, 1, 0));

    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );
    assert_eq!(state.unread_counts(), (0, 2, 0));
}

#[test]
fn tray_counts_unread_followed_threads() {
    let mut state = state_with_channels();

    state.apply_event(unread_with_thread(true));
    assert!(state.tray_status().has_unread());
    state.apply_event(unread_with_thread(false));
    assert!(!state.tray_status().has_unread());

    state.threads.tray_signal = TraySignal::Unknown;
    state.threads.threads = vec![user_thread("root", "a", 2)];
    state.threads.threads[0].unread_replies = 1;
    let status = state.tray_status();
    assert_eq!(status.badge_count, 0);
    assert!(status.other_unread);

    state.threads.threads = vec![user_thread("root", "dm", 2)];
    state.threads.threads[0].unread_replies = 1;
    let status = state.tray_status();
    assert_eq!(status.badge_count, 1);
    assert!(!status.other_unread);

    state.apply_event(unread_with_thread(false));
    assert!(!state.tray_status().has_unread());
}
#[test]
fn direct_thread_reply_does_not_mark_direct_chat_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let mut direct_reply = reply("r", "root", 30);
    direct_reply.channel_id = "dm".to_owned().into();
    state.apply_realtime_post(direct_reply, false);
    assert!(state.unread_for("dm").is_none());
    assert_eq!(state.unread_counts().1, 0);
    assert!(!state.tray_status().has_unread());
}
#[test]
fn group_thread_replies_do_not_mark_group_chat_unread() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_direct_channels(vec![group_channel("gm", 5)]);
    let mut group_reply = reply("r", "root", 30);
    group_reply.channel_id = "gm".to_owned().into();

    state.apply_realtime_post(group_reply, false);

    assert!(state.unread_for("gm").is_none());
    assert_eq!(state.unread_counts().1, 0);
    assert!(!state.tray_status().has_unread());
}

#[test]
fn opening_a_channel_targets_the_first_unread_post() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![
        post("p10", "a", 10),
        post("p20", "a", 20),
        post("p30", "a", 30),
        post("p40", "a", 40),
    ];
    state.posts.can_load_older = true;
    assert_eq!(
        state.channel_unread_target(25, false),
        UnreadScrollTarget::Post("p30".to_owned())
    );
    assert_eq!(
        state.channel_unread_target(40, false),
        UnreadScrollTarget::None
    );
}

#[test]
fn a_fully_unread_page_asks_for_older_history_once_more_is_available() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10), post("p20", "a", 20)];
    state.posts.can_load_older = true;
    assert_eq!(
        state.channel_unread_target(5, false),
        UnreadScrollTarget::OlderHistory
    );

    state.posts.can_load_older = false;
    assert_eq!(
        state.channel_unread_target(5, false),
        UnreadScrollTarget::Post("p10".to_owned())
    );
}

#[test]
fn hidden_join_leave_posts_are_skipped_when_choosing_the_unread_target() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![
        system_post("join", "a", 20, "system_join_channel"),
        post("message", "a", 30),
    ];
    state.posts.can_load_older = false;

    assert_eq!(
        state.channel_unread_target(10, false),
        UnreadScrollTarget::Post("join".to_owned())
    );
    assert_eq!(
        state.channel_unread_target(10, true),
        UnreadScrollTarget::Post("message".to_owned())
    );
}

#[test]
fn applying_an_unread_window_anchors_the_first_unread_post() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("latest", "a", 100)];
    state.posts.open_at_unread = true;
    state.begin_unread_window();
    assert!(!state.posts.latest_loaded);

    state.apply_unread_window(
        vec![
            post("p40", "a", 40),
            post("p50", "a", 50),
            post("p100", "a", 100),
        ],
        45,
        false,
    );

    assert_eq!(state.posts.scroll_anchor_post_id.as_deref(), Some("p50"));
    assert!(!state.posts.viewing_latest_messages);
    assert!(!state.posts.jump_to_latest);
    assert!(!state.posts.open_at_unread);
    assert!(state.posts.latest_loaded);
}

#[test]
fn an_unread_window_that_does_not_reach_the_latest_keeps_it_unloaded() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("latest", "a", 100)];
    state.posts.open_at_unread = true;
    state.begin_unread_window();

    state.apply_unread_window(vec![post("p40", "a", 40), post("p50", "a", 50)], 45, false);

    assert!(!state.posts.latest_loaded);
    assert_eq!(state.posts.scroll_anchor_post_id.as_deref(), Some("p50"));
}

#[test]
fn opening_a_thread_records_the_server_read_marker_and_unread_state() {
    let mut state = state_with_channels();
    let mut thread = user_thread("root", "a", 30);
    thread.last_viewed_at = 20;
    state.select_thread(thread);

    assert_eq!(state.thread.thread_last_viewed_at, 20);
    assert!(state.thread.thread_open_at_unread);

    state.thread.thread_posts = vec![reply("r20", "root", 20), reply("r30", "root", 30)];
    state.thread.can_load_older_thread = false;
    assert_eq!(
        state.thread_unread_target(20, false),
        UnreadScrollTarget::Post("r30".to_owned())
    );

    state.thread.thread_open_at_unread = true;
    state.thread.thread_posts = vec![reply("r30", "root", 30), reply("r40", "root", 40)];
    state.thread.can_load_older_thread = true;
    assert_eq!(
        state.thread_unread_target(20, false),
        UnreadScrollTarget::OlderHistory
    );
}

#[test]
fn closing_a_thread_clears_the_unread_scroll_state() {
    let mut state = state_with_channels();
    let mut thread = user_thread("root", "a", 30);
    thread.last_viewed_at = 20;
    state.select_thread(thread);
    state.close_thread();

    assert!(!state.thread.thread_open_at_unread);
    assert_eq!(state.thread.thread_last_viewed_at, 0);
}

#[test]
fn unread_refresh_does_not_mark_read_while_opening_at_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10), post("p20", "a", 20)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.window_active = true;
    state.posts.open_at_unread = true;

    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 5,
            ..ChannelUnread::default()
        },
    );
    let actions = state.apply_event(UiEvent::UnreadRefreshed {
        generation: state.unread_generation,
        result: Ok(snapshot),
    });
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::MarkChannelRead { .. })),
        "the read marker must wait for the unread scroll to resolve"
    );

    state.posts.open_at_unread = false;
    state.posts.seen_unread_id = Some("p20".to_owned());
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 5,
            ..ChannelUnread::default()
        },
    );
    let actions = state.apply_event(UiEvent::UnreadRefreshed {
        generation: state.unread_generation,
        result: Ok(snapshot),
    });
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, Action::MarkChannelRead { .. }))
    );
}

#[test]
fn channel_read_waits_for_the_last_unread_root_to_be_seen() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![
        post("p10", "a", 10),
        post("p20", "a", 20),
        post("p30", "a", 30),
    ];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.window_active = true;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 2,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );

    assert!(state.mark_current_channel_read().is_none());
    state.posts.seen_unread_id = Some("p20".to_owned());
    assert!(state.mark_current_channel_read().is_none());
    state.posts.seen_unread_id = Some("p30".to_owned());
    assert!(matches!(
        state.mark_current_channel_read(),
        Some(Action::MarkChannelRead { .. })
    ));
}

#[test]
fn a_new_unread_root_resets_the_seen_state() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10), post("p20", "a", 20)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.window_active = true;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );
    state.posts.seen_unread_id = Some("p20".to_owned());
    assert!(state.mark_current_channel_read().is_some());
    state.unread.pending_read_channels.clear();
    state.unread.last_read_request_at.clear();

    state.posts.posts.push(post("p30", "a", 30));
    state.unread.unread.get_mut("a").unwrap().msg_count = 2;
    assert!(state.mark_current_channel_read().is_none());
}

#[test]
fn thread_read_waits_for_the_last_unread_reply_to_be_seen() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("a".to_owned());
    state.thread.thread_posts = vec![reply("r20", "root", 20), reply("r30", "root", 30)];
    state.thread.thread_last_viewed_at = 20;
    state.thread.thread_viewing_latest = true;
    state.window_active = true;

    assert!(state.mark_current_thread_read().is_none());
    state.thread.thread_seen_unread_id = Some("r30".to_owned());
    assert!(matches!(
        state.mark_current_thread_read(),
        Some(Action::MarkThreadRead { .. })
    ));
}

#[test]
fn tray_is_personal_for_mentions_in_channels_and_threads() {
    let mut state = state_with_channels();
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    assert!(state.tray_status().badge_count > 0);

    state.unread.unread.clear();
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.threads.threads[0].unread_mentions = 1;
    state.threads.tray_signal = TraySignal::Unknown;
    assert!(state.tray_status().badge_count > 0);
}

#[test]
fn cancelling_the_unread_window_can_keep_the_current_scroll_position() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("p10", "a", 10)];
    state.posts.latest_loaded = true;
    state.posts.open_at_unread = true;
    state.begin_unread_window();

    state.cancel_unread_window(false);

    assert!(state.posts.latest_loaded);
    assert!(!state.posts.viewing_latest_messages);
    assert!(!state.posts.jump_to_latest);
}

#[test]
fn thread_marked_read_advances_the_viewed_marker() {
    let mut state = state_with_channels();
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_last_viewed_at = 10;
    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "root".to_owned(),
        timestamp: 20,
    });
    assert_eq!(state.thread.thread_last_viewed_at, 20);
}

#[test]
fn unread_snapshot_keeps_unread_until_the_last_root_is_seen() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10), post("p20", "a", 20)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.window_active = true;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );

    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread_for("a").is_some());

    state.posts.seen_unread_id = Some("p20".to_owned());
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread_for("a").is_none());
}

#[test]
fn realtime_posts_count_while_the_unread_scroll_is_pending() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.posts.open_at_unread = true;
    state.window_active = true;

    state.apply_realtime_post(post("p20", "a", 20), false);

    let unread = state.unread_for("a").unwrap();
    assert_eq!(unread.msg_count, 1);
}

#[test]
fn post_edit_updates_attachment_props() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("p", "a", 10)];
    let mut edited = post("p", "a", 10);
    edited.edit_at = 5;
    edited
        .props
        .attachments
        .push(crate::mattermost::MessageAttachment {
            text: "new attachment text".to_owned().into(),
            ..Default::default()
        });
    state.apply_post_edit(&edited);
    assert_eq!(state.posts.posts[0].props.attachments.len(), 1);
    assert_eq!(
        state.posts.posts[0].props.attachments[0].text.as_str(),
        "new attachment text"
    );
}

#[test]
fn group_thread_reply_does_not_move_the_conversation_to_the_top() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_direct_channels(vec![direct_channel("dm", 20), group_channel("gm", 5)]);
    let mut group_reply = reply("r", "root", 30);
    group_reply.channel_id = "gm".to_owned().into();

    state.apply_realtime_post(group_reply, false);

    assert_eq!(state.direct_channels[0].id, "dm");
}

#[test]
fn read_direct_thread_reply_does_not_mark_the_dm_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("dm".to_owned());
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_viewing_latest = true;
    let mut direct_reply = reply("r", "root", 30);
    direct_reply.channel_id = "dm".to_owned().into();
    state.apply_realtime_post(direct_reply, false);
    assert!(state.unread_for("dm").is_none());
}

#[test]
fn muted_channels_ignore_realtime_messages_but_keep_mentions() {
    let mut state = state_with_channels();
    state.unread.muted.insert("a".to_owned());
    state.apply_realtime_post(post("p", "a", 30), false);
    assert!(state.unread_for("a").is_none());

    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    assert!(state.unread_for("a").unwrap().is_unread());
    assert_eq!(state.unread_counts().0, 1);
}
#[test]
fn muted_direct_channels_ignore_realtime_replies() {
    let mut state = state_with_channels();
    state.unread.muted.insert("dm".to_owned());
    let mut direct_reply = reply("r", "root", 30);
    direct_reply.channel_id = "dm".to_owned().into();
    state.apply_realtime_post(direct_reply, false);
    assert!(state.unread_for("dm").is_none());
}
#[test]
fn muted_threads_are_counted_only_when_mentioned() {
    let mut state = state_with_channels();
    state.unread.muted.insert("a".to_owned());
    state.threads.threads = vec![user_thread("root", "a", 10)];
    state.threads.tray_signal = TraySignal::Unknown;
    assert_eq!(state.unread_counts().2, 0);
    assert!(!state.tray_status().has_unread());

    state.threads.threads[0].unread_mentions = 1;
    assert_eq!(state.unread_counts().2, 1);
    assert!(state.tray_status().has_unread());
}
#[test]
fn unread_snapshot_replaces_the_muted_channel_set() {
    let mut state = state_with_channels();
    let mut snapshot = UnreadSnapshot::default();
    snapshot.muted.insert("a".to_owned());
    state.apply_unread_snapshot(snapshot);
    assert!(state.is_channel_muted("a"));
    assert!(!state.is_channel_muted("b"));

    state.apply_unread_snapshot(UnreadSnapshot::default());
    assert!(!state.is_channel_muted("a"));
}
#[test]
fn late_read_mark_does_not_clear_another_channels_new_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("b".to_owned());
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            ..ChannelUnread::default()
        },
    );

    state.apply_event(UiEvent::ReadMarkSucceeded {
        channel_id: "a".to_owned(),
        post_id: "p".to_owned(),
        create_at: 50,
    });

    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}

#[test]
fn successful_mute_clears_message_badges_and_refreshes_unread_state() {
    let mut state = state_with_channels();
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 4,
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    state.unread.pending_mute.insert("a".to_owned());
    let actions = state.apply_event(UiEvent::ChannelMuteUpdated {
        channel_id: "a".to_owned(),
        muted: true,
        result: Ok(()),
    });
    assert!(state.is_channel_muted("a"));
    assert!(state.unread.pending_mute.is_empty());
    assert_eq!(state.unread_for("a").unwrap().msg_count, 0);
    assert_eq!(state.unread_for("a").unwrap().mention_count, 1);
    assert!(actions.contains(&Action::RefreshUnread));
    assert!(actions.contains(&Action::RefreshThreads));
}
#[test]
fn jumping_to_a_post_puts_the_target_first_and_focuses_it() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let (data_generation, jump_generation) = state.begin_jump_to_post("a").unwrap();
    let actions = state.apply_post_window(
        data_generation,
        jump_generation,
        "a",
        "target",
        Ok(PostWindow {
            target: post("target", "a", 20),
            newer: vec![post("new", "a", 30)],
        }),
    );
    assert!(actions.is_empty());
    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["target", "new"]
    );
    assert!(!state.posts.latest_loaded);
    assert!(!state.posts.viewing_latest_messages);
    assert!(!state.posts.jump_to_latest);
    assert!(state.posts.can_load_older);
    assert_eq!(state.posts.focus_post_id.as_deref(), Some("target"));
    assert_eq!(state.posts.scroll_anchor_post_id.as_deref(), Some("target"));
}
#[test]
fn focusing_a_loaded_post_leaves_latest_view_and_anchors_to_it() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("old", "a", 10), post("new", "a", 20)];
    state.posts.viewing_latest_messages = true;
    state.posts.jump_to_latest = true;

    assert!(state.focus_loaded_post("a", "old"));

    assert!(!state.posts.viewing_latest_messages);
    assert!(!state.posts.jump_to_latest);
    assert_eq!(state.posts.focus_post_id.as_deref(), Some("old"));
    assert_eq!(state.posts.scroll_anchor_post_id.as_deref(), Some("old"));
}

#[test]
fn stale_jump_results_do_not_replace_the_visible_history() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let (data_generation, jump_generation) = state.begin_jump_to_post("a").unwrap();
    state.apply_post_window(
        data_generation,
        jump_generation.wrapping_add(1),
        "a",
        "target",
        Ok(PostWindow {
            target: post("target", "a", 20),
            newer: Vec::new(),
        }),
    );
    assert!(state.posts.posts.is_empty());
    assert!(state.posts.latest_loaded);
}
#[test]
fn jumping_to_a_post_invalidates_an_in_flight_refresh() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("base", "a", 10)];
    let (data_generation, refresh_generation) = state.begin_refresh_posts();
    state.begin_jump_to_post("a").unwrap();

    state.apply_event(UiEvent::PostsRefreshed {
        data_generation,
        refresh_generation,
        result: Ok(PostsPage {
            posts: vec![post("refreshed", "a", 20)],
            has_older: false,
        }),
    });

    assert_eq!(state.posts.posts[0].id, "base");
    assert!(!state.posts.posts.iter().any(|post| post.id == "refreshed"));
}

#[test]
fn a_second_jump_invalidates_the_first_result() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let (_, first_jump) = state.begin_jump_to_post("a").unwrap();
    let (data_generation, second_jump) = state.begin_jump_to_post("a").unwrap();
    assert_ne!(first_jump, second_jump);

    state.apply_event(UiEvent::PostWindowLoaded {
        data_generation,
        jump_generation: first_jump,
        channel_id: "a".to_owned(),
        post_id: "target".to_owned(),
        result: Ok(PostWindow {
            target: post("target", "a", 20),
            newer: Vec::new(),
        }),
    });

    assert!(state.posts.posts.is_empty());
    assert_eq!(state.posts.focus_post_id, None);
}

#[test]
fn realtime_roots_are_not_inserted_into_a_jump_window() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.latest_loaded = false;
    state.posts.viewing_latest_messages = false;
    state.apply_realtime_post(post("new", "a", 30), false);
    assert!(state.posts.posts.is_empty());
    assert!(state.unread_for("a").is_some());
}
#[test]
fn own_post_in_a_jump_window_reloads_the_latest_page() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.latest_loaded = false;
    let actions = state.apply_event(UiEvent::PostSent(
        Ok(post("new", "a", 30)),
        "message".to_owned(),
        "composer".to_owned(),
        Vec::new(),
    ));
    assert!(state.posts.posts.is_empty());
    assert!(actions.contains(&Action::LoadLatestPosts("a".to_owned())));
}
#[test]
fn pinned_posts_are_sorted_newest_first() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.begin_pinned_load("a").unwrap();
    let actions = state.apply_pinned_posts(
        generation,
        "a",
        Ok(vec![post("old", "a", 10), post("new", "a", 20)]),
    );
    assert!(actions.is_empty());
    assert!(!state.pinned.open);
    assert!(state.pinned.loaded);
    assert_eq!(state.pinned.channel_id.as_deref(), Some("a"));
    assert_eq!(
        state
            .pinned
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["new", "old"]
    );
}
#[test]
fn empty_pinned_list_hides_the_panel_but_remembers_the_result() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.pinned.open = true;
    let generation = state.begin_pinned_load("a").unwrap();
    let actions = state.apply_pinned_posts(generation, "a", Ok(Vec::new()));
    assert!(actions.is_empty());
    assert!(!state.pinned.open);
    assert!(state.pinned.loaded);
    assert!(state.pinned.posts.is_empty());
}
#[test]
fn hiding_pinned_keeps_loaded_metadata_for_the_header_button() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.pinned.open = true;
    let generation = state.begin_pinned_load("a").unwrap();
    state.apply_pinned_posts(generation, "a", Ok(vec![post("pinned", "a", 10)]));
    state.hide_pinned();
    assert!(!state.pinned.open);
    assert!(state.pinned.loaded);
    assert_eq!(state.pinned.posts.len(), 1);
}
#[test]
fn switching_channels_clears_pinned_metadata_until_it_is_reloaded() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.pinned.open = true;
    state.pinned.loaded = true;
    state.pinned.channel_id = Some("a".to_owned());
    state.pinned.posts = vec![post("pinned", "a", 10)];
    state.prepare_load_posts("b".to_owned());
    assert!(state.pinned.open);
    assert!(!state.pinned.loaded);
    assert!(state.pinned.posts.is_empty());
    assert_eq!(state.pinned.channel_id.as_deref(), Some("b"));
}
#[test]
fn unpinning_updates_loaded_posts_and_refreshes_the_pinned_list() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![Post {
        is_pinned: true,
        ..post("pinned", "a", 10)
    }];
    state.pinned.open = true;
    state.pinned.channel_id = Some("a".to_owned());
    state.pinned.posts = vec![Post {
        is_pinned: true,
        ..post("pinned", "a", 10)
    }];
    assert!(state.begin_post_pin("pinned"));
    let actions = state.apply_event(UiEvent::PostPinUpdated {
        channel_id: "a".to_owned(),
        post_id: "pinned".to_owned(),
        pinned: false,
        result: Ok(()),
    });
    assert!(!state.posts.posts[0].is_pinned);
    assert!(state.pinned.posts.is_empty());
    assert!(actions.contains(&Action::LoadPinned {
        channel_id: "a".to_owned()
    }));
}
#[test]
fn channel_members_are_sorted_and_deduplicated() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.members.open = true;
    let generation = state.begin_members_load("a").unwrap();
    let actions = state.apply_members(
        generation,
        "a",
        Ok(vec![
            mention_user("u2", "Zoe"),
            mention_user("u1", "Alice"),
            mention_user("u1", "Alice"),
        ]),
    );
    assert!(actions.is_empty());
    assert!(state.members.loaded);
    assert!(!state.members.loading);
    assert_eq!(
        state
            .members
            .members
            .iter()
            .map(|member| member.id.as_str())
            .collect::<Vec<_>>(),
        vec!["u1", "u2"]
    );
}
#[test]
fn member_order_uses_the_chat_author_name_priority() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.begin_members_load("a").unwrap();
    let alpha = MentionUser {
        id: "u1".to_owned(),
        username: "zed".to_owned(),
        display_name: "Alpha".to_owned(),
        first_name: String::new(),
        last_name: String::new(),
        nickname: "Alpha".to_owned(),
    };
    let beta = MentionUser {
        id: "u2".to_owned(),
        username: "beta".to_owned(),
        display_name: "Zulu".to_owned(),
        first_name: String::new(),
        last_name: String::new(),
        nickname: "Zulu".to_owned(),
    };
    state.apply_members(generation, "a", Ok(vec![alpha, beta]));
    assert_eq!(
        state
            .members
            .members
            .iter()
            .map(MentionUser::full_name)
            .collect::<Vec<_>>(),
        vec!["beta", "zed"]
    );
}
#[test]
fn added_members_are_merged_sorted_and_deduplicated() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.members.open = true;
    let generation = state.begin_members_load("a").unwrap();
    state.apply_members(generation, "a", Ok(vec![mention_user("u2", "Zoe")]));
    state.apply_added_members(
        "a",
        vec![mention_user("u1", "Alice"), mention_user("u2", "Zoe")],
    );
    assert_eq!(
        state
            .members
            .members
            .iter()
            .map(|member| member.id.as_str())
            .collect::<Vec<_>>(),
        vec!["u1", "u2"]
    );

    state.apply_added_members("b", vec![mention_user("u3", "Bob")]);
    assert_eq!(state.members.members.len(), 2);
}
#[test]
fn members_for_a_channel_that_is_no_longer_selected_are_ignored() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.members.open = true;
    let generation = state.begin_members_load("a").unwrap();
    state.prepare_load_posts("b".to_owned());
    let actions = state.apply_members(generation, "a", Ok(vec![mention_user("u1", "Alice")]));
    assert!(actions.is_empty());
    assert!(state.members.members.is_empty());
    assert!(!state.members.loading);
}
#[test]
fn switching_channels_clears_the_member_list() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.members.open = true;
    state.members.channel_id = Some("a".to_owned());
    state.members.loaded = true;
    state.members.members = vec![mention_user("u1", "Alice")];
    state.prepare_load_posts("b".to_owned());
    assert!(state.members.open);
    assert!(!state.members.loaded);
    assert!(state.members.members.is_empty());
    assert_eq!(state.members.channel_id.as_deref(), Some("b"));
}
#[test]
fn switching_teams_closes_the_member_panel() {
    let mut state = state_with_channels();
    state.members.open = true;
    state.members.members = vec![mention_user("u1", "Alice")];
    state.prepare_load_channels("team".to_owned());
    assert!(!state.members.open);
    assert!(state.members.members.is_empty());
}
#[test]
fn reading_direct_thread_clears_only_the_thread_without_altering_channel_unread() {
    let mut state = state_with_channels();
    state.window_active = true;
    state.set_direct_channels(vec![direct_channel("dm", 50)]);
    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    let mut thread = user_thread("root", "dm", 30);
    thread.unread_replies = 2;
    thread.unread_mentions = 1;
    state.threads.threads = vec![thread.clone()];
    state.select_thread(thread);
    state.thread.thread_open_at_unread = false;

    state.mark_current_thread_read();
    assert_eq!(state.unread_for("dm").unwrap().msg_count, 2);
    assert_eq!(state.unread_for("dm").unwrap().mention_count, 1);

    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "root".to_owned(),
        timestamp: 30,
    });
    assert!(!state.threads.threads[0].is_unread());
    assert_eq!(state.unread_for("dm").unwrap().msg_count, 2);
    assert_eq!(state.unread_for("dm").unwrap().mention_count, 1);
    assert_eq!(state.unread_counts(), (0, 1, 0));
}
#[test]
fn loaded_system_join_leave_is_dropped_from_unread_count() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.viewing_latest_messages = false;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 5,
            mention_count: 0,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );

    state.posts.posts = vec![
        post("regular", "a", 11),
        system_post("join", "a", 12, "system_join_channel"),
        system_post("leave", "a", 13, "system_leave_channel"),
        system_post("old_join", "a", 9, "system_join_channel"),
    ];
    state.drop_membership_system_posts_from_unread("a");
    state.drop_membership_system_posts_from_unread("a");
    let unread = state.unread_for("a").unwrap();
    assert_eq!(unread.msg_count, 3);
    assert!(unread.membership_filtered);
    assert!(unread.is_unread());
}
#[test]
fn snapshot_filtered_system_posts_are_not_subtracted_twice() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.viewing_latest_messages = false;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 10,
            membership_filtered: true,
            ..ChannelUnread::default()
        },
    );
    state.posts.posts = vec![
        post("regular", "a", 11),
        system_post("join", "a", 12, "system_join_channel"),
    ];
    state.drop_membership_system_posts_from_unread("a");
    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}
#[test]
fn realtime_reply_in_inactive_channel_does_not_mark_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let mut reply = reply("r", "root", 30);
    reply.channel_id = "b".to_owned().into();
    state.apply_realtime_post(reply, false);
    assert!(state.unread_for("b").is_none());
}
#[test]
fn realtime_echo_of_an_existing_post_does_not_mark_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());

    state.apply_realtime_post(post("existing", "b", 20), false);
    assert!(state.unread_for("b").is_none());

    state.apply_realtime_post(post("new", "b", 21), false);
    assert_eq!(state.unread_for("b").unwrap().msg_count, 1);
}
#[test]
fn edited_post_replaces_existing_text_without_marking_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 1)];
    let mut edited = post("p", "a", 1);
    edited.message = "edited".to_owned().into();
    state.apply_realtime_post(edited, true);
    assert_eq!(state.posts.posts[0].message, "edited");
    assert!(state.unread_for("a").is_none());
}
#[test]
fn realtime_reply_is_added_to_open_thread_and_updates_count() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("root", "a", 1)];
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_generation = 1;
    state.apply_realtime_post(reply("r", "root", 2), false);
    assert_eq!(state.thread.thread_posts.len(), 1);
    assert_eq!(state.posts.posts[0].reply_count, 1);
}
#[test]
fn realtime_reply_updates_root_count_when_thread_is_closed() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("root", "a", 1)];
    state.apply_realtime_post(reply("r", "root", 2), false);
    assert!(state.thread.thread_posts.is_empty());
    assert_eq!(state.posts.posts[0].reply_count, 1);
}
#[test]
fn root_post_in_the_open_thread_channel_is_still_unread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.select_thread(user_thread("root", "a", 2));
    assert!(state.thread.selected_thread.is_some());
    state.apply_realtime_post(post("new", "a", 30), false);
    assert_eq!(
        state.unread_for("a").map(|unread| unread.msg_count),
        Some(1)
    );
}
#[test]
fn unread_snapshot_keeps_the_selected_channel_while_a_thread_is_open() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.select_thread(user_thread("root", "a", 2));
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 0,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread_for("a").is_some());
}
#[test]
fn realtime_reply_updates_the_open_thread_root_count() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.select_thread(user_thread("root", "a", 2));
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|root| root.reply_count),
        Some(2)
    );
    state.apply_realtime_post(reply("r", "root", 3), false);
    assert_eq!(state.thread.thread_posts.len(), 1);
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|root| root.reply_count),
        Some(3)
    );
    state.apply_event(UiEvent::PostDeleted {
        post_id: "r".to_owned(),
        channel_id: "a".to_owned(),
        root_id: None,
    });
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|root| root.reply_count),
        Some(2)
    );
}
#[test]
fn edited_thread_root_updates_the_open_thread_copy() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.select_thread(user_thread("root", "a", 2));
    state.threads.threads = vec![user_thread("root", "a", 2)];
    let mut edited = user_thread("root", "a", 2).post;
    edited.message = "edited".to_owned().into();
    state.apply_realtime_post(edited, true);
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|root| root.message.as_str()),
        Some("edited")
    );
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|root| root.reply_count),
        Some(2)
    );
    assert_eq!(state.threads.threads[0].post.message, "edited");
}
#[test]
fn editing_a_post_updates_every_loaded_copy_and_keeps_the_reply_count() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let mut root = post("root", "a", 10);
    root.reply_count = 3;
    state.posts.posts = vec![root.clone()];
    state.thread.thread_posts = vec![reply("reply", "root", 11)];
    state.thread.thread_root_post = Some(root.clone());
    state.pinned.channel_id = Some("a".to_owned());
    state.pinned.posts = vec![root.clone()];
    state.threads.threads = vec![user_thread("root", "a", 11)];

    let edited = Post {
        message: "edited".to_owned().into(),
        edit_at: 50,
        ..root
    };
    state.apply_post_edit(&edited);

    assert_eq!(state.posts.posts[0].message, "edited");
    assert_eq!(state.posts.posts[0].edit_at, 50);
    assert_eq!(state.posts.posts[0].reply_count, 3);
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|root| (root.message.as_str(), root.reply_count)),
        Some(("edited", 3))
    );
    assert_eq!(state.pinned.posts[0].message, "edited");
    assert_eq!(state.threads.threads[0].post.message, "edited");
    assert_eq!(state.thread.thread_posts[0].message, "reply");
}
#[test]
fn the_root_of_a_reply_is_found_across_the_loaded_views() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![reply("reply", "root", 11)];

    assert_eq!(state.post_root_id("reply"), Some("root".to_owned()));
    assert_eq!(state.post_root_id("missing"), None);

    state.posts.posts = vec![post("root", "a", 10)];

    assert_eq!(state.post_root_id("root"), None);
}
#[test]
fn an_older_edit_does_not_replace_newer_text() {
    let mut state = state_with_channels();
    state.posts.posts = vec![Post {
        message: "newer".to_owned().into(),
        edit_at: 50,
        ..post("p", "a", 10)
    }];

    state.apply_post_edit(&Post {
        message: "older".to_owned().into(),
        edit_at: 40,
        ..post("p", "a", 10)
    });

    assert_eq!(state.posts.posts[0].message, "newer");
    assert_eq!(state.posts.posts[0].edit_at, 50);
}
#[test]
fn own_realtime_post_does_not_mark_a_channel_unread() {
    let mut state = state_with_channels();
    state.api = Some(
        ApiClient::new("https://chat.example.org")
            .unwrap()
            .with_user_id_for_test("user"),
    );
    state.selected_channel = Some("a".to_owned());
    state.apply_realtime_post(post("new", "b", 30), false);
    assert!(state.unread_for("b").is_none());
}
#[test]
fn realtime_reconnect_refreshes_navigation_before_unread() {
    let mut state = state_with_channels();
    state.selected_team = Some("team".to_owned());
    let actions = state.apply_event(UiEvent::WebSocketConnected { reconnect: true });
    assert_eq!(actions[0], Action::RefreshNavigation);
    assert_eq!(actions[1], Action::RefreshThreads);
    assert!(!actions.contains(&Action::RefreshUnread));
}
#[test]
fn deleting_thread_root_closes_the_thread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("root", "a", 1)];
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_posts = vec![reply("r", "root", 2)];
    state.threads.threads = vec![user_thread("root", "a", 2)];
    state.apply_event(UiEvent::PostDeleted {
        post_id: "root".to_owned(),
        channel_id: "a".to_owned(),
        root_id: None,
    });
    assert!(state.thread.selected_thread.is_none());
    assert!(state.thread.thread_posts.is_empty());
    assert!(state.posts.posts.is_empty());
    assert!(state.threads.threads.is_empty());
}
#[test]
fn deleting_a_reply_decrements_its_root_from_the_event() {
    let mut state = state_with_channels();
    let mut root = post("root", "a", 1);
    root.reply_count = 2;
    state.posts.posts = vec![root];

    state.apply_event(UiEvent::PostDeleted {
        post_id: "reply".to_owned(),
        channel_id: "a".to_owned(),
        root_id: Some("root".to_owned()),
    });

    assert_eq!(state.posts.posts[0].reply_count, 1);
}

#[test]
fn duplicate_reply_deletion_does_not_decrement_the_root_twice() {
    let mut state = state_with_channels();
    let mut root = post("root", "a", 1);
    root.reply_count = 2;
    state.posts.posts = vec![root];
    state.thread.thread_posts = vec![reply("reply", "root", 2)];

    for _ in 0..2 {
        state.apply_event(UiEvent::PostDeleted {
            post_id: "reply".to_owned(),
            channel_id: "a".to_owned(),
            root_id: Some("root".to_owned()),
        });
    }

    assert_eq!(state.posts.posts[0].reply_count, 1);
}

#[test]
fn own_reply_updates_the_root_once_when_the_thread_closed_before_the_response() {
    let mut state = state_with_channels();
    let mut root = post("root", "a", 1);
    root.reply_count = 1;
    state.posts.posts = vec![root];
    state.selected_channel = Some("a".to_owned());
    state.thread.selected_thread = Some("root".to_owned());

    state.apply_own_post(reply("r", "root", 2));
    assert_eq!(state.posts.posts[0].reply_count, 2);

    state.close_thread();
    state.apply_own_post(reply("r2", "root", 3));
    assert_eq!(state.posts.posts[0].reply_count, 3);

    state.apply_realtime_post(reply("r2", "root", 3), false);
    assert_eq!(state.posts.posts[0].reply_count, 3);
}

#[test]
fn duplicate_realtime_reply_events_do_not_increment_the_root_twice() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let root = post("root", "a", 1);
    state.posts.posts = vec![root];

    state.apply_realtime_post(reply("r", "root", 2), false);
    state.apply_realtime_post(reply("r", "root", 2), false);

    assert_eq!(state.posts.posts[0].reply_count, 1);
}

#[test]
fn own_post_in_another_channel_does_not_clear_the_visible_draft() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.draft = "hello".to_owned();
    state.apply_event(UiEvent::PostSent(
        Ok(post("p", "b", 1)),
        "hello".to_owned(),
        String::new(),
        Vec::new(),
    ));
    assert!(state.posts.posts.is_empty());
    assert_eq!(state.draft, "hello");
}
#[test]
fn own_post_in_the_selected_channel_clears_the_draft() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.draft = "hello".to_owned();
    state.apply_event(UiEvent::PostSent(
        Ok(post("p", "a", 1)),
        "hello".to_owned(),
        String::new(),
        Vec::new(),
    ));
    assert_eq!(state.posts.posts.len(), 1);
    assert!(state.draft.is_empty());
}
#[test]
fn text_typed_while_sending_is_not_cleared_by_the_response() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.draft = "next message".to_owned();
    state.apply_event(UiEvent::PostSent(
        Ok(post("p", "a", 1)),
        "sent message".to_owned(),
        String::new(),
        Vec::new(),
    ));
    assert_eq!(state.draft, "next message");
}
#[test]
fn saved_draft_typed_after_sending_is_not_removed_by_the_response() {
    let mut state = state_with_channels();
    state.selected_channel = Some("b".to_owned());
    state
        .drafts
        .insert("a".to_owned(), "edited after sending".to_owned());
    state.apply_event(UiEvent::PostSent(
        Ok(post("p", "a", 1)),
        "sent message".to_owned(),
        String::new(),
        Vec::new(),
    ));
    assert_eq!(
        state.drafts.get("a").map(String::as_str),
        Some("edited after sending")
    );
}
#[test]
fn own_reply_clears_thread_draft_and_updates_reply_count() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("root", "a", 1)];
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_draft = "reply".to_owned();
    state.apply_event(UiEvent::PostSent(
        Ok(reply("r", "root", 2)),
        "reply".to_owned(),
        String::new(),
        Vec::new(),
    ));
    assert!(state.thread.thread_draft.is_empty());
    assert_eq!(state.thread.thread_posts.len(), 1);
    assert_eq!(state.posts.posts[0].reply_count, 1);
}
#[test]
fn failed_read_mark_is_not_retried_for_the_same_post() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 1)];
    state.unread.pending_read_channels.insert("a".to_owned());
    state.apply_event(UiEvent::ReadMarkFailed {
        channel_id: "a".to_owned(),
        error: ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "temporary failure".to_owned(),
        },
    });
    assert!(
        state
            .notice_text()
            .is_some_and(|text| text.contains("temporary failure"))
    );
    assert!(state.mark_current_channel_read().is_none());
}
#[test]
fn read_mark_success_clears_unread_and_sets_divider_timestamp() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 50)];
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            mention_count: 1,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );
    state.apply_event(UiEvent::ReadMarkSucceeded {
        channel_id: "a".to_owned(),
        post_id: "p".to_owned(),
        create_at: 50,
    });
    assert!(state.unread_for("a").is_none());
    assert_eq!(
        state
            .unread
            .last_read_post_by_channel
            .get("a")
            .map(String::as_str),
        Some("p")
    );
}

#[test]
fn late_read_mark_success_keeps_unread_posts_received_after_the_mark() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 50)];
    state.unread.pending_read_channels.insert("a".to_owned());
    state.window_active = false;

    state.apply_realtime_post(post("new", "a", 60), false);
    state.apply_event(UiEvent::ReadMarkSucceeded {
        channel_id: "a".to_owned(),
        post_id: "p".to_owned(),
        create_at: 50,
    });

    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}

fn team(id: &str, name: &str) -> Team {
    Team {
        id: id.to_owned(),
        display_name: name.to_owned(),
        name: name.to_owned(),
    }
}
#[test]
fn login_opens_the_saved_team_when_the_user_still_belongs_to_it() {
    let mut state = AppState::new(String::new(), String::new());
    state.preferred_team_id = "b".to_owned();
    let data = LoginData {
        api: ApiClient::new("https://chat.example.org").unwrap(),
        teams: vec![team("a", "alpha"), team("b", "beta")],
        direct_channels: Vec::new(),
    };
    let generation = state.login_generation;
    let actions = state.apply_event(UiEvent::LoggedIn {
        generation,
        result: Ok(data),
    });
    assert_eq!(
        actions,
        vec![
            Action::LoadChannels("b".to_owned()),
            Action::LoadCustomEmoji,
            Action::LoadRecentEmoji,
            Action::LoadOwnStatus
        ]
    );
}
#[test]
fn successful_login_clears_previous_session_errors() {
    let mut state = state_with_channels();
    state.set_error_status("Your Mattermost session has expired. Please sign in again.");
    let data = LoginData {
        api: ApiClient::new("https://chat.example.org").unwrap(),
        teams: vec![team("a", "alpha")],
        direct_channels: Vec::new(),
    };
    let generation = state.login_generation;
    state.apply_event(UiEvent::LoggedIn {
        generation,
        result: Ok(data),
    });
    assert!(state.notice_text().is_none());
}

#[test]
fn login_falls_back_to_the_first_team_when_the_saved_one_is_gone() {
    let mut state = AppState::new(String::new(), String::new());
    state.preferred_team_id = "removed-team".to_owned();
    let data = LoginData {
        api: ApiClient::new("https://chat.example.org").unwrap(),
        teams: vec![team("a", "alpha"), team("b", "beta")],
        direct_channels: Vec::new(),
    };
    let generation = state.login_generation;
    let actions = state.apply_event(UiEvent::LoggedIn {
        generation,
        result: Ok(data),
    });
    assert_eq!(
        actions,
        vec![
            Action::LoadChannels("a".to_owned()),
            Action::LoadCustomEmoji,
            Action::LoadRecentEmoji,
            Action::LoadOwnStatus
        ]
    );
}
#[test]
fn unauthorized_error_requests_a_single_session_teardown() {
    let mut state = state_with_channels();
    state.api = None;
    let actions = state.apply_event(UiEvent::PostsLoaded {
        generation: state.data_generation,
        result: Err(ApiError::Unauthorized),
    });
    assert_eq!(actions, vec![Action::ExpireSession]);
    assert!(
        state
            .notice_text()
            .is_some_and(|text| text.contains("expired"))
    );

    state.reset_session();
    assert!(state.channels.is_empty());
    assert!(state.api.is_none());
}
#[test]
fn loading_channels_and_posts_clears_the_loading_notice_without_counters() {
    let mut state = state_with_channels();
    state.set_status("Loading channels…");
    let generation = state.data_generation;
    state.apply_event(UiEvent::ChannelsLoaded {
        generation,
        result: Ok(Vec::new()),
    });
    assert_eq!(state.notice_text(), None);

    state.set_status("Loading messages…");
    let generation = state.data_generation;
    state.apply_event(UiEvent::PostsLoaded {
        generation,
        result: Ok(PostsPage {
            posts: Vec::new(),
            has_older: false,
        }),
    });
    assert_eq!(state.notice_text(), None);
}

#[test]
fn stale_generation_is_ignored() {
    let mut state = state_with_channels();
    state.data_generation = 5;
    state.apply_event(UiEvent::PostsLoaded {
        generation: 4,
        result: Ok(PostsPage {
            posts: vec![post("stale", "a", 1)],
            has_older: false,
        }),
    });
    assert!(state.posts.posts.is_empty());
}
#[test]
fn newer_post_updates_last_post_at_and_sorting() {
    let mut state = state_with_channels();
    let before = state
        .channels
        .iter()
        .map(|channel| channel.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(before, vec!["b", "a"]);
    state.apply_realtime_post(post("new", "a", 100), false);
    let after = state
        .channels
        .iter()
        .map(|channel| channel.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(after, vec!["a", "b"]);
}
#[test]
fn membership_system_posts_update_activity_without_marking_unread() {
    let mut state = state_with_channels();
    let last_post_at = |state: &AppState, channel_id: &str| {
        state
            .channels
            .iter()
            .find(|channel| channel.id == channel_id)
            .unwrap()
            .last_post_at
    };
    for (index, post_type) in [
        "system_join_channel",
        "system_leave_channel",
        "system_add_to_channel",
        "system_remove_from_channel",
    ]
    .into_iter()
    .enumerate()
    {
        state.apply_realtime_post(
            system_post("system", "a", 100 + index as i64, post_type),
            false,
        );
    }
    assert_eq!(last_post_at(&state, "a"), 103);
    let order = state
        .channels
        .iter()
        .map(|channel| channel.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(order, vec!["a", "b"]);

    state.apply_realtime_post(post("real", "a", 200), false);
    assert_eq!(last_post_at(&state, "a"), 200);
    let order = state
        .channels
        .iter()
        .map(|channel| channel.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(order, vec!["a", "b"]);
}
#[test]
fn top_level_posts_move_recent_activity_but_thread_replies_do_not() {
    let mut state = state_with_channels();
    fn order(state: &AppState) -> Vec<&str> {
        state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect()
    }
    for (index, post_type) in [
        "system_header_change",
        "system_purpose_change",
        "system_channel_restored",
    ]
    .into_iter()
    .enumerate()
    {
        state.apply_realtime_post(
            system_post("system", "a", 100 + index as i64, post_type),
            false,
        );
    }
    assert_eq!(order(&state), vec!["a", "b"]);

    state.apply_realtime_post(reply("reply", "root", 150), false);
    assert_eq!(order(&state), vec!["a", "b"]);
    let channel_a = state
        .channels
        .iter()
        .find(|channel| channel.id == "a")
        .unwrap();
    assert_eq!(channel_a.root_activity_timestamp(), 102);

    state.apply_realtime_post(post("real", "a", 200), false);
    assert_eq!(order(&state), vec!["a", "b"]);
    let channel_a = state
        .channels
        .iter()
        .find(|channel| channel.id == "a")
        .unwrap();
    assert_eq!(channel_a.root_activity_timestamp(), 200);
}
#[test]
fn direct_and_group_conversation_thread_replies_do_not_move_recent_activity() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_direct_channels(vec![direct_channel("dm", 5), group_channel("gm", 15)]);
    assert_eq!(
        state
            .direct_channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["gm", "dm"]
    );

    let mut dm_reply = reply("dm-reply", "root", 60);
    dm_reply.channel_id = "dm".to_owned().into();
    state.apply_realtime_post(dm_reply, false);
    let dm = state
        .direct_channels
        .iter()
        .find(|channel| channel.id == "dm")
        .unwrap();
    assert_eq!(dm.root_activity_timestamp(), 5);
    assert_eq!(
        state
            .direct_channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["gm", "dm"]
    );

    let mut gm_reply = reply("gm-reply", "root", 70);
    gm_reply.channel_id = "gm".to_owned().into();
    state.apply_realtime_post(gm_reply, false);
    let gm = state
        .direct_channels
        .iter()
        .find(|channel| channel.id == "gm")
        .unwrap();
    assert_eq!(gm.root_activity_timestamp(), 15);

    state.apply_realtime_post(post("dm-root", "dm", 80), false);
    assert_eq!(
        state
            .direct_channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["dm", "gm"]
    );
}
#[test]
fn realtime_system_post_updates_last_post_and_recent_activity() {
    let mut state = state_with_channels();
    let system = system_post("system", "a", 100, "system_header_change");
    state.apply_realtime_post(system, false);
    let channel = state
        .channels
        .iter()
        .find(|channel| channel.id == "a")
        .unwrap();
    assert_eq!(channel.last_post_at, 100);
    assert_eq!(channel.root_activity_timestamp(), 100);
    assert_eq!(state.channels[0].id, "a");
}
#[test]
fn server_last_root_post_at_ignores_newer_thread_replies_after_refresh() {
    let mut state = state_with_channels();
    let sort_time = |state: &AppState, id: &str| {
        state
            .channels
            .iter()
            .find(|channel| channel.id == id)
            .unwrap()
            .root_activity_timestamp()
    };

    let mut with_reply = channel("a", 500);
    with_reply.last_root_post_at = Some(100);
    with_reply.total_msg_count = 5;
    with_reply.total_msg_count_root = Some(2);

    let mut newer_root = channel("b", 200);
    newer_root.last_root_post_at = Some(200);
    newer_root.total_msg_count = 3;
    newer_root.total_msg_count_root = Some(3);

    state.set_channels(vec![with_reply, newer_root]);
    assert_eq!(sort_time(&state, "a"), 100);
    assert_eq!(sort_time(&state, "b"), 200);
    assert_eq!(
        state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["b", "a"]
    );

    let mut another_reply = channel("a", 900);
    another_reply.last_root_post_at = Some(100);
    another_reply.total_msg_count = 6;
    another_reply.total_msg_count_root = Some(2);
    let mut b_again = channel("b", 200);
    b_again.last_root_post_at = Some(200);
    b_again.total_msg_count = 3;
    b_again.total_msg_count_root = Some(3);
    state.set_channels(vec![another_reply, b_again]);
    assert_eq!(sort_time(&state, "a"), 100);
    assert_eq!(
        state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["b", "a"]
    );

    let mut human_root = channel("a", 950);
    human_root.last_root_post_at = Some(950);
    human_root.total_msg_count = 7;
    human_root.total_msg_count_root = Some(3);
    let mut b_third = channel("b", 200);
    b_third.last_root_post_at = Some(200);
    b_third.total_msg_count = 3;
    b_third.total_msg_count_root = Some(3);
    state.set_channels(vec![human_root, b_third]);
    assert_eq!(sort_time(&state, "a"), 950);
    assert_eq!(
        state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
}
#[test]
fn navigation_refresh_preserves_newer_locally_observed_post_for_recent_sort() {
    let mut state = state_with_channels();
    state.apply_realtime_post(post("local", "a", 300), false);

    let mut stale_a = channel("a", 100);
    stale_a.last_root_post_at = Some(100);
    let mut b = channel("b", 200);
    b.last_root_post_at = Some(200);
    state.set_channels(vec![stale_a, b]);
    let channel = state
        .channels
        .iter()
        .find(|channel| channel.id == "a")
        .unwrap();
    assert_eq!(channel.root_activity_timestamp(), 300);
    assert_eq!(state.channels[0].id, "a");
}
#[test]
fn loaded_history_corrects_reply_inflated_last_post_at_when_server_omits_last_root_post_at() {
    let mut state = AppState::new(String::new(), String::new());
    let mut inflated = channel("a", 500);
    inflated.total_msg_count = 5;
    inflated.total_msg_count_root = Some(1);
    let mut other = channel("b", 200);
    other.total_msg_count = 2;
    other.total_msg_count_root = Some(2);
    state.set_channels(vec![inflated, other]);
    assert_eq!(state.channels[0].id, "a");

    state.selected_channel = Some("a".to_owned());
    let generation = state.data_generation;
    state.apply_event(UiEvent::PostsLoaded {
        generation,
        result: Ok(PostsPage {
            posts: vec![post("root", "a", 100)],
            has_older: false,
        }),
    });
    let channel_a = state
        .channels
        .iter()
        .find(|channel| channel.id == "a")
        .unwrap();
    assert_eq!(channel_a.root_activity_timestamp(), 100);
    assert_eq!(
        state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["b", "a"]
    );

    let mut reply_refresh = channel("a", 700);
    reply_refresh.total_msg_count = 6;
    reply_refresh.total_msg_count_root = Some(1);
    let mut other_refresh = channel("b", 200);
    other_refresh.total_msg_count = 2;
    other_refresh.total_msg_count_root = Some(2);
    state.set_channels(vec![reply_refresh, other_refresh]);
    assert_eq!(
        state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap()
            .root_activity_timestamp(),
        100
    );
}
#[test]
fn realtime_and_own_thread_replies_update_followed_thread_timestamp_without_moving_chats() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 50), user_thread("t2", "dm", 40)];

    let mut dm_reply = reply("r1", "t2", 120);
    dm_reply.channel_id = "dm".to_owned().into();
    state.apply_realtime_post(dm_reply, false);
    assert_eq!(state.threads.threads[1].last_reply_at, 120);
    assert_eq!(
        state.threads.threads[1]
            .last_reply
            .as_ref()
            .map(|reply| reply.id.as_str()),
        Some("r1")
    );
    assert_eq!(state.direct_channels[0].root_activity_timestamp(), 5);

    let own_reply = reply("r2", "t1", 150);
    state.apply_own_post(own_reply);
    assert_eq!(state.threads.threads[0].last_reply_at, 150);
    assert_eq!(
        state.threads.threads[0]
            .last_reply
            .as_ref()
            .map(|reply| reply.id.as_str()),
        Some("r2")
    );
    assert_eq!(
        state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap()
            .root_activity_timestamp(),
        10
    );
}
#[test]
fn thread_loaded_updates_followed_thread_last_reply_at() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("root", "a", 20)];
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_thread("root".to_owned());
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: vec![reply("r", "root", 95)],
            has_older: false,
        }),
    });
    assert_eq!(state.threads.threads[0].last_reply_at, 95);
    assert_eq!(state.thread.thread_last_reply_at, 95);
    assert_eq!(
        state.threads.threads[0]
            .last_reply
            .as_ref()
            .map(|reply| reply.id.as_str()),
        Some("r")
    );
}
#[test]
fn threads_reload_preserves_cached_last_reply_and_accepts_newer_reply() {
    let mut state = state_with_channels();
    let mut thread = user_thread("t1", "a", 20);
    thread.last_reply = Some(reply("r1", "t1", 20));
    state.threads.threads = vec![thread];

    let (generation, page) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 20)],
            total: 1,
        }),
    });
    assert_eq!(
        state.threads.threads[0]
            .last_reply
            .as_ref()
            .map(|reply| reply.id.as_str()),
        Some("r1")
    );

    let mut incoming = user_thread("t1", "a", 30);
    incoming.last_reply = Some(reply("r2", "t1", 30));
    let (generation, page) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![incoming],
            total: 1,
        }),
    });
    assert_eq!(
        state.threads.threads[0]
            .last_reply
            .as_ref()
            .map(|reply| reply.id.as_str()),
        Some("r2")
    );
}
#[test]
fn editing_the_latest_reply_updates_the_thread_preview() {
    let mut state = state_with_channels();
    let mut thread = user_thread("t1", "a", 10);
    thread.last_reply = Some(reply("r1", "t1", 10));
    state.threads.threads = vec![thread];
    let mut edited = reply("r1", "t1", 10);
    edited.message = "edited reply".to_owned().into();
    edited.edit_at = 20;

    state.apply_post_edit(&edited);

    assert_eq!(
        state.threads.threads[0]
            .last_reply
            .as_ref()
            .map(|reply| reply.message.as_str()),
        Some("edited reply")
    );
}
#[test]
fn deleting_the_latest_reply_clears_the_thread_preview() {
    let mut state = state_with_channels();
    let mut thread = user_thread("t1", "a", 10);
    thread.last_reply = Some(reply("r1", "t1", 10));
    state.threads.threads = vec![thread];

    state.remove_post("r1", Some("t1"));

    assert!(state.threads.threads[0].last_reply.is_none());
}
#[test]
fn loaded_history_supplies_official_recent_activity_correction_including_system_posts() {
    let mut state = AppState::new(String::new(), String::new());
    state.set_channels(vec![channel("a", 100), channel("b", 70)]);
    state.selected_channel = Some("a".to_owned());
    let generation = state.data_generation;
    state.apply_event(UiEvent::PostsLoaded {
        generation,
        result: Ok(PostsPage {
            posts: vec![
                post("human", "a", 50),
                system_post("presence", "a", 100, "system_join_channel"),
            ],
            has_older: false,
        }),
    });
    assert_eq!(
        state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap()
            .root_activity_timestamp(),
        100
    );
    assert_eq!(
        state
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
}
#[test]
fn loaded_history_does_not_roll_back_a_confirmed_realtime_time() {
    let mut state = state_with_channels();
    {
        let channel = state
            .channels
            .iter_mut()
            .find(|channel| channel.id == "a")
            .unwrap();
        channel.last_post_at = 200;
        channel.latest_root_post_at = 200;
    }
    state.selected_channel = Some("a".to_owned());
    let generation = state.data_generation;
    state.apply_event(UiEvent::PostsLoaded {
        generation,
        result: Ok(PostsPage {
            posts: vec![post("older", "a", 100)],
            has_older: false,
        }),
    });
    assert_eq!(
        state
            .channels
            .iter()
            .find(|channel| channel.id == "a")
            .unwrap()
            .root_activity_timestamp(),
        200
    );
}
#[test]
fn mark_read_carries_previous_channel() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 1)];
    state.previous_channel = Some("b".to_owned());
    let action = state.mark_current_channel_read().unwrap();
    assert_eq!(
        action,
        Action::MarkChannelRead {
            channel_id: "a".to_owned(),
            previous_channel_id: Some("b".to_owned()),
            post_id: "p".to_owned(),
            create_at: 1,
        }
    );
    assert!(state.previous_channel.is_none());
    assert!(state.mark_current_channel_read().is_none());
}
#[test]
fn inactive_window_does_not_mark_latest_channel_read() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 1)];
    state.window_active = false;
    assert!(state.mark_current_channel_read().is_none());
}

#[test]
fn inactive_window_does_not_mark_latest_thread_read() {
    let mut state = state_with_channels();
    state.window_active = false;
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("a".to_owned());
    state.thread.thread_posts = vec![reply("reply", "root", 2)];
    assert!(state.mark_current_thread_read().is_none());
}
#[test]
fn navigation_preserves_open_channel_and_drops_unknown_selection() {
    let mut state = state_with_channels();
    state.navigation_generation = 2;
    state.selected_channel = Some("a".to_owned());
    state.apply_event(UiEvent::NavigationLoaded {
        generation: 2,
        result: Ok((vec![channel("b", 1)], vec![channel("dm", 2)])),
    });
    assert!(state.selected_channel.is_none());
    assert_eq!(state.channel_label("b"), "b");
}

#[test]
fn switching_teams_invalidates_a_pending_navigation_refresh() {
    let mut state = state_with_channels();
    state.selected_team = Some("a".to_owned());
    let stale_generation = state.begin_navigation_refresh();
    state.prepare_load_channels("b".to_owned());

    state.apply_event(UiEvent::NavigationLoaded {
        generation: stale_generation,
        result: Ok((vec![channel("old-team", 1)], vec![channel("stale-dm", 2)])),
    });

    assert!(state.channels.is_empty());
    assert!(!state.is_known_channel("old-team"));
    assert!(!state.is_known_channel("stale-dm"));
    assert_eq!(state.selected_team.as_deref(), Some("b"));
}

#[test]
fn realtime_reconnection_clears_the_disconnected_notice() {
    let mut state = state_with_channels();
    state.apply_event(UiEvent::WebSocketDisconnected {
        message: "network unavailable".to_owned(),
        unauthorized: false,
    });
    assert!(
        state
            .notice_text()
            .is_some_and(|text| text.contains("Realtime disconnected"))
    );

    state.apply_event(UiEvent::WebSocketConnected { reconnect: true });

    assert!(state.notice_text().is_none());
}
#[test]
fn user_added_refreshes_navigation_only_for_current_user() {
    let mut state = state_with_channels();
    let actions = state.apply_event(UiEvent::UserAdded {
        user_id: "someone".to_owned(),
    });
    assert!(actions.is_empty());
    assert_eq!(
        state.apply_event(UiEvent::ChannelsChanged),
        vec![Action::RefreshNavigation]
    );
}
#[test]
fn user_removed_refreshes_navigation_for_the_current_user() {
    let mut state = state_with_channels();
    state.api = Some(
        ApiClient::new("https://chat.example.org")
            .unwrap()
            .with_user_id_for_test("me"),
    );
    assert_eq!(
        state.apply_event(UiEvent::UserRemoved {
            user_id: "me".to_owned(),
        }),
        vec![Action::RefreshNavigation]
    );
    assert!(
        state
            .apply_event(UiEvent::UserRemoved {
                user_id: "someone".to_owned(),
            })
            .is_empty()
    );
}
#[test]
fn loading_a_channel_requests_scrolling_the_history_to_the_latest_message() {
    let mut state = state_with_channels();
    state.prepare_load_posts("a".to_owned());
    assert!(state.posts.jump_to_latest);
    assert!(state.posts.viewing_latest_messages);
}
#[test]
fn realtime_posts_survive_an_initial_history_load() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_posts("a".to_owned());
    state.apply_realtime_post(post("live", "a", 30), false);

    state.apply_event(UiEvent::PostsLoaded {
        generation,
        result: Ok(PostsPage {
            posts: vec![post("old", "a", 10)],
            has_older: false,
        }),
    });

    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["old", "live"]
    );
}

#[test]
fn realtime_replies_survive_an_initial_thread_load() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_thread("root".to_owned());
    state.apply_realtime_post(reply("live", "root", 30), false);

    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: vec![reply("old", "root", 10)],
            has_older: false,
        }),
    });

    assert_eq!(
        state
            .thread
            .thread_posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["old", "live"]
    );
}

#[test]
fn loading_a_thread_requests_scrolling_the_panel_not_the_channel() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.jump_to_latest = false;
    let generation = state.prepare_load_thread("root".to_owned());
    assert!(state.thread.thread_jump_to_latest);
    assert!(!state.posts.jump_to_latest);
    let page = ThreadPage {
        posts: vec![reply("r", "root", 2)],
        has_older: false,
    };
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(page),
    });
    assert_eq!(state.thread.thread_posts.len(), 1);
    assert!(state.thread.thread_jump_to_latest);
    assert!(!state.posts.jump_to_latest);
}
fn user_thread(id: &str, channel_id: &str, last_reply_at: i64) -> UserThread {
    UserThread {
        id: id.to_owned(),
        reply_count: 2,
        last_reply_at,
        last_viewed_at: 0,
        unread_replies: 2,
        unread_mentions: 0,
        post: post(id, channel_id, last_reply_at - 1),
        last_reply: None,
    }
}
#[test]
fn thread_pages_reset_and_append_without_duplicates() {
    let mut state = state_with_channels();
    let (generation, page) = state.begin_threads_load(true).unwrap();
    assert_eq!(page, 0);
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 10), user_thread("t2", "a", 20)],
            total: 3,
        }),
    });
    assert_eq!(state.threads.threads.len(), 2);
    assert!(state.threads.threads_loaded);
    assert!(state.threads.threads_has_more);
    let (generation, page) = state.begin_threads_load(false).unwrap();
    assert_eq!(page, 1);
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: false,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t2", "a", 20), user_thread("t3", "a", 30)],
            total: 3,
        }),
    });
    assert_eq!(state.threads.threads.len(), 3);
    assert!(!state.threads.threads_has_more);
}
#[test]
fn selecting_a_thread_remembers_its_channel_and_root_post() {
    let mut state = state_with_channels();
    state.selected_channel = Some("b".to_owned());
    state.select_thread(user_thread("t1", "a", 20));
    assert_eq!(state.thread.selected_thread.as_deref(), Some("t1"));
    assert_eq!(state.thread.thread_channel_id.as_deref(), Some("a"));
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .map(|post| post.id.as_str()),
        Some("t1")
    );
    assert_eq!(state.thread.thread_last_reply_at, 20);
}
#[test]
fn channel_opened_thread_without_membership_is_not_marked_read() {
    let mut state = state_with_channels();
    state.threads.threads_loaded = true;
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_thread("root".to_owned());
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: vec![reply("r", "root", 2)],
            has_older: false,
        }),
    });
    assert!(state.mark_current_thread_read().is_none());
}
#[test]
fn thread_read_is_attempted_while_the_followed_list_is_unknown() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_thread("root".to_owned());
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: vec![reply("r", "root", 2)],
            has_older: false,
        }),
    });
    state.thread.thread_seen_unread_id = Some("r".to_owned());
    assert!(state.mark_current_thread_read().is_some());
}
#[test]
fn thread_read_is_attempted_after_a_failed_threads_load() {
    let mut state = state_with_channels();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation: state.threads.threads_generation,
        reset: true,
        page: 0,
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "temporary failure".to_owned(),
        }),
    });
    assert!(state.threads.threads_loaded);
    assert!(state.threads.threads_load_failed);
    state.select_thread(user_thread("root", "a", 20));
    state.thread.thread_open_at_unread = false;
    assert!(state.mark_current_thread_read().is_some());
}
#[test]
fn opening_a_thread_marks_it_read_only_once() {
    let mut state = state_with_channels();
    state.select_thread(user_thread("t1", "a", 20));
    state.thread.thread_open_at_unread = false;
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    let action = state.mark_current_thread_read().unwrap();
    assert_eq!(
        action,
        Action::MarkThreadRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        }
    );
    assert!(state.mark_current_thread_read().is_none());
    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "t1".to_owned(),
        timestamp: 20,
    });
    assert!(!state.threads.threads[0].is_unread());
    assert!(state.mark_current_thread_read().is_none());
}
#[test]
fn reopening_a_failed_thread_refreshes_the_read_attempt() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 20)];

    state.select_thread(user_thread("t1", "a", 20));
    state.thread.thread_open_at_unread = false;
    let action = state.mark_current_thread_read().unwrap();
    assert_eq!(
        action,
        Action::MarkThreadRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        }
    );
    state.apply_event(UiEvent::ThreadMarkFailed {
        thread_id: "t1".to_owned(),
        timestamp: 20,
        error: ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "temporary failure".to_owned(),
        },
    });

    assert!(state.mark_current_thread_read().is_none());

    state.close_thread();
    state.select_thread(user_thread("t1", "a", 20));
    state.thread.thread_open_at_unread = false;
    let action = state.mark_current_thread_read();
    assert_eq!(
        action,
        Some(Action::MarkThreadRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        })
    );
    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "t1".to_owned(),
        timestamp: 20,
    });
    assert!(!state.threads.threads[0].is_unread());
}
#[test]
fn failed_thread_read_leaves_direct_message_unread_intact() {
    let mut state = state_with_channels();
    state.selected_channel = Some("dm".to_owned());
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("dm".to_owned());
    state.thread.thread_posts = vec![reply("r", "root", 20)];
    state.thread.thread_viewing_latest = true;
    state.thread.thread_seen_unread_id = Some("r".to_owned());
    state.threads.threads = vec![user_thread("root", "dm", 20)];
    state.threads.threads[0].unread_mentions = 1;
    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );

    let action = state.mark_current_thread_read().unwrap();
    assert_eq!(
        action,
        Action::MarkThreadRead {
            thread_id: "root".to_owned(),
            timestamp: 20,
        }
    );
    let unread = state.unread_for("dm").unwrap();
    assert_eq!(unread.msg_count, 2);
    assert_eq!(unread.mention_count, 1);

    state.apply_event(UiEvent::ThreadMarkFailed {
        thread_id: "root".to_owned(),
        timestamp: 20,
        error: ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "temporary failure".to_owned(),
        },
    });
    let unread = state.unread_for("dm").unwrap();
    assert_eq!(unread.msg_count, 2);
    assert_eq!(unread.mention_count, 1);
}

#[test]
fn an_open_thread_does_not_mark_the_channel_read() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 10)];
    state.thread.selected_thread = Some("root".to_owned());
    state.window_active = true;

    assert!(state.mark_current_channel_read().is_none());
}

#[test]
fn marking_the_only_unread_thread_read_then_server_confirms_clears_the_tray() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.threads.threads_loaded = true;
    state.threads.threads_has_more = false;
    state.threads.tray_signal = TraySignal::Unread;
    state.select_thread(user_thread("t1", "a", 20));
    state.thread.thread_open_at_unread = false;
    let action = state.mark_current_thread_read().unwrap();
    assert_eq!(
        action,
        Action::MarkThreadRead {
            thread_id: "t1".to_owned(),
            timestamp: 20,
        }
    );
    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "t1".to_owned(),
        timestamp: 20,
    });
    assert!(!state.threads.threads[0].is_unread());

    assert!(state.tray_status().has_unread());
    state.apply_event(unread_with_thread(false));
    assert!(
        !state.tray_status().has_unread(),
        "tray clears only once the server confirms nothing is unread"
    );
}
#[test]
fn tray_signal_follows_the_server_and_is_not_moved_by_local_state() {
    let mut state = state_with_channels();

    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.threads.threads_loaded = true;
    state.threads.threads_has_more = true;
    state.threads.tray_signal = TraySignal::Unread;
    state.apply_event(unread_with_thread(false));
    assert!(!state.tray_status().has_unread());

    state.apply_event(unread_with_thread(true));
    assert!(state.tray_status().has_unread());
}
#[test]
fn complete_threads_reload_does_not_clear_the_signal_without_a_server_answer() {
    let mut state = state_with_channels();
    state.threads.tray_signal = TraySignal::Unread;
    let mut read_thread = user_thread("t1", "a", 10);
    read_thread.unread_replies = 0;
    let (generation, _) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page: 0,
        result: Ok(ThreadsPage {
            threads: vec![read_thread],
            total: 1,
        }),
    });
    assert!(state.threads.threads_loaded);
    assert!(!state.threads.threads_has_more);

    assert!(
        state.tray_status().has_unread(),
        "the tray signal must stay put until the server poll answers"
    );
    state.apply_event(unread_with_thread(false));
    assert!(!state.tray_status().has_unread());
}
#[test]
fn incomplete_threads_reload_leaves_the_tray_signal_with_the_server() {
    let mut state = state_with_channels();
    state.threads.tray_signal = TraySignal::Unread;
    let (generation, _) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page: 0,
        result: Ok(ThreadsPage {
            threads: vec![],
            total: 5,
        }),
    });

    state.threads.tray_signal = TraySignal::Read;
    assert!(!state.tray_status().has_unread());
    state.threads.tray_signal = TraySignal::Unknown;
    assert!(
        !state.tray_status().has_unread(),
        "an empty local list is not unread"
    );
}
#[test]
fn stale_threads_snapshot_does_not_resurrect_a_read_thread() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.threads.threads_loaded = true;
    state.threads.threads_has_more = false;

    state.select_thread(user_thread("t1", "a", 20));
    state.thread.thread_open_at_unread = false;
    let action = state.mark_current_thread_read().unwrap();
    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "t1".to_owned(),
        timestamp: match action {
            Action::MarkThreadRead { timestamp, .. } => timestamp,
            _ => panic!("expected a read-mark action"),
        },
    });

    let (generation, _) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page: 0,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 20)],
            total: 1,
        }),
    });
    assert!(
        !state.threads.threads[0].is_unread(),
        "a stale unread snapshot must not resurrect a thread already read locally"
    );
}
#[test]
fn switching_team_clears_the_threads_list() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.threads.threads_loaded = true;
    state.prepare_load_channels("b".to_owned());
    assert!(state.threads.threads.is_empty());
    assert!(!state.threads.threads_loaded);
    assert!(state.thread.selected_thread.is_none());
}
#[test]
fn marking_a_thread_read_schedules_only_the_light_tray_poll() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.threads.threads_loaded = true;
    state.select_thread(user_thread("t1", "a", 20));
    let actions = state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "t1".to_owned(),
        timestamp: 20,
    });
    assert_eq!(actions, vec![Action::RefreshTrayThreads]);
}
#[test]
fn a_late_thread_read_does_not_clear_a_newer_reply() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 30)];

    state.apply_event(UiEvent::ThreadMarkedRead {
        thread_id: "t1".to_owned(),
        timestamp: 20,
    });

    assert!(state.threads.threads[0].is_unread());
}

#[test]
fn thread_events_never_request_a_full_unread_poll() {
    let mut state = state_with_channels();
    let actions = state.apply_event(UiEvent::ThreadsChanged);
    assert_eq!(actions, vec![Action::RefreshThreads]);
}
#[test]
fn tray_poll_answer_sets_the_signal_and_stale_answers_are_dropped() {
    let mut state = state_with_channels();
    state.threads.tray_signal = TraySignal::Unread;

    let generation = state.begin_tray_threads_refresh();
    assert_eq!(generation, 1);
    let actions = state.apply_event(UiEvent::TrayThreadsUnread {
        generation: 0,
        result: Ok(false),
    });
    assert!(actions.is_empty());
    assert_eq!(state.threads.tray_signal, TraySignal::Unread);
    let actions = state.apply_event(UiEvent::TrayThreadsUnread {
        generation,
        result: Ok(false),
    });
    assert!(actions.is_empty());
    assert_eq!(state.threads.tray_signal, TraySignal::Read);
}
#[test]
fn tray_poll_failure_keeps_the_previous_signal_but_unauthorized_expires() {
    let mut state = state_with_channels();
    state.threads.tray_signal = TraySignal::Unread;
    state.api = Some(crate::mattermost::ApiClient::new("https://example.org").unwrap());
    let generation = state.begin_tray_threads_refresh();
    let actions = state.apply_event(UiEvent::TrayThreadsUnread {
        generation,
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        }),
    });
    assert!(actions.is_empty());
    assert_eq!(state.threads.tray_signal, TraySignal::Unread);
    let actions = state.apply_event(UiEvent::TrayThreadsUnread {
        generation,
        result: Ok(false),
    });
    assert!(actions.is_empty());
    assert_eq!(state.threads.tray_signal, TraySignal::Read);

    let actions = state.apply_event(UiEvent::TrayThreadsUnread {
        generation: state.threads.tray_generation,
        result: Err(ApiError::Unauthorized),
    });
    assert_eq!(actions, vec![Action::ExpireSession]);
}
#[test]
fn older_posts_keep_the_previous_first_post_as_scroll_anchor() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("newer", "a", 20), post("latest", "a", 30)];
    state.prepend_older_posts(vec![post("older", "a", 10)]);
    assert_eq!(state.posts.scroll_anchor_post_id.as_deref(), Some("newer"));
    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["older", "newer", "latest"]
    );
}
#[test]
fn a_refresh_does_not_invalidate_an_older_page_result() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("newer", "a", 20)];
    state.posts.can_load_older = true;
    let data_generation = {
        let generation = state.prepare_older_posts().unwrap();
        state.finish_operation(OperationKind::OlderPosts);
        generation.0
    };

    state.begin_refresh_posts();
    assert_eq!(state.data_generation, data_generation);

    let actions = state.apply_event(UiEvent::OlderPostsLoaded {
        generation: data_generation,
        result: Ok(vec![post("older", "a", 10)]),
    });
    assert!(actions.is_empty());
    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["older", "newer"]
    );
}
#[test]
fn a_refresh_result_is_dropped_after_a_channel_switch() {
    let mut state = state_with_channels();
    state.prepare_load_posts("a".to_owned());
    let (data_generation, refresh_generation) = state.begin_refresh_posts();

    state.prepare_load_posts("b".to_owned());
    let actions = state.apply_event(UiEvent::PostsRefreshed {
        data_generation,
        refresh_generation,
        result: Ok(PostsPage {
            posts: vec![post("x", "a", 10)],
            has_older: false,
        }),
    });
    assert!(actions.is_empty());
    assert!(state.posts.posts.is_empty());
}
#[test]
fn older_page_availability_gates_history_length() {
    let mut state = state_with_channels();
    assert!(!state.older_posts_available());
    state.selected_channel = Some("a".to_owned());
    state.posts.can_load_older = true;
    state.posts.posts = vec![post("only", "a", 1)];
    assert!(state.older_posts_available());

    state.posts.posts = (0..MAX_HISTORY_POSTS)
        .map(|index| post(&format!("p{index}"), "a", index as i64))
        .collect();
    assert!(!state.older_posts_available());
}
#[test]
fn older_thread_availability_respects_the_pending_thread_load() {
    let mut state = state_with_channels();
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_posts = vec![reply("r1", "root", 10)];
    state.thread.can_load_older_thread = true;
    assert!(state.older_thread_available());
    state.begin_operation(OperationKind::Thread);
    assert!(!state.older_thread_available());
    state.finish_operation(OperationKind::Thread);
    assert!(state.older_thread_available());
}
#[test]
fn duplicate_older_posts_do_not_move_the_scroll_anchor() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("newer", "a", 20)];
    state.prepend_older_posts(vec![post("newer", "a", 20)]);
    assert!(state.posts.scroll_anchor_post_id.is_none());
}
#[test]
fn older_thread_replies_keep_the_previous_first_reply_as_scroll_anchor() {
    let mut state = state_with_channels();
    state.thread.thread_posts = vec![reply("newer", "root", 20)];
    state.prepend_older_thread(ThreadPage {
        posts: vec![reply("older", "root", 10)],
        has_older: false,
    });
    assert_eq!(
        state.thread.thread_scroll_anchor_post_id.as_deref(),
        Some("newer")
    );
}
#[test]
fn drafts_are_kept_per_channel() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.draft = "draft for a".to_owned();
    state.prepare_load_posts("b".to_owned());
    assert!(state.draft.is_empty());
    state.draft = "draft for b".to_owned();
    state.prepare_load_posts("a".to_owned());
    assert_eq!(state.draft, "draft for a");
    state.prepare_load_posts("b".to_owned());
    assert_eq!(state.draft, "draft for b");
}
#[test]
fn refreshed_page_removes_deleted_posts_inside_its_window() {
    let mut state = state_with_channels();
    state.posts.posts = vec![
        post("old", "a", 10),
        post("first", "a", 20),
        post("deleted", "a", 25),
        post("kept", "a", 30),
        post("newer", "a", 40),
    ];
    state.merge_refreshed_posts(
        "a",
        PostsPage {
            posts: vec![post("first", "a", 20), post("kept", "a", 30)],
            has_older: true,
        },
    );
    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["old", "first", "kept", "newer"]
    );
}
#[test]
fn short_refresh_removes_absent_posts_before_its_window() {
    let mut state = state_with_channels();
    state.posts.posts = vec![
        post("old", "a", 10),
        post("kept", "a", 30),
        post("newer", "a", 40),
    ];
    state.merge_refreshed_posts(
        "a",
        PostsPage {
            posts: vec![post("kept", "a", 30)],
            has_older: false,
        },
    );
    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["kept", "newer"]
    );
}
#[test]
fn channel_read_requests_are_throttled() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p1", "a", 10)];
    assert!(state.mark_current_channel_read().is_some());
    state.apply_event(UiEvent::ReadMarkSucceeded {
        channel_id: "a".to_owned(),
        post_id: "p1".to_owned(),
        create_at: 10,
    });
    state.posts.posts.push(post("p2", "a", 20));
    assert!(state.mark_current_channel_read().is_none());
    assert!(
        state
            .channel_read_retry_delay()
            .is_some_and(|delay| delay <= READ_REQUEST_INTERVAL)
    );
    state.unread.last_read_request_at.insert(
        "a".to_owned(),
        Instant::now() - READ_REQUEST_INTERVAL - Duration::from_millis(1),
    );
    assert!(state.channel_read_retry_delay().is_none());
    assert!(state.mark_current_channel_read().is_some());
}
#[test]
fn realtime_refresh_is_postponed_until_the_client_is_no_longer_busy() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.begin_operation(OperationKind::Posts);
    state.apply_event(UiEvent::WebSocketConnected { reconnect: false });
    assert!(state.take_pending_refresh_posts().is_none());
    state.finish_operation(OperationKind::Posts);
    assert_eq!(
        state.take_pending_refresh_posts(),
        Some(Action::RefreshPosts("a".to_owned()))
    );
}
#[test]
fn api_errors_set_the_explicit_error_status_flag() {
    let mut state = state_with_channels();
    state.set_status("Realtime disconnected; reconnecting");
    assert!(!state.notice_is_error());
    state.apply_event(UiEvent::PostsLoaded {
        generation: state.data_generation,
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        }),
    });
    assert!(state.notice_is_error());
    assert!(
        state
            .notice_text()
            .is_some_and(|text| text.contains("boom"))
    );
}

fn with_current_user(state: &mut AppState, user_id: &str) {
    state.api = Some(
        ApiClient::for_test(
            url::Url::parse("http://localhost/api/v4/").unwrap(),
            crate::mattermost::Timeouts {
                connect: Duration::from_secs(1),
                read: Duration::from_secs(1),
                request: Duration::from_secs(1),
                preview_total: Duration::from_secs(1),
                original_total: Duration::from_secs(1),
                upload_total: Duration::from_secs(1),
            },
        )
        .unwrap()
        .with_user_id_for_test(user_id),
    );
}

#[test]
fn reactions_reach_every_loaded_copy_of_a_post_without_duplicates() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("p1", "a", 1)];
    state.thread.thread_posts = vec![reply("r1", "p1", 2)];
    state.thread.thread_root_post = Some(post("p1", "a", 1));
    state.pinned.posts = vec![post("p1", "a", 1)];

    let reaction = Reaction {
        user_id: "u1".into(),
        post_id: "p1".into(),
        emoji_name: "+1".to_owned(),
        create_at: 5,
    };
    assert!(state.apply_reaction(&reaction, true));
    assert_eq!(state.posts.posts[0].metadata.reactions.len(), 1);
    assert_eq!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .unwrap()
            .metadata
            .reactions
            .len(),
        1
    );
    assert_eq!(state.pinned.posts[0].metadata.reactions.len(), 1);
    assert!(!state.apply_reaction(&reaction, true));

    let reply_reaction = Reaction {
        post_id: "r1".into(),
        ..reaction.clone()
    };
    assert!(state.apply_reaction(&reply_reaction, true));
    assert_eq!(state.thread.thread_posts[0].metadata.reactions.len(), 1);
    assert_eq!(state.posts.posts[0].metadata.reactions.len(), 1);

    assert!(state.apply_reaction(&reaction, false));
    assert!(state.posts.posts[0].metadata.reactions.is_empty());
    assert!(
        state
            .thread
            .thread_root_post
            .as_ref()
            .unwrap()
            .metadata
            .reactions
            .is_empty()
    );
    assert!(!state.apply_reaction(&reaction, false));
}

#[test]
fn own_reactions_are_detected_across_views() {
    let mut state = state_with_channels();
    with_current_user(&mut state, "me");
    state.posts.posts = vec![post("p1", "a", 1)];
    state.pinned.posts = vec![post("p2", "a", 1)];

    let mine = Reaction {
        user_id: "me".into(),
        post_id: "p1".into(),
        emoji_name: "smile".to_owned(),
        create_at: 1,
    };
    state.apply_reaction(&mine, true);
    assert!(state.has_own_reaction("p1", "smile"));
    assert!(!state.has_own_reaction("p1", "+1"));
    assert!(!state.has_own_reaction("missing", "smile"));

    let other = Reaction {
        user_id: "someone".into(),
        ..mine
    };
    state.apply_reaction(&other, true);
    assert!(state.has_own_reaction("p1", "smile"));
}

#[test]
fn reaction_toggles_are_pending_until_their_request_finishes() {
    let mut state = state_with_channels();
    assert!(state.begin_reaction_toggle("p1", "smile"));
    assert!(!state.begin_reaction_toggle("p1", "smile"));
    assert!(state.begin_reaction_toggle("p1", "+1"));
    state.finish_reaction_toggle("p1", "smile");
    assert!(state.begin_reaction_toggle("p1", "smile"));
}

#[test]
fn custom_emoji_loads_replace_the_list_and_sort_names() {
    let mut state = state_with_channels();
    let generation = state.custom_emoji.begin_load().unwrap();
    let emojis = vec![
        CustomEmoji {
            id: "z".into(),
            name: "zebra".to_owned(),
        },
        CustomEmoji {
            id: "a".into(),
            name: "alpha".to_owned(),
        },
    ];
    let actions = state.apply_event(UiEvent::CustomEmojiLoaded {
        generation,
        result: Ok(emojis),
    });
    assert!(actions.is_empty());
    assert!(state.custom_emoji.load.loaded);
    assert!(!state.custom_emoji.load.loading);
    assert_eq!(state.custom_emoji.names(), ["alpha", "zebra"]);
    assert_eq!(state.custom_emoji.get("zebra").unwrap().id, "z");
    assert_eq!(state.custom_emoji.search("ze").len(), 1);
}

#[test]
fn stale_custom_emoji_responses_are_ignored() {
    let mut state = state_with_channels();
    let first = state.custom_emoji.begin_load().unwrap();
    state.custom_emoji.loaded(
        first,
        vec![CustomEmoji {
            id: "one".into(),
            name: "one".to_owned(),
        }],
    );
    let second = state.custom_emoji.begin_load().unwrap();
    assert!(!state.custom_emoji.loaded(
        first,
        vec![CustomEmoji {
            id: "stale".into(),
            name: "stale".to_owned(),
        }],
    ));
    assert!(state.custom_emoji.loaded(
        second,
        vec![CustomEmoji {
            id: "two".into(),
            name: "two".to_owned(),
        }],
    ));
    assert!(state.custom_emoji.get("stale").is_none());
    assert!(state.custom_emoji.get("one").is_none());
    assert!(state.custom_emoji.get("two").is_some());
}

#[test]
fn realtime_custom_emoji_additions_become_available() {
    let mut state = state_with_channels();
    state.apply_event(UiEvent::CustomEmojiAdded(CustomEmoji {
        id: "emoji-id".into(),
        name: "parrot".to_owned(),
    }));
    assert_eq!(state.custom_emoji.get("parrot").unwrap().id, "emoji-id");
    assert_eq!(state.custom_emoji.names(), ["parrot"]);
}

#[test]
fn custom_emoji_failures_keep_the_previous_list() {
    let mut state = state_with_channels();
    let generation = state.custom_emoji.begin_load().unwrap();
    state.custom_emoji.loaded(
        generation,
        vec![CustomEmoji {
            id: "one".into(),
            name: "one".to_owned(),
        }],
    );
    let generation = state.custom_emoji.begin_load().unwrap();
    assert!(state.custom_emoji.failed(generation));
    assert!(state.custom_emoji.load.loaded);
    assert!(state.custom_emoji.get("one").is_some());
}

#[test]
fn recent_emoji_counts_increment_and_put_popular_first() {
    let mut recent = RecentEmojiState::default();
    assert!(recent.increment("smile"));
    assert!(recent.increment("+1"));
    assert!(recent.increment("smile"));
    assert_eq!(recent.popular(8), ["smile", "+1"]);
    assert_eq!(recent.len(), 2);
    assert!(recent.dirty);
    assert_eq!(
        recent.value(),
        r#"[{"name":"+1","usageCount":1},{"name":"smile","usageCount":2}]"#
    );
    assert!(!recent.increment("   "));
}

#[test]
fn recent_emoji_load_sanitizes_dedupes_and_caps() {
    let mut recent = RecentEmojiState::default();
    let generation = recent.begin_load().unwrap();
    let mut entries = (0..40)
        .map(|index| RecentEmoji {
            name: format!("emoji-{index}"),
            usage_count: i64::from(index),
        })
        .collect::<Vec<_>>();
    entries.push(RecentEmoji {
        name: "emoji-39".to_owned(),
        usage_count: 100,
    });
    entries.push(RecentEmoji {
        name: "   ".to_owned(),
        usage_count: 5,
    });
    assert!(recent.loaded(generation, entries));
    assert!(recent.load.loaded);
    assert!(!recent.load.loading);
    assert_eq!(recent.len(), MAX_STORED_RECENT_EMOJI);
    assert_eq!(recent.popular(1), ["emoji-39"]);
    assert!(!recent.dirty);
}

#[test]
fn recent_emoji_load_keeps_unsaved_local_counts() {
    let mut recent = RecentEmojiState::default();
    recent.increment("smile");
    let generation = recent.begin_load().unwrap();
    recent.loaded(
        generation,
        vec![
            RecentEmoji {
                name: "smile".to_owned(),
                usage_count: 3,
            },
            RecentEmoji {
                name: "+1".to_owned(),
                usage_count: 1,
            },
        ],
    );
    assert_eq!(recent.popular(8), ["smile", "+1"]);
    assert!(recent.dirty);
}

#[test]
fn recent_emoji_events_update_the_state_and_failures_keep_it_dirty() {
    let mut state = state_with_channels();
    let generation = state.recent_emoji.begin_load().unwrap();
    let actions = state.apply_event(UiEvent::RecentEmojiLoaded {
        generation,
        result: Ok(vec![RecentEmoji {
            name: "smile".to_owned(),
            usage_count: 2,
        }]),
    });
    assert!(actions.is_empty());
    assert_eq!(state.recent_emoji.popular(8), ["smile"]);

    let stale = generation.wrapping_sub(1);
    state.apply_event(UiEvent::RecentEmojiLoaded {
        generation: stale,
        result: Ok(vec![RecentEmoji {
            name: "stale".to_owned(),
            usage_count: 9,
        }]),
    });
    assert_eq!(state.recent_emoji.popular(8), ["smile"]);

    state.recent_emoji.mark_saved();
    state.apply_event(UiEvent::RecentEmojiSaved {
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        }),
    });
    assert!(state.recent_emoji.dirty);
}

#[test]
fn stale_posts_errors_do_not_replace_the_current_notice() {
    let mut state = state_with_channels();
    state.data_generation = 3;
    state.set_status("current view");
    state.apply_event(UiEvent::PostsLoaded {
        generation: 2,
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "stale failure".to_owned(),
        }),
    });
    assert!(!state.notice_is_error());
    assert_eq!(state.notice_text(), Some("current view"));
}

#[test]
fn thread_errors_after_closing_the_thread_are_ignored() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_thread("root".to_owned());
    state.close_thread();
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "late failure".to_owned(),
        }),
    });
    assert!(!state.notice_is_error());
}

#[test]
fn loading_history_does_not_reload_an_already_loaded_empty_thread() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let generation = state.prepare_load_thread("root".to_owned());
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: Vec::new(),
            has_older: false,
        }),
    });
    assert!(state.thread.thread_loaded);

    let actions = state.apply_event(UiEvent::PostsLoaded {
        generation: state.data_generation,
        result: Ok(PostsPage {
            posts: vec![post("latest", "a", 10)],
            has_older: false,
        }),
    });
    assert!(actions.is_empty());
}

#[test]
fn reactions_and_reply_counts_stay_in_sync_across_post_copies() {
    let mut state = state_with_channels();
    with_current_user(&mut state, "me");
    let root = post("root", "a", 10);
    state.posts.posts = vec![root.clone()];
    state.thread.thread_root_post = Some(root.clone());
    state.pinned.posts = vec![root.clone()];
    state.threads.threads = vec![user_thread("root", "a", 10)];

    let reaction = Reaction {
        user_id: "me".into(),
        post_id: "root".into(),
        emoji_name: "smile".to_owned(),
        create_at: 1,
    };
    assert!(state.apply_reaction(&reaction, true));
    for copy in [
        &state.posts.posts[0],
        state.thread.thread_root_post.as_ref().unwrap(),
        &state.pinned.posts[0],
        &state.threads.threads[0].post,
    ] {
        assert_eq!(copy.metadata.reactions.len(), 1);
    }

    state.thread.selected_thread = Some("root".to_owned());
    state.insert_reply(reply("r", "root", 11));
    assert_eq!(state.posts.posts[0].reply_count, 1);
    assert_eq!(
        state.thread.thread_root_post.as_ref().unwrap().reply_count,
        1
    );
    assert_eq!(state.pinned.posts[0].reply_count, 1);
    assert_eq!(state.threads.threads[0].post.reply_count, 1);

    state.remove_post("r", None);
    assert_eq!(state.posts.posts[0].reply_count, 0);
    assert_eq!(
        state.thread.thread_root_post.as_ref().unwrap().reply_count,
        0
    );
    assert_eq!(state.pinned.posts[0].reply_count, 0);
    assert_eq!(state.threads.threads[0].post.reply_count, 0);
}

#[test]
fn channels_loading_tracks_the_channels_operation() {
    let mut state = state_with_channels();
    assert!(!state.channels_loading());
    state.begin_operation(OperationKind::Channels);
    assert!(state.channels_loading());
    state.finish_operation(OperationKind::Channels);
    assert!(!state.channels_loading());
}

#[test]
fn following_a_thread_adds_it_to_the_followed_list() {
    let mut state = state_with_channels();
    let mut root = post("root", "a", 100);
    root.reply_count = 4;
    state.posts.posts.push(root);

    assert!(!state.is_thread_followed("root"));
    assert!(state.begin_thread_follow("root", true));
    assert!(!state.begin_thread_follow("root", false));
    assert!(state.is_thread_follow_pending("root"));

    state.apply_event(UiEvent::ThreadFollowUpdated {
        thread_id: "root".to_owned(),
        following: true,
        result: Ok(()),
    });

    assert!(!state.is_thread_follow_pending("root"));
    assert!(state.is_thread_followed("root"));
    let thread = state
        .threads
        .threads
        .iter()
        .find(|thread| thread.id == "root")
        .expect("followed thread is added to the list");
    assert_eq!(thread.reply_count, 4);
    assert_eq!(thread.post.id, "root");
    assert_eq!(thread.unread_replies, 0);
}

#[test]
fn unfollowing_a_thread_removes_it_from_the_followed_list() {
    let mut state = state_with_channels();
    state.threads.threads.push(user_thread("t1", "a", 10));
    state.threads.followed_threads.insert("t1".to_owned());
    assert!(state.is_thread_followed("t1"));

    assert!(state.begin_thread_follow("t1", false));
    state.apply_event(UiEvent::ThreadFollowUpdated {
        thread_id: "t1".to_owned(),
        following: false,
        result: Ok(()),
    });

    assert!(!state.is_thread_followed("t1"));
    assert!(!state.is_thread_follow_pending("t1"));
    assert!(state.threads.threads.is_empty());
}

#[test]
fn a_failed_follow_leaves_the_thread_unfollowed() {
    let mut state = state_with_channels();
    state.posts.posts.push(post("root", "a", 10));

    assert!(state.begin_thread_follow("root", true));
    state.apply_event(UiEvent::ThreadFollowUpdated {
        thread_id: "root".to_owned(),
        following: true,
        result: Err(ApiError::Internal("boom".to_owned())),
    });

    assert!(!state.is_thread_followed("root"));
    assert!(!state.is_thread_follow_pending("root"));
    assert!(state.threads.threads.is_empty());
}

#[test]
fn a_stale_follow_result_is_ignored() {
    let mut state = state_with_channels();
    state.posts.posts.push(post("root", "a", 10));

    assert!(state.begin_thread_follow("root", true));
    state.apply_event(UiEvent::ThreadFollowUpdated {
        thread_id: "root".to_owned(),
        following: true,
        result: Ok(()),
    });
    assert!(state.is_thread_followed("root"));

    assert!(state.begin_thread_follow("root", false));
    let actions = state.apply_event(UiEvent::ThreadFollowUpdated {
        thread_id: "root".to_owned(),
        following: true,
        result: Ok(()),
    });

    assert!(actions.is_empty());
    assert!(state.is_thread_followed("root"));
    assert!(state.is_thread_follow_pending("root"));
}

#[test]
fn loaded_threads_are_known_as_followed() {
    let mut state = state_with_channels();
    let (generation, page) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 10)],
            total: 1,
        }),
    });

    assert!(state.is_thread_followed("t1"));
    assert_eq!(state.threads.threads.len(), 1);
}

#[test]
fn favorites_are_loaded_for_the_selected_team() {
    let mut state = state_with_channels();
    state.selected_team = Some("team".to_owned());
    let generation = state.begin_favorites_load();
    assert!(!state.favorites_loaded());

    let actions =
        state.apply_favorites_load(generation, "team", Ok(HashSet::from(["a".to_owned()])));

    assert!(actions.is_empty());
    assert!(state.favorites_loaded());
    assert!(state.is_favorite_channel("a"));
    assert!(!state.is_favorite_channel("b"));
}

#[test]
fn a_stale_favorites_load_is_ignored() {
    let mut state = state_with_channels();
    state.selected_team = Some("team".to_owned());
    let generation = state.begin_favorites_load();
    let _newer = state.begin_favorites_load();

    state.apply_favorites_load(generation, "team", Ok(HashSet::from(["a".to_owned()])));

    assert!(!state.is_favorite_channel("a"));
    assert!(!state.favorites_loaded());
}

#[test]
fn favorites_for_another_team_are_ignored() {
    let mut state = state_with_channels();
    state.selected_team = Some("team".to_owned());
    let generation = state.begin_favorites_load();

    state.apply_favorites_load(
        generation,
        "other-team",
        Ok(HashSet::from(["a".to_owned()])),
    );

    assert!(!state.is_favorite_channel("a"));
    assert!(!state.favorites_loaded());
}

#[test]
fn favorites_count_unread_channels_and_direct_messages() {
    let mut state = state_with_channels();
    state.favorites.channels = HashSet::from(["a".to_owned(), "dm".to_owned()]);
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 0,
            ..ChannelUnread::default()
        },
    );
    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 3,
            mention_count: 0,
            ..ChannelUnread::default()
        },
    );
    assert_eq!(state.favorites_unread_count(), 2);
    assert_eq!(state.unread_counts().0, 1);

    state.unread.unread.insert(
        "dm".to_owned(),
        ChannelUnread {
            msg_count: 0,
            mention_count: 0,
            ..ChannelUnread::default()
        },
    );
    assert_eq!(state.favorites_unread_count(), 1);
}

#[test]
fn toggling_a_favorite_updates_the_set_after_success() {
    let mut state = state_with_channels();
    assert!(!state.is_channel_favorite_pending("a"));
    assert!(state.begin_channel_favorite("a"));
    assert!(!state.begin_channel_favorite("a"));
    assert!(state.is_channel_favorite_pending("a"));

    let actions = state.apply_event(UiEvent::ChannelFavoriteUpdated {
        channel_id: "a".to_owned(),
        favorite: true,
        result: Ok(()),
    });

    assert!(!state.is_channel_favorite_pending("a"));
    assert!(state.is_favorite_channel("a"));
    assert!(matches!(actions.as_slice(), [Action::LoadFavorites]));

    assert!(state.begin_channel_favorite("a"));
    state.apply_event(UiEvent::ChannelFavoriteUpdated {
        channel_id: "a".to_owned(),
        favorite: false,
        result: Ok(()),
    });
    assert!(!state.is_favorite_channel("a"));
}

#[test]
fn a_failed_favorite_toggle_leaves_the_state_unchanged() {
    let mut state = state_with_channels();
    assert!(state.begin_channel_favorite("a"));
    let actions = state.apply_event(UiEvent::ChannelFavoriteUpdated {
        channel_id: "a".to_owned(),
        favorite: true,
        result: Err(ApiError::Internal("boom".to_owned())),
    });
    assert!(!state.is_channel_favorite_pending("a"));
    assert!(!state.is_favorite_channel("a"));
    assert!(actions.is_empty());
}

#[test]
fn a_favorite_update_without_a_pending_toggle_is_ignored() {
    let mut state = state_with_channels();
    let actions = state.apply_event(UiEvent::ChannelFavoriteUpdated {
        channel_id: "a".to_owned(),
        favorite: true,
        result: Ok(()),
    });
    assert!(actions.is_empty());
    assert!(!state.is_favorite_channel("a"));
}

#[test]
fn a_complete_threads_load_prunes_stale_followed_ids() {
    let mut state = state_with_channels();
    state.threads.followed_threads = HashSet::from(["t1".to_owned(), "gone".to_owned()]);
    let (generation, page) = state.begin_threads_load(true).unwrap();

    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 10)],
            total: 1,
        }),
    });

    assert!(state.is_thread_followed("t1"));
    assert!(!state.is_thread_followed("gone"));
}

#[test]
fn a_partial_threads_load_keeps_unknown_followed_ids() {
    let mut state = state_with_channels();
    state.threads.followed_threads = HashSet::from(["gone".to_owned()]);
    let (generation, page) = state.begin_threads_load(true).unwrap();

    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 10)],
            total: 3,
        }),
    });

    assert!(state.threads.threads_has_more);
    assert!(state.is_thread_followed("t1"));
    assert!(state.is_thread_followed("gone"));
}

#[test]
fn a_complete_threads_load_keeps_a_pending_follow() {
    let mut state = state_with_channels();
    state.threads.followed_threads.insert("new".to_owned());
    state.threads.pending_follows.insert("new".to_owned(), true);
    let (generation, page) = state.begin_threads_load(true).unwrap();

    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 10)],
            total: 1,
        }),
    });

    assert!(state.is_thread_followed("new"));
}

#[test]
fn a_stale_mute_result_is_ignored() {
    let mut state = state_with_channels();
    let actions = state.apply_event(UiEvent::ChannelMuteUpdated {
        channel_id: "a".to_owned(),
        muted: true,
        result: Ok(()),
    });
    assert!(actions.is_empty());
    assert!(!state.is_channel_muted("a"));
}

#[test]
fn a_stale_pin_result_is_ignored() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![Post {
        is_pinned: true,
        ..post("pinned", "a", 10)
    }];
    let actions = state.apply_event(UiEvent::PostPinUpdated {
        channel_id: "a".to_owned(),
        post_id: "pinned".to_owned(),
        pinned: false,
        result: Ok(()),
    });
    assert!(actions.is_empty());
    assert!(state.posts.posts[0].is_pinned);
}

#[test]
fn a_stale_reaction_result_is_ignored() {
    let mut state = state_with_channels();
    let post_id = "post-1";
    state.posts.posts = vec![post(post_id, "a", 10)];
    state.apply_reaction(
        &Reaction {
            user_id: "user".to_owned().into(),
            post_id: post_id.to_owned().into(),
            emoji_name: "smile".to_owned(),
            create_at: 1,
        },
        true,
    );
    let actions = state.apply_event(UiEvent::ReactionToggled {
        post_id: post_id.to_owned(),
        emoji_name: "smile".to_owned(),
        added: true,
        result: Err(ApiError::Internal("boom".to_owned())),
    });
    assert!(actions.is_empty());
    assert_eq!(state.posts.posts[0].metadata.reactions.len(), 1);
}

#[test]
fn clear_pending_requests_releases_stuck_controls() {
    let mut state = state_with_channels();
    state.favorites.pending.insert("a".to_owned());
    state
        .threads
        .pending_follows
        .insert("root".to_owned(), true);
    state.unread.pending_mute.insert("a".to_owned());
    state.pinned.pending.insert("post".to_owned());
    state
        .pending_reactions
        .insert(("post".to_owned(), "smile".to_owned()));
    state.unread.pending_read_channels.insert("a".to_owned());
    state.threads.pending_thread_reads.insert("root".to_owned());
    state.begin_operation(OperationKind::Channels);
    state.begin_operation(OperationKind::Posts);
    assert!(state.custom_emoji.begin_load().is_some());
    assert!(state.recent_emoji.begin_load().is_some());

    state.clear_pending_requests();

    assert!(state.favorites.pending.is_empty());
    assert!(state.threads.pending_follows.is_empty());
    assert!(state.unread.pending_mute.is_empty());
    assert!(state.pinned.pending.is_empty());
    assert!(state.pending_reactions.is_empty());
    assert!(state.unread.pending_read_channels.is_empty());
    assert!(state.threads.pending_thread_reads.is_empty());
    assert!(!state.channels_loading());
    assert!(!state.posts_loading());
    assert!(!state.custom_emoji.load.loading);
    assert!(!state.recent_emoji.load.loading);
    assert!(state.custom_emoji.begin_load().is_some());
    assert!(state.recent_emoji.begin_load().is_some());
    assert!(!state.is_busy());
}

#[test]
fn presence_events_update_statuses_and_stale_responses_are_ignored() {
    use crate::mattermost::PresenceStatus;
    use std::time::Instant;

    let mut state = state_with_channels();
    state.apply_event(UiEvent::UserStatusChanged {
        user_id: "u1".to_owned(),
        status: PresenceStatus::Away,
    });
    assert_eq!(state.presence.status("u1"), Some(PresenceStatus::Away));

    state.presence.mark_visible("u2");
    let (request_id, ids) = state.presence.take_request(Instant::now()).unwrap();
    assert_eq!(ids, vec!["u2".to_owned()]);
    let stale = UiEvent::UserStatusesLoaded {
        request_id: request_id.wrapping_sub(1),
        result: Ok(vec![("u2".to_owned(), PresenceStatus::Dnd)]),
    };
    state.apply_event(stale);
    assert_eq!(state.presence.status("u2"), None);

    state.apply_event(UiEvent::UserStatusesLoaded {
        request_id,
        result: Ok(vec![("u2".to_owned(), PresenceStatus::Online)]),
    });
    assert_eq!(state.presence.status("u2"), Some(PresenceStatus::Online));
    assert_eq!(state.presence.status("u1"), Some(PresenceStatus::Away));
}

#[test]
fn custom_status_events_update_the_cache_and_stale_responses_are_ignored() {
    use crate::mattermost::CustomStatus;
    use std::time::Instant;

    let status = |text: &str| {
        Some(CustomStatus {
            emoji: "palm_tree".to_owned(),
            text: text.to_owned(),
            expires_at: String::new(),
        })
    };
    let mut state = state_with_channels();
    state.apply_event(UiEvent::UserCustomStatusChanged {
        user_id: "u2".to_owned(),
        custom_status: status("On holiday"),
    });
    assert_eq!(state.custom_statuses.get("u2").unwrap().text, "On holiday");

    state.custom_statuses.mark_visible("u1");
    let (request_id, ids) = state.custom_statuses.take_request(Instant::now()).unwrap();
    assert_eq!(ids, vec!["u1".to_owned()]);
    state.apply_event(UiEvent::UserCustomStatusesLoaded {
        request_id: request_id.wrapping_sub(1),
        result: Ok(vec![("u1".to_owned(), status("Stale"))]),
    });
    assert!(state.custom_statuses.get("u1").is_none());
    state.apply_event(UiEvent::UserCustomStatusesLoaded {
        request_id,
        result: Ok(vec![("u1".to_owned(), status("Working"))]),
    });
    assert_eq!(state.custom_statuses.get("u1").unwrap().text, "Working");
    assert_eq!(state.custom_statuses.get("u2").unwrap().text, "On holiday");
}

#[test]
fn own_realtime_presence_and_custom_status_update_the_status_menu_state() {
    use crate::mattermost::{CustomStatus, PresenceStatus};

    let mut state = state_with_channels();
    state.api = Some(
        ApiClient::new("https://chat.example.org")
            .unwrap()
            .with_user_id_for_test("me"),
    );
    state
        .own_status
        .apply_presence(PresenceStatus::Dnd, 1_800_000_000);
    state.apply_event(UiEvent::UserStatusChanged {
        user_id: "me".to_owned(),
        status: PresenceStatus::Online,
    });
    assert_eq!(state.own_status.presence, PresenceStatus::Online);
    assert_eq!(state.own_status.dnd_end_time, 0);

    state.apply_event(UiEvent::UserStatusChanged {
        user_id: "someone-else".to_owned(),
        status: PresenceStatus::Dnd,
    });
    assert_eq!(state.own_status.presence, PresenceStatus::Online);

    let custom = Some(CustomStatus {
        emoji: "palm_tree".to_owned(),
        text: "On holiday".to_owned(),
        expires_at: String::new(),
    });
    state.apply_event(UiEvent::UserCustomStatusChanged {
        user_id: "me".to_owned(),
        custom_status: custom,
    });
    assert_eq!(
        state.own_status.custom_status.as_ref().unwrap().text,
        "On holiday"
    );
    state.apply_event(UiEvent::UserCustomStatusChanged {
        user_id: "someone-else".to_owned(),
        custom_status: None,
    });
    assert!(state.own_status.custom_status.is_some());
    state.apply_event(UiEvent::UserCustomStatusChanged {
        user_id: "me".to_owned(),
        custom_status: None,
    });
    assert!(state.own_status.custom_status.is_none());
}

#[test]
fn realtime_mentions_increment_mention_counts_and_muted_channels_keep_them() {
    let mut state = state_with_channels();
    state.username = "alice".to_owned();
    state.selected_channel = Some("b".to_owned());
    let mut mentioning = post("mention", "a", 30);
    mentioning.message = "hello @alice".to_owned().into();
    state.apply_realtime_post(mentioning.clone(), false);
    let unread = state.unread_for("a").unwrap();
    assert_eq!(unread.msg_count, 1);
    assert_eq!(unread.mention_count, 1);

    state.unread.muted.insert("a".to_owned());
    state.unread.unread.remove("a");
    mentioning.id = "mention2".to_owned().into();
    mentioning.create_at = 40;
    state.apply_realtime_post(mentioning, false);
    let unread = state.unread_for("a").unwrap();
    assert_eq!(unread.msg_count, 0);
    assert_eq!(unread.mention_count, 1);
}

#[test]
fn team_channel_root_mentions_notify_even_at_the_none_level() {
    let mut state = notification_state();
    state.username = "alice".to_owned();
    state
        .unread
        .notification_levels
        .insert("a".to_owned(), NotificationLevel::None);
    let mut mentioning = post("mention", "a", 30);
    mentioning.message = "hello @alice".to_owned().into();
    state.apply_realtime_post(mentioning, false);
    assert_eq!(state.take_pending_notifications().len(), 1);
}

#[test]
fn realtime_reply_updates_every_root_copy() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let root = post("root", "a", 1);
    state.posts.posts = vec![root.clone()];
    state.pinned.posts = vec![root.clone()];
    state.threads.threads = vec![UserThread {
        id: "root".to_owned(),
        reply_count: 0,
        last_reply_at: 1,
        last_viewed_at: 0,
        unread_replies: 0,
        unread_mentions: 0,
        last_reply: None,
        post: root,
    }];
    state.apply_realtime_post(reply("r", "root", 2), false);
    assert_eq!(state.posts.posts[0].reply_count, 1);
    assert_eq!(state.pinned.posts[0].reply_count, 1);
    assert_eq!(state.threads.threads[0].post.reply_count, 1);
}

#[test]
fn refreshing_posts_updates_the_older_pages_flag() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.can_load_older = false;
    let (data_generation, refresh_generation) = state.begin_refresh_posts();
    state.apply_event(UiEvent::PostsRefreshed {
        data_generation,
        refresh_generation,
        result: Ok(PostsPage {
            posts: vec![post("p", "a", 20)],
            has_older: true,
        }),
    });
    assert!(state.posts.can_load_older);

    let (data_generation, refresh_generation) = state.begin_refresh_posts();
    state.apply_event(UiEvent::PostsRefreshed {
        data_generation,
        refresh_generation,
        result: Ok(PostsPage {
            posts: vec![post("p", "a", 20)],
            has_older: false,
        }),
    });
    assert!(!state.posts.can_load_older);
}

#[test]
fn successful_read_mark_requests_an_unread_refresh() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 50)];
    let actions = state.apply_event(UiEvent::ReadMarkSucceeded {
        channel_id: "a".to_owned(),
        post_id: "p".to_owned(),
        create_at: 50,
    });
    assert!(actions.contains(&Action::RefreshUnread));
}

#[test]
fn leaving_the_selected_channel_removes_it_and_clears_the_view() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.draft = "draft".to_owned();
    state.posts.posts = vec![post("p", "a", 10)];
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("a".to_owned());
    state.threads.threads = vec![user_thread("root", "a", 10), user_thread("t-b", "b", 10)];
    state.threads.followed_threads.insert("root".to_owned());
    state.threads.followed_threads.insert("t-b".to_owned());
    state.favorites.channels.insert("a".to_owned());
    state.unread.muted.insert("a".to_owned());
    state.pinned.channel_id = Some("a".to_owned());
    state.members.channel_id = Some("a".to_owned());
    assert!(state.begin_channel_leave("a"));

    let actions = state.apply_event(UiEvent::ChannelLeft {
        channel_id: "a".to_owned(),
        result: Ok(()),
    });

    assert!(!state.is_known_channel("a"));
    assert_eq!(state.selected_channel, None);
    assert!(state.posts.posts.is_empty());
    assert!(state.draft.is_empty());
    assert!(!state.is_favorite_channel("a"));
    assert!(!state.is_channel_muted("a"));
    assert!(!state.is_thread_followed("root"));
    assert!(state.is_thread_followed("t-b"));
    assert_eq!(state.threads.threads.len(), 1);
    assert_eq!(state.threads.threads[0].id, "t-b");
    assert!(state.thread.selected_thread.is_none());
    assert!(state.pinned.channel_id.is_none());
    assert!(state.members.channel_id.is_none());
    assert!(actions.contains(&Action::RefreshUnread));
    assert!(actions.contains(&Action::RefreshThreads));
    assert_eq!(state.notice_text(), Some("Left a"));
}

#[test]
fn leaving_another_channel_keeps_the_current_selection() {
    let mut state = state_with_channels();
    state.selected_channel = Some("b".to_owned());
    state.draft = "keep me".to_owned();
    state.posts.posts = vec![post("p", "b", 10)];
    assert!(state.begin_channel_leave("a"));

    state.apply_event(UiEvent::ChannelLeft {
        channel_id: "a".to_owned(),
        result: Ok(()),
    });

    assert!(state.is_known_channel("b"));
    assert!(!state.is_known_channel("a"));
    assert_eq!(state.selected_channel.as_deref(), Some("b"));
    assert_eq!(state.draft, "keep me");
    assert_eq!(state.posts.posts.len(), 1);
}

#[test]
fn a_failed_leave_keeps_the_channel_and_reports_the_error() {
    let mut state = state_with_channels();
    assert!(state.begin_channel_leave("a"));
    let actions = state.apply_event(UiEvent::ChannelLeft {
        channel_id: "a".to_owned(),
        result: Err(ApiError::Internal("cannot leave".to_owned())),
    });

    assert!(state.is_known_channel("a"));
    assert!(!state.is_channel_leave_pending("a"));
    assert!(actions.is_empty());
    assert!(state.notice_is_error());
}

#[test]
fn a_stale_leave_result_is_ignored() {
    let mut state = state_with_channels();
    let actions = state.apply_event(UiEvent::ChannelLeft {
        channel_id: "a".to_owned(),
        result: Ok(()),
    });

    assert!(state.is_known_channel("a"));
    assert!(actions.is_empty());
    assert_eq!(state.notice_text(), None);
}

#[test]
fn direct_messages_cannot_be_left_as_channels() {
    let mut state = state_with_channels();
    assert!(!state.begin_channel_leave("dm"));
    assert!(!state.is_channel_leave_pending("dm"));
}

#[test]
fn clear_pending_requests_releases_pending_channel_leave() {
    let mut state = state_with_channels();
    assert!(state.begin_channel_leave("a"));
    state.clear_pending_requests();
    assert!(!state.is_channel_leave_pending("a"));
}

#[test]
fn refreshing_an_empty_channel_removes_stale_posts() {
    let mut state = state_with_channels();
    state.posts.posts = vec![post("a1", "a", 10), post("a2", "a", 20)];
    state.begin_refresh_posts();
    state.merge_refreshed_posts(
        "a",
        PostsPage {
            posts: Vec::new(),
            has_older: false,
        },
    );
    assert!(state.posts.posts.is_empty());
}

#[test]
fn realtime_posts_survive_an_empty_channel_refresh() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("old", "a", 10)];
    state.begin_refresh_posts();
    state.apply_realtime_post(post("new", "a", 20), false);
    state.merge_refreshed_posts(
        "a",
        PostsPage {
            posts: Vec::new(),
            has_older: false,
        },
    );
    assert_eq!(
        state
            .posts
            .posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["new"]
    );
}

#[test]
fn late_unread_snapshot_keeps_unread_when_local_history_is_stale() {
    let mut state = state_with_channels();
    state.window_active = true;
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    let mut snapshot = UnreadSnapshot::default();
    snapshot.states.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 1,
            last_viewed_at: 10,
            ..ChannelUnread::default()
        },
    );
    state.apply_unread_snapshot(snapshot);
    assert!(
        state
            .unread_for("a")
            .is_some_and(|unread| unread.is_unread())
    );
    assert!(state.mark_current_channel_read().is_none());
}

#[test]
fn failed_channel_refresh_clears_pending_without_allowing_premature_read() {
    let mut state = state_with_channels();
    state.window_active = true;
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p10", "a", 10)];
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.posts.refresh_pending = true;
    let (data_generation, refresh_generation) = {
        state.posts.refresh_pending = false;
        let generations = state.begin_refresh_posts();
        state.posts.refresh_pending = true;
        generations
    };
    state.apply_event(UiEvent::PostsRefreshed {
        data_generation,
        refresh_generation,
        result: Err(ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        }),
    });
    assert!(!state.posts.refresh_pending);
    assert!(state.posts.refresh_failed);
    assert!(state.mark_current_channel_read().is_none());
}

#[test]
fn failed_thread_read_is_not_applied_as_success_on_thread_refresh() {
    let mut state = state_with_channels();
    state.threads.threads = vec![user_thread("t1", "a", 20)];
    state.select_thread(user_thread("t1", "a", 20));
    state.thread.thread_viewing_latest = true;
    state.apply_event(UiEvent::ThreadMarkFailed {
        thread_id: "t1".to_owned(),
        timestamp: 20,
        error: ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "boom".to_owned(),
        },
    });
    let generation = state.threads.threads_generation;
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page: 0,
        result: Ok(ThreadsPage {
            threads: vec![user_thread("t1", "a", 20)],
            total: 1,
        }),
    });
    let thread = state
        .threads
        .threads
        .iter()
        .find(|thread| thread.id == "t1")
        .unwrap();
    assert!(thread.is_unread());
}

#[test]
fn saturated_history_stops_requesting_the_same_older_page() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    let mut newest = post("newest", "a", 100);
    newest.message = "x".repeat(MAX_HISTORY_TEXT_BYTES - 1).into();
    state.posts.posts = vec![newest];
    let mut older = (0..PAGE_SIZE)
        .map(|index| post(&format!("older-{index}"), "a", index as i64))
        .collect::<Vec<_>>();
    for post in &mut older {
        post.message = "y".repeat(MAX_HISTORY_TEXT_BYTES / PAGE_SIZE + 1).into();
    }
    state.prepend_older_posts(older);
    assert!(!state.posts.can_load_older);
    assert_eq!(state.posts.posts.len(), 1);
}

#[test]
fn thread_refresh_removes_replies_deleted_on_the_server() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.thread.selected_thread = Some("root".to_owned());
    state.thread.thread_channel_id = Some("a".to_owned());
    state.thread.thread_loaded = true;
    state.thread.thread_refresh = true;
    state.thread.thread_refresh_pending = true;
    state.thread.thread_posts = vec![reply("r1", "root", 10), reply("r2", "root", 20)];
    let generation = state.thread.thread_generation;
    state.apply_event(UiEvent::ThreadLoaded {
        generation,
        root_id: "root".to_owned(),
        result: Ok(ThreadPage {
            posts: vec![reply("r2", "root", 20)],
            has_older: false,
        }),
    });
    assert_eq!(
        state
            .thread
            .thread_posts
            .iter()
            .map(|post| post.id.as_str())
            .collect::<Vec<_>>(),
        vec!["r2"]
    );
}

#[test]
fn unread_window_invalidates_an_in_flight_posts_refresh() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.refresh_pending = true;
    state.posts.refresh_failed = true;
    let (data_generation, refresh_generation) = state.begin_refresh_posts();
    state.begin_unread_window();
    assert_ne!(state.refresh_generation, refresh_generation);
    assert!(!state.posts.refresh_pending);
    assert!(!state.posts.refresh_failed);
    state.posts.posts = vec![post("existing", "a", 5)];
    state.apply_event(UiEvent::PostsRefreshed {
        data_generation,
        refresh_generation,
        result: Ok(PostsPage {
            posts: vec![post("latest", "a", 50)],
            has_older: false,
        }),
    });
    assert!(!state.posts.latest_loaded);
    assert_eq!(state.posts.posts.len(), 1);
    assert_eq!(state.posts.posts[0].id.as_str(), "existing");
}

#[test]
fn failed_membership_lookup_keeps_previous_mute_state() {
    let mut state = state_with_channels();
    state.unread.muted.insert("a".to_owned());
    let mut snapshot = UnreadSnapshot::default();
    snapshot.membership_failed.insert("a".to_owned());
    state.apply_unread_snapshot(snapshot);
    assert!(state.unread.muted.contains("a"));
}

#[test]
fn team_switch_preserves_thread_state_for_other_team_tabs() {
    let mut state = state_with_channels();
    state.selected_team = Some("team-a".to_owned());
    state.threads.threads.push(user_thread("t1", "a", 20));
    state.threads.followed_threads.insert("t1".to_owned());
    state.prepare_load_channels_preserving_view("team-b".to_owned());
    assert!(state.threads.threads.is_empty());
    assert!(state.thread_by_id("t1").is_some());
    let (generation, page) = state.begin_threads_load(true).unwrap();
    state.apply_event(UiEvent::ThreadsLoaded {
        generation,
        reset: true,
        page,
        result: Ok(ThreadsPage::default()),
    });
    assert!(state.threads.followed_threads.contains("t1"));
    assert!(state.thread_by_id("t1").is_some());
    state.prepare_load_channels_preserving_view("team-a".to_owned());
    assert!(state.threads.threads.iter().any(|thread| thread.id == "t1"));
}

#[test]
fn realtime_unread_survives_a_snapshot_started_before_it() {
    let mut state = state_with_channels();
    let generation = state.begin_unread_refresh();
    state.note_unread_post("a", false, false);
    let mut snapshot = UnreadSnapshot::default();
    snapshot
        .states
        .insert("a".to_owned(), ChannelUnread::default());
    state.apply_event(UiEvent::UnreadRefreshed {
        generation,
        result: Ok(snapshot),
    });
    assert_eq!(state.unread_for("a").unwrap().msg_count, 1);
}

#[test]
fn deleted_posts_are_not_resurrected_by_late_responses() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.latest_loaded = true;
    let deleted = post("dead", "a", 10);
    state.remove_post("dead", None);
    state.apply_realtime_post(deleted.clone(), false);
    assert!(state.posts.posts.is_empty());
    state.merge_refreshed_posts(
        "a",
        PostsPage {
            posts: vec![deleted.clone()],
            has_older: false,
        },
    );
    assert!(state.posts.posts.is_empty());
    state.prepend_older_posts(vec![deleted.clone()]);
    assert!(state.posts.posts.is_empty());
    let generation = state.data_generation;
    state.apply_event(UiEvent::PostsLoaded {
        generation,
        result: Ok(PostsPage {
            posts: vec![deleted.clone()],
            has_older: false,
        }),
    });
    assert!(state.posts.posts.is_empty());
    state.prepend_older_thread(ThreadPage {
        posts: vec![deleted],
        has_older: false,
    });
    assert!(state.thread.thread_posts.is_empty());
}

#[test]
fn failed_read_mark_can_retry_after_the_request_interval() {
    let mut state = state_with_channels();
    state.selected_channel = Some("a".to_owned());
    state.posts.posts = vec![post("p", "a", 1)];
    state.window_active = true;
    state.unread.pending_read_channels.insert("a".to_owned());
    let actions = state.apply_event(UiEvent::ReadMarkFailed {
        channel_id: "a".to_owned(),
        error: ApiError::Server {
            status: reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            message: "temporary failure".to_owned(),
        },
    });
    assert!(actions.contains(&Action::RefreshUnread));
    assert!(!state.unread.last_read_post_by_channel.contains_key("a"));
    assert!(state.mark_current_channel_read().is_none());
    state.unread.last_read_request_at.insert(
        "a".to_owned(),
        std::time::Instant::now() - std::time::Duration::from_secs(2),
    );
    assert!(state.mark_current_channel_read().is_some());
}

#[test]
fn saved_tab_channel_metadata_follows_navigation_updates() {
    let mut state = state_with_channels();
    state.remember_tab_channel(channel("a", 10));
    let mut updated = channel("a", 10);
    updated.display_name = "Renamed".to_owned();
    state.set_channels(vec![updated]);
    state.channels.clear();
    assert_eq!(
        state
            .channel("a")
            .map(|channel| channel.display_name.as_str()),
        Some("Renamed")
    );
    assert_eq!(state.channel_label("a"), "Renamed");
}

#[test]
fn late_read_mark_does_not_clear_unread_while_opening_at_unread() {
    let mut state = state_with_channels();
    state.window_active = true;
    state.selected_channel = Some("a".to_owned());
    state.posts.latest_loaded = true;
    state.posts.viewing_latest_messages = true;
    state.posts.open_at_unread = true;
    state.unread.unread.insert(
        "a".to_owned(),
        ChannelUnread {
            msg_count: 2,
            mention_count: 0,
            last_viewed_at: 0,
            membership_filtered: false,
        },
    );
    state.apply_event(UiEvent::ReadMarkSucceeded {
        channel_id: "a".to_owned(),
        post_id: "p".to_owned(),
        create_at: 10,
    });
    assert!(
        state
            .unread_for("a")
            .is_some_and(|unread| unread.is_unread())
    );
}
