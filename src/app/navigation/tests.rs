use super::*;
use crate::ui::TestContextExt;

#[test]
fn create_menu_offers_the_actions_for_the_requested_tab() {
    fn collect(shape: &egui::epaint::Shape, labels: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                labels.push(text.galley.text().to_owned());
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, labels);
                }
            }
            _ => {}
        }
    }

    fn labels(target: NavigationTarget) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut menu = NavigationMenu {
            target,
            pos: egui::pos2(20.0, 20.0),
            fresh: true,
        };
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input(), |ctx| {
            let _ = create_chat_menu(ctx, &mut menu);
        });
        let output = ctx.run_test_ui(input(), |ctx| {
            let _ = create_chat_menu(ctx, &mut menu);
        });
        let mut labels = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut labels);
        }
        labels
    }

    assert_eq!(labels(NavigationTarget::Channels), vec!["Create channel…"]);
    assert_eq!(
        labels(NavigationTarget::Direct),
        vec!["Start direct message…"]
    );
    assert_eq!(
        labels(NavigationTarget::Both),
        vec!["Create channel…", "Start direct message…"]
    );
}

#[test]
fn tab_filters_map_to_their_creation_targets() {
    assert_eq!(
        NavigationTarget::for_filter(NavigationFilter::Channels),
        Some(NavigationTarget::Channels)
    );
    assert_eq!(
        NavigationTarget::for_filter(NavigationFilter::Direct),
        Some(NavigationTarget::Direct)
    );
    assert_eq!(
        NavigationTarget::for_filter(NavigationFilter::All),
        Some(NavigationTarget::Both)
    );
    assert_eq!(
        NavigationTarget::for_filter(NavigationFilter::Threads),
        None
    );
}

#[test]
fn conversation_filters_keep_channels_directs_and_threads_separate() {
    use NavigationFilter as F;

    let favorites = HashSet::new();
    let channel = sample_row();
    assert!(row_matches_filter(&channel, F::All, &favorites));
    assert!(row_matches_filter(&channel, F::Channels, &favorites));
    assert!(!row_matches_filter(&channel, F::Direct, &favorites));
    assert!(!row_matches_filter(&channel, F::Threads, &favorites));
    assert!(!row_matches_filter(&channel, F::Favorites, &favorites));

    let mut thread = sample_row();
    thread.id = "thread".to_owned();
    thread.target = ConversationTarget::Thread;
    assert!(
        !row_matches_filter(&thread, F::All, &favorites),
        "threads must NOT appear in the \"All\" (All) tab"
    );
    assert!(row_matches_filter(&thread, F::Threads, &favorites));
    assert!(!row_matches_filter(&thread, F::Channels, &favorites));
    assert!(!row_matches_filter(&thread, F::Direct, &favorites));
    assert!(!row_matches_filter(&thread, F::Favorites, &favorites));
}

#[test]
fn direct_chat_avatars_use_the_other_participant() {
    let channel = |channel_type: &str| crate::mattermost::Channel {
        id: "channel".to_owned(),
        name: "me__peer".to_owned(),
        channel_type: channel_type.to_owned(),
        ..crate::mattermost::Channel::default()
    };
    assert_eq!(
        direct_avatar_user_id(&channel("D"), Some("me")).as_deref(),
        Some("peer")
    );
    assert_eq!(
        direct_avatar_user_id(&channel("D"), Some("peer")).as_deref(),
        Some("me")
    );
    assert!(direct_avatar_user_id(&channel("G"), Some("me")).is_none());
    assert!(direct_avatar_user_id(&channel("O"), Some("me")).is_none());
    assert!(direct_avatar_user_id(&channel("D"), None).is_none());
}

#[test]
fn channel_filter_does_not_hide_direct_message_from_all_list() {
    use NavigationFilter as F;

    let mut direct = sample_row();
    direct.id = "dm".to_owned();
    direct.target = ConversationTarget::Channel { direct: true };

    let favorites = HashSet::new();
    assert!(row_matches_filter(&direct, F::All, &favorites));
    assert!(row_matches_filter(&direct, F::Direct, &favorites));
    assert!(!row_matches_filter(&direct, F::Channels, &favorites));

    let favorites = HashSet::from(["dm".to_owned()]);
    assert!(row_matches_filter(&direct, F::Favorites, &favorites));
}

#[test]
fn channel_activity_timestamp_prefers_root_posts_over_thread_replies() {
    let channel = crate::mattermost::Channel {
        id: "channel".to_owned(),
        display_name: "channel".to_owned(),
        name: "channel".to_owned(),
        channel_type: "O".to_owned(),
        last_post_at: 50,
        last_root_post_at: Some(10),
        latest_root_post_at: 20,
        total_msg_count: 5,
        total_msg_count_root: Some(2),
        ..crate::mattermost::Channel::default()
    };
    assert_eq!(channel.root_activity_timestamp(), 20);
}

#[test]
fn conversation_avatar_uses_up_to_two_unicode_initials() {
    assert_eq!(crate::avatar::text("Alice Example"), "AE");
    assert_eq!(crate::avatar::text("Сергей Петров"), "СП");
    assert_eq!(crate::avatar::text(""), "?");
}

#[test]
fn navigation_panel_bounds_never_exceed_the_window() {
    for window in [1180.0_f32, 800.0, 600.0, 400.0, 240.0, 140.0, 90.0, 40.0] {
        let width = navigation_panel_width(window, 21.0);
        assert!(width.minimum.is_finite() && width.minimum > 0.0);
        assert!(
            width.minimum <= window,
            "min width {} exceeds window {window}",
            width.minimum
        );
        assert!(width.minimum <= width.default);
        assert!(width.default <= width.maximum);
        assert!(
            width.maximum <= window,
            "max width {} exceeds window {window}",
            width.maximum
        );
    }
}

#[test]
fn navigation_panel_respects_saved_width_when_window_is_wide() {
    let width = navigation_panel_width(1200.0, 30.0);
    assert_eq!(width.default, 360.0);
    assert!(width.default >= width.minimum);
    assert!(width.default <= width.maximum);
}

#[test]
fn navigation_panel_keeps_content_inside_its_rectangle_when_narrow() {
    for window in [1180.0_f32, 600.0, 400.0, 240.0, 140.0, 90.0] {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(window, 480.0));
        let bounds = navigation_panel_width(window, 21.0);
        let mut panel_frame_width = 0.0;
        let mut central_width = 0.0;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = ctx.run_test_ui(input, |ctx| {
                let _ = egui::Panel::top("nav-test-header").show(ctx, |ui| ui.label("mmzero"));
                let panel = egui::Panel::left("nav-test-panel")
                    .resizable(true)
                    .default_size(bounds.default)
                    .min_size(bounds.minimum)
                    .max_size(bounds.maximum)
                    .show(ctx, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        ui.add(
                            egui::Label::new(egui::RichText::new(
                                "Очень длинное название канала, которое не помещается в панель",
                            ))
                            .truncate(),
                        );
                    });
                panel_frame_width = panel.response.rect.width();
                egui::CentralPanel::default().show(ctx, |ui| {
                    central_width = ui.available_width();
                });
            });
        }
        assert!(
            panel_frame_width <= bounds.default + 1.0,
            "content expanded the panel frame to {panel_frame_width} \
                 (requested {}) at window {window}",
            bounds.default
        );
        assert!(
            panel_frame_width <= window + 1.0,
            "panel frame {panel_frame_width} exceeded window {window}"
        );
        if window > panel_frame_width + 1.0 {
            assert!(
                central_width > 0.0,
                "central area collapsed at window {window}"
            );
        }
    }
}

#[test]
fn selection_index_wraps_within_the_visible_list() {
    assert_eq!(next_selection_index(None, 0, false), None);
    assert_eq!(next_selection_index(None, 0, true), None);
    assert_eq!(next_selection_index(None, 3, false), Some(0));
    assert_eq!(next_selection_index(None, 3, true), Some(2));
    assert_eq!(next_selection_index(Some(0), 3, false), Some(1));
    assert_eq!(next_selection_index(Some(2), 3, false), Some(2));
    assert_eq!(next_selection_index(Some(2), 3, true), Some(1));
    assert_eq!(next_selection_index(Some(0), 3, true), Some(0));
}

#[test]
fn empty_list_labels_distinguish_loading_search_and_per_filter_states() {
    use NavigationFilter as F;
    assert_eq!(
        navigation_empty_label(F::Threads, false, true, false, false, false),
        "Loading threads…"
    );
    assert_eq!(
        navigation_empty_label(F::Threads, true, true, false, false, false),
        "No threads yet"
    );
    assert_eq!(
        navigation_empty_label(F::Favorites, true, false, false, false, false),
        "Loading favorites…"
    );
    assert_eq!(
        navigation_empty_label(F::Favorites, true, true, false, false, false),
        "No favorites yet"
    );
    assert_eq!(
        navigation_empty_label(F::Direct, true, true, false, false, false),
        "No direct conversations yet"
    );
    assert_eq!(
        navigation_empty_label(F::Channels, true, true, false, false, false),
        "No channels yet"
    );
    assert_eq!(
        navigation_empty_label(F::All, true, true, false, false, false),
        "Nothing here yet"
    );
    assert_eq!(
        navigation_empty_label(F::All, true, true, false, true, false),
        "Loading…"
    );
    assert_eq!(
        navigation_empty_label(F::Threads, false, true, false, true, true),
        "Loading threads…"
    );
    assert_eq!(
        navigation_empty_label(F::All, true, true, false, true, true),
        "Loading…"
    );
    assert_eq!(
        navigation_empty_label(F::All, true, true, false, false, true),
        "Nothing found"
    );
    assert_eq!(
        navigation_empty_label(F::Threads, true, true, true, false, false),
        "No unread threads"
    );
    assert_eq!(
        navigation_empty_label(F::All, true, true, true, false, false),
        "No unread messages"
    );
    assert_eq!(
        navigation_empty_label(F::Favorites, true, false, true, false, false),
        "Loading favorites…"
    );
    assert_eq!(
        navigation_empty_label(F::Threads, false, true, true, false, false),
        "Loading threads…"
    );
    assert_eq!(
        navigation_empty_label(F::All, true, true, true, false, true),
        "Nothing found"
    );
}

#[test]
fn search_shortcut_fires_only_without_focus_and_consumes_the_keys() {
    fn key(value: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key: value,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let run = |events: Vec<egui::Event>, focus: bool| -> bool {
        let ctx = egui::Context::default();
        let mut edit = String::new();
        let mut pressed = false;
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input.events.extend(events);
        let _ = ctx.run_test_ui(input, |ctx| {
            if focus {
                let response = egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut edit).id(egui::Id::unique("foc")))
                });
                response.inner.request_focus();
            }
            pressed = search_shortcut_pressed(ctx);
        });
        pressed
    };
    assert!(run(
        vec![key(egui::Key::Slash, egui::Modifiers::NONE)],
        false
    ));
    assert!(run(
        vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
        false
    ));
    assert!(!run(
        vec![key(egui::Key::Slash, egui::Modifiers::NONE)],
        true
    ));
}

#[test]
fn the_focused_conversation_list_is_not_text_input() {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let input = || egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };

    let ctx = egui::Context::default();
    let mut list_focused_typing = None;
    let _ = ctx.run_test_ui(input(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            let list = ui.interact(area, conversation_list_id(), egui::Sense::click());
            list.request_focus();
            list_focused_typing = Some(text_input_has_focus(ui.ctx()));
        });
    });
    assert_eq!(list_focused_typing, Some(false));

    let ctx = egui::Context::default();
    let mut text = String::new();
    let mut text_focused_typing = None;
    let _ = ctx.run_test_ui(input(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add(egui::TextEdit::singleline(&mut text))
                .request_focus();
            text_focused_typing = Some(text_input_has_focus(ui.ctx()));
        });
    });
    assert_eq!(text_focused_typing, Some(true));

    let ctx = egui::Context::default();
    let mut focused_list_shortcut = None;
    let mut event_input = input();
    event_input.events.push(egui::Event::Key {
        key: egui::Key::Slash,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = ctx.run_test_ui(event_input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            let list = ui.interact(area, conversation_list_id(), egui::Sense::click());
            list.request_focus();
            focused_list_shortcut = Some(search_shortcut_pressed(ui.ctx()));
        });
    });
    assert_eq!(focused_list_shortcut, Some(true));
}

#[test]
fn navigation_panel_state_and_resize_handle_use_the_salted_id() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    for _ in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        ctx.run_test_ui(input, |ui| {
            let _ = egui::Panel::left("navigation")
                .resizable(true)
                .default_size(200.0)
                .show(ui, |ui| ui.label("list"));
        });
    }

    let panel_id = navigation_panel_id(&ctx);
    assert!(
        egui::containers::panel::PanelState::load(&ctx, panel_id).is_some(),
        "panel state must be stored under the salted id"
    );
    assert!(
        ctx.read_response(panel_id.with("__resize")).is_some(),
        "the resize handle must be readable under the salted id"
    );
    assert!(
        egui::containers::panel::PanelState::load(&ctx, egui::Id::unique("navigation")).is_none(),
        "a pre-hashed id must not be used for panel state"
    );
}

#[test]
fn the_conversation_list_is_reachable_with_tab() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let run = |event: Option<egui::Event>| {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input.events.extend(event);
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let _ = ui.interact(area, conversation_list_id(), egui::Sense::click());
            });
        });
    };
    run(None);
    run(Some(egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }));
    assert!(
        ctx.memory(|memory| memory.has_focus(conversation_list_id())),
        "Tab did not reach the conversation list"
    );
}

fn sample_row() -> ConversationRow {
    ConversationRow {
        id: "channel".to_owned(),
        title: "Общий канал".to_owned(),
        avatar: "ОК".to_owned(),
        avatar_user_id: None,
        subtitle: ConversationSubtitle {
            author: "alice".to_owned(),
            text: "последнее сообщение".to_owned(),
        },
        timestamp: 3_600_000,
        badge: Some(ConversationBadge {
            text: "●".to_owned(),
            personal: false,
        }),
        custom_status: None,
        muted: false,
        selected: false,
        unread: true,
        target: ConversationTarget::Channel { direct: false },
    }
}

#[test]
fn the_unread_filter_matches_unread_channels_and_threads() {
    let mut state = crate::state::AppState::new(String::new(), String::new());
    state.set_channels(vec![
        crate::mattermost::Channel {
            id: "unread".to_owned(),
            display_name: "Unread".to_owned(),
            name: "unread".to_owned(),
            channel_type: "O".to_owned(),
            ..crate::mattermost::Channel::default()
        },
        crate::mattermost::Channel {
            id: "read".to_owned(),
            display_name: "Read".to_owned(),
            name: "read".to_owned(),
            channel_type: "O".to_owned(),
            ..crate::mattermost::Channel::default()
        },
    ]);
    state.unread.unread.insert(
        "unread".to_owned(),
        ChannelUnread {
            mention_count: 1,
            ..ChannelUnread::default()
        },
    );
    state.threads.threads = vec![
        UserThread {
            id: "unread-thread".to_owned(),
            reply_count: 1,
            last_reply_at: 20,
            last_viewed_at: 0,
            unread_replies: 1,
            unread_mentions: 0,
            post: crate::mattermost::Post {
                id: "unread-thread".into(),
                user_id: "u".into(),
                channel_id: "unread".into(),
                message: "root".into(),
                create_at: 10,
                edit_at: 0,
                root_id: "".into(),
                reply_count: 1,
                is_pinned: false,
                file_ids: Vec::new(),
                metadata: Default::default(),
                props: Default::default(),
                post_type: String::new(),
                username: "Alice".into(),
            },
            last_reply: None,
        },
        UserThread {
            id: "read-thread".to_owned(),
            reply_count: 1,
            last_reply_at: 20,
            last_viewed_at: 20,
            unread_replies: 0,
            unread_mentions: 0,
            post: crate::mattermost::Post {
                id: "read-thread".into(),
                user_id: "u".into(),
                channel_id: "read".into(),
                message: "root".into(),
                create_at: 10,
                edit_at: 0,
                root_id: "".into(),
                reply_count: 1,
                is_pinned: false,
                file_ids: Vec::new(),
                metadata: Default::default(),
                props: Default::default(),
                post_type: String::new(),
                username: "Alice".into(),
            },
            last_reply: None,
        },
    ];
    let rows = build_conversation_rows(&state, &crate::preview::PreviewCache::default(), true);
    for id in ["unread", "unread-thread"] {
        let row = rows.iter().find(|row| row.id == id).expect("row");
        assert!(row.unread, "{id} must match the unread filter");
        assert!(row.matches_unread_filter(true));
    }
    for id in ["read", "read-thread"] {
        let row = rows.iter().find(|row| row.id == id).expect("row");
        assert!(!row.unread, "{id} must not match the unread filter");
        assert!(row.matches_unread_filter(false));
    }
}

#[test]
fn the_favorites_filter_matches_only_favorite_channels() {
    use NavigationFilter as F;

    let row = sample_row();
    let favorites = HashSet::from(["channel".to_owned()]);
    assert!(row_matches_filter(&row, F::Favorites, &favorites));
    assert!(!row_matches_filter(&row, F::Favorites, &HashSet::new()));

    let mut direct = sample_row();
    direct.id = "dm".to_owned();
    direct.target = ConversationTarget::Channel { direct: true };
    assert!(row_matches_filter(
        &direct,
        F::Favorites,
        &HashSet::from(["dm".to_owned()])
    ));

    let mut thread = sample_row();
    thread.id = "root".to_owned();
    thread.target = ConversationTarget::Thread;
    assert!(!row_matches_filter(
        &thread,
        F::Favorites,
        &HashSet::from(["root".to_owned()])
    ));
}

#[test]
fn hovering_a_row_paints_its_background() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let row = sample_row();
    let mut fills = Vec::new();
    for _ in 0..2 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input
            .events
            .push(egui::Event::PointerMoved(egui::pos2(60.0, 25.0)));
        let output = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut images = ImageCache::default();
                let mut presence = crate::state::PresenceState::default();
                let _ =
                    conversation_button(ui, &row, false, &mut images, &mut presence, false, false);
            });
        });
        fills.extend(
            output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::epaint::Shape::Rect(rect) => Some(rect.fill),
                    _ => None,
                }),
        );
    }
    let hover_fill = ctx.global_style().visuals.widgets.hovered.weak_bg_fill;
    assert!(
        fills.contains(&hover_fill),
        "hover background was not painted: {fills:?}"
    );
}

#[test]
fn a_cursor_row_still_reports_a_click() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let row = sample_row();
    let pos = egui::pos2(60.0, 25.0);
    let events = [
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let mut clicked = false;
    for (index, event) in events.into_iter().enumerate() {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input.events.push(event);
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut images = ImageCache::default();
                let mut presence = crate::state::PresenceState::default();
                let response =
                    conversation_button(ui, &row, true, &mut images, &mut presence, false, false);
                if index == 2 {
                    clicked = response.clicked();
                }
            });
        });
    }
    assert!(clicked, "a cursor row must stay clickable");
}

#[test]
fn panel_percent_is_relative_to_the_window_width() {
    assert_eq!(panel_percent(250.0, 1000.0), Some(25.0));
    assert_eq!(panel_percent(380.0, 1180.0), Some(32.2));
    assert_eq!(panel_percent(1.0, 1000.0), Some(MIN_PANEL_PERCENT));
    assert_eq!(panel_percent(900.0, 1000.0), Some(MAX_PANEL_PERCENT));
    assert_eq!(panel_percent(250.0, 0.0), None);
    assert_eq!(panel_percent(f32::NAN, 1000.0), None);
}

#[test]
fn window_resize_does_not_rewrite_the_saved_panel_percent() {
    assert_eq!(
        navigation_percent_after_drag(21.0, 300.0, 1000.0, false),
        21.0
    );
    assert_eq!(
        navigation_percent_after_drag(21.0, 400.0, 1000.0, true),
        40.0
    );
    assert_eq!(navigation_percent_after_drag(21.0, 400.0, 0.0, true), 21.0);
}

#[test]
fn conversation_title_starts_at_the_left_edge() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let row = sample_row();
    let mut panel_left = 0.0;
    let mut title_x = None;
    let mut title_width = 0.0;
    let mut subtitle_x = None;
    let mut badge_x = None;
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let output = ctx.run_test_ui(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            panel_left = ui.min_rect().min.x;
            let mut images = ImageCache::default();
            let mut presence = crate::state::PresenceState::default();
            let _ = conversation_button(ui, &row, false, &mut images, &mut presence, false, false);
        });
    });
    for clipped in &output.shapes {
        if let egui::epaint::Shape::Text(text) = &clipped.shape {
            match text.galley.text() {
                "Общий канал" => {
                    title_x = Some(text.pos.x);
                    title_width = text.galley.size().x;
                }
                "alice: последнее сообщение" => subtitle_x = Some(text.pos.x),
                "●" => badge_x = Some(text.pos.x),
                _ => {}
            }
        }
    }
    let title_x = title_x.expect("title was not rendered");
    let subtitle_x = subtitle_x.expect("subtitle was not rendered");
    let badge_x = badge_x.expect("badge was not rendered");
    assert!(
        title_x < panel_left + 150.0,
        "title looks right-aligned: x={title_x}, panel left={panel_left}"
    );
    assert!(
        badge_x >= title_x + title_width,
        "badge must follow the name: badge x={badge_x}, title end={}",
        title_x + title_width
    );
    assert!(
        badge_x < title_x + title_width + 40.0,
        "badge must stay next to the name: badge x={badge_x}, title x={title_x}, width={title_width}"
    );
    assert!(
        (subtitle_x - title_x).abs() < 1.0,
        "subtitle must start at the same left edge as the title: subtitle x={subtitle_x}, title x={title_x}"
    );
}

#[test]
fn direct_rows_show_custom_status_emoji_only_when_requested() {
    fn labels(output: &egui::FullOutput) -> Vec<String> {
        fn collect(shape: &egui::epaint::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }
        let mut labels = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut labels);
        }
        labels
    }

    let mut row = sample_row();
    row.title = "Alice".to_owned();
    row.avatar_user_id = Some("peer".to_owned());
    row.target = ConversationTarget::Channel { direct: true };
    row.custom_status = Some(
        crate::custom_status::CustomStatusDisplay::new(
            &crate::mattermost::CustomStatus {
                emoji: "🌴".to_owned(),
                text: "On holiday".to_owned(),
                expires_at: String::new(),
            },
            &crate::state::CustomEmojiState::default(),
        )
        .expect("active custom status"),
    );
    let render = |show_custom_status: bool| {
        let ctx = egui::Context::default();
        let output = ctx.run_test_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 140.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut images = ImageCache::default();
                    let mut presence = crate::state::PresenceState::default();
                    let _ = conversation_button(
                        ui,
                        &row,
                        false,
                        &mut images,
                        &mut presence,
                        show_custom_status,
                        false,
                    );
                });
            },
        );
        labels(&output)
    };
    assert!(
        render(true).iter().any(|label| label == "🌴"),
        "the Direct filter must show the custom status emoji"
    );
    assert!(
        !render(false).iter().any(|label| label == "🌴"),
        "other filters must not show custom statuses"
    );
}

#[test]
fn hovering_the_direct_status_emoji_shows_the_status_tooltip() {
    fn labels(output: &egui::FullOutput) -> Vec<String> {
        fn collect(shape: &egui::epaint::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }
        let mut labels = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut labels);
        }
        labels
    }

    let mut row = sample_row();
    row.title = "Alice".to_owned();
    row.avatar_user_id = Some("peer".to_owned());
    row.target = ConversationTarget::Channel { direct: true };
    row.badge = None;
    row.custom_status = Some(
        crate::custom_status::CustomStatusDisplay::new(
            &crate::mattermost::CustomStatus {
                emoji: "🌴".to_owned(),
                text: "On holiday".to_owned(),
                expires_at: String::new(),
            },
            &crate::state::CustomEmojiState::default(),
        )
        .expect("active custom status"),
    );
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let mut emoji_center = None;
    let output = ctx.run_test_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut images = ImageCache::default();
                let mut presence = crate::state::PresenceState::default();
                let _ =
                    conversation_button(ui, &row, false, &mut images, &mut presence, true, false);
            });
        },
    );
    for clipped in &output.shapes {
        if let egui::epaint::Shape::Text(text) = &clipped.shape
            && text.galley.text() == "🌴"
        {
            emoji_center =
                Some(text.pos + egui::vec2(text.galley.size().x, text.galley.size().y) * 0.5);
        }
    }
    let pos = emoji_center.expect("custom status emoji was not rendered");
    let mut output = None;
    for _ in 0..2 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input.events.push(egui::Event::PointerMoved(pos));
        output = Some(ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut images = ImageCache::default();
                let mut presence = crate::state::PresenceState::default();
                let _ =
                    conversation_button(ui, &row, false, &mut images, &mut presence, true, false);
            });
        }));
    }
    let output = output.expect("hover frame");
    let labels = labels(&output);
    assert!(
        labels.iter().any(|label| label == "On holiday"),
        "the emoji tooltip must show only the status text: {labels:?}"
    );
}

#[test]
fn preview_author_is_blue_and_the_dark_title_is_brighter() {
    let ctx = egui::Context::default();
    crate::app::chrome::apply_theme(&ctx, crate::settings::Theme::Dark);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
    let mut row = sample_row();
    row.badge = None;
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let output = ctx.run_test_ui(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut images = ImageCache::default();
            let mut presence = crate::state::PresenceState::default();
            let _ = conversation_button(ui, &row, false, &mut images, &mut presence, false, false);
        });
    });
    let mut title = None;
    let mut subtitle = None;
    for clipped in &output.shapes {
        if let egui::epaint::Shape::Text(text) = &clipped.shape {
            match text.galley.text() {
                "Общий канал" => title = Some(text.galley.clone()),
                "alice: последнее сообщение" => {
                    subtitle = Some(text.galley.clone())
                }
                _ => {}
            }
        }
    }

    let title = title.expect("title was not rendered");
    assert_eq!(
        title.job.sections[0].format.color, DARK_TITLE_COLOR,
        "a read title must be lighter than the default dark text"
    );

    let subtitle = subtitle.expect("subtitle was not rendered");
    let visuals = &ctx.global_style().visuals;
    let colors = subtitle
        .job
        .sections
        .iter()
        .map(|section| section.format.color)
        .collect::<Vec<_>>();
    assert_eq!(colors.len(), 2, "author and preview text: {colors:?}");
    assert_eq!(colors[0], visuals.hyperlink_color);
    assert_eq!(colors[1], visuals.weak_text_color());
}

#[test]
fn unread_badges_prefer_mentions_over_generic_marker() {
    let mention = unread_badge(
        ChannelUnread {
            msg_count: 3,
            mention_count: 2,
            last_viewed_at: 0,
            ..ChannelUnread::default()
        },
        false,
    )
    .expect("@2 badge");
    assert_eq!(mention.text, "@2");
    assert!(mention.personal, "a mention is a personal message");

    let general = unread_badge(
        ChannelUnread {
            msg_count: 1,
            mention_count: 0,
            last_viewed_at: 0,
            ..ChannelUnread::default()
        },
        false,
    )
    .expect("generic badge");
    assert_eq!(general.text, "●");
    assert!(!general.personal);

    assert!(unread_badge(ChannelUnread::default(), false).is_none());
}

#[test]
fn direct_message_badges_are_personal_for_top_level_unread() {
    let root_unread = ChannelUnread {
        msg_count: 1,
        ..ChannelUnread::default()
    };
    let direct = unread_badge(root_unread, true).expect("direct badge");
    assert_eq!(direct.text, "●");
    assert!(direct.personal);
    let group = unread_badge(root_unread, false).expect("group badge");
    assert!(!group.personal);

    assert!(unread_badge(ChannelUnread::default(), true).is_none());

    let mention = unread_badge(
        ChannelUnread {
            msg_count: 0,
            mention_count: 2,
            ..ChannelUnread::default()
        },
        false,
    )
    .expect("mention badge");
    assert_eq!(mention.text, "@2");
    assert!(mention.personal);
}

#[test]
fn personal_badges_are_green_and_other_badges_stay_blue() {
    for visuals in [egui::Visuals::dark(), egui::Visuals::light()] {
        let personal = unread_badge_color(&visuals, true);
        assert!(
            personal.g() > personal.r() && personal.g() > personal.b(),
            "personal badge is not green: {personal:?}"
        );
        let general = unread_badge_color(&visuals, false);
        assert!(
            general.b() > general.g() && general.b() > general.r(),
            "general badge is not blue: {general:?}"
        );
    }
}

#[test]
fn conversation_tabs_sort_chats_by_root_posts_and_threads_by_latest_thread_message() {
    use NavigationFilter as F;

    let mut state = crate::state::AppState::new(String::new(), String::new());
    let mk_channel = |id: &str, channel_type: &str, last_post_at: i64, last_root_post_at: i64| {
        crate::mattermost::Channel {
            id: id.to_owned(),
            display_name: id.to_owned(),
            name: id.to_owned(),
            channel_type: channel_type.to_owned(),
            last_post_at,
            last_root_post_at: Some(last_root_post_at),
            total_msg_count: 10,
            total_msg_count_root: Some(2),
            ..crate::mattermost::Channel::default()
        }
    };
    state.set_channels(vec![
        mk_channel("ch-reply-newer", "O", 900, 100),
        mk_channel("ch-root-newer", "O", 300, 300),
    ]);
    state.set_direct_channels(vec![
        mk_channel("dm-reply-newer", "D", 950, 150),
        mk_channel("dm-root-newer", "D", 250, 250),
        mk_channel("gm-reply-newer", "G", 990, 50),
    ]);
    state.favorites.channels = HashSet::from([
        "ch-reply-newer".to_owned(),
        "dm-reply-newer".to_owned(),
        "dm-root-newer".to_owned(),
    ]);
    let mk_thread = |id: &str, channel_id: &str, root_at: i64, last_reply_at: i64| UserThread {
        id: id.to_owned(),
        reply_count: i64::from(last_reply_at > 0),
        last_reply_at,
        last_viewed_at: 0,
        unread_replies: 0,
        unread_mentions: 0,
        post: crate::mattermost::Post {
            id: id.to_owned().into(),
            user_id: "u1".into(),
            channel_id: channel_id.into(),
            message: id.into(),
            create_at: root_at,
            edit_at: 0,
            root_id: "".into(),
            reply_count: 0,
            is_pinned: false,
            file_ids: Vec::new(),
            metadata: Default::default(),
            props: Default::default(),
            post_type: String::new(),
            username: "Alice".into(),
        },
        last_reply: None,
    };
    state.threads.threads = vec![
        mk_thread("t-old-reply", "ch-root-newer", 50, 200),
        mk_thread("t-newest-reply", "ch-reply-newer", 10, 900),
        mk_thread("t-root-only", "dm-root-newer", 500, 0),
    ];

    let previews = crate::preview::PreviewCache::default();
    let rows = build_conversation_rows(&state, &previews, true);
    let ids_for = |filter: NavigationFilter| {
        rows.iter()
            .filter(|row| row_matches_filter(row, filter, &state.favorites.channels))
            .map(|row| (row.id.as_str(), row.timestamp))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        ids_for(F::All),
        vec![
            ("ch-root-newer", 300),
            ("dm-root-newer", 250),
            ("dm-reply-newer", 150),
            ("ch-reply-newer", 100),
            ("gm-reply-newer", 50),
        ]
    );
    assert_eq!(
        ids_for(F::Favorites),
        vec![
            ("dm-root-newer", 250),
            ("dm-reply-newer", 150),
            ("ch-reply-newer", 100),
        ]
    );
    assert_eq!(
        ids_for(F::Channels),
        vec![("ch-root-newer", 300), ("ch-reply-newer", 100)]
    );
    assert_eq!(
        ids_for(F::Direct),
        vec![
            ("dm-root-newer", 250),
            ("dm-reply-newer", 150),
            ("gm-reply-newer", 50),
        ]
    );
    assert_eq!(
        ids_for(F::Threads),
        vec![
            ("t-newest-reply", 900),
            ("t-root-only", 500),
            ("t-old-reply", 200),
        ]
    );
}

#[test]
fn thread_rows_show_latest_message_author_and_text() {
    let mut state = crate::state::AppState::new(String::new(), String::new());
    state.set_channels(vec![crate::mattermost::Channel {
        id: "channel".to_owned(),
        display_name: "Channel".to_owned(),
        name: "channel".to_owned(),
        channel_type: "O".to_owned(),
        ..crate::mattermost::Channel::default()
    }]);
    let root_post = |id: &str| crate::mattermost::Post {
        id: id.to_owned().into(),
        user_id: "alice".into(),
        channel_id: "channel".into(),
        message: "root message".into(),
        create_at: 10,
        edit_at: 0,
        root_id: "".into(),
        reply_count: 1,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: Default::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "Alice".into(),
    };
    let latest_reply = crate::mattermost::Post {
        id: "reply".into(),
        user_id: "bob".into(),
        channel_id: "channel".into(),
        message: "latest reply".into(),
        create_at: 20,
        edit_at: 0,
        root_id: "with-reply".into(),
        reply_count: 0,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: Default::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "Bob".into(),
    };
    let thread = |id: &str, last_reply: Option<crate::mattermost::Post>| UserThread {
        id: id.to_owned(),
        reply_count: 1,
        last_reply_at: 20,
        last_viewed_at: 0,
        unread_replies: 0,
        unread_mentions: 0,
        post: root_post(id),
        last_reply,
    };
    state.threads.threads = vec![
        thread("with-reply", Some(latest_reply)),
        thread("without-reply", None),
    ];

    let previews = crate::preview::PreviewCache::default();
    let rows = build_conversation_rows(&state, &previews, true);
    let with_reply = rows
        .iter()
        .find(|row| row.id == "with-reply")
        .expect("thread row");
    assert_eq!(with_reply.title, "Channel");
    assert_eq!(with_reply.subtitle.author, "Bob");
    assert_eq!(with_reply.subtitle.text, "latest reply");
    assert_eq!(with_reply.avatar, crate::avatar::text("Channel"));

    let without_reply = rows
        .iter()
        .find(|row| row.id == "without-reply")
        .expect("thread row");
    assert_eq!(without_reply.title, "Channel");
    assert_eq!(without_reply.subtitle.author, "Alice");
    assert_eq!(without_reply.subtitle.text, "root message");
}

#[test]
fn unread_chats_are_listed_first_and_sorted_by_time_within_the_group() {
    let mut state = crate::state::AppState::new(String::new(), String::new());
    let mk_channel = |id: &str, channel_type: &str, last_post_at: i64| crate::mattermost::Channel {
        id: id.to_owned(),
        display_name: id.to_owned(),
        name: id.to_owned(),
        channel_type: channel_type.to_owned(),
        last_post_at,
        last_root_post_at: Some(last_post_at),
        total_msg_count: 10,
        total_msg_count_root: Some(2),
        ..crate::mattermost::Channel::default()
    };
    state.set_channels(vec![
        mk_channel("read-newest", "O", 400),
        mk_channel("unread-oldest", "O", 100),
        mk_channel("read-oldest", "O", 50),
        mk_channel("unread-newest", "O", 300),
    ]);
    state.set_direct_channels(vec![
        mk_channel("dm-read", "D", 350),
        mk_channel("dm-unread", "D", 150),
    ]);
    state.unread.unread.insert(
        "unread-oldest".to_owned(),
        crate::mattermost::ChannelUnread {
            msg_count: 1,
            ..Default::default()
        },
    );
    state.unread.unread.insert(
        "unread-newest".to_owned(),
        crate::mattermost::ChannelUnread {
            msg_count: 1,
            ..Default::default()
        },
    );
    state.unread.unread.insert(
        "dm-unread".to_owned(),
        crate::mattermost::ChannelUnread {
            mention_count: 1,
            ..Default::default()
        },
    );
    let mk_thread = |id: &str, last_reply_at: i64, unread_replies: i64| UserThread {
        id: id.to_owned(),
        reply_count: 1,
        last_reply_at,
        last_viewed_at: 0,
        unread_replies,
        unread_mentions: 0,
        post: crate::mattermost::Post {
            id: id.to_owned().into(),
            user_id: "u1".into(),
            channel_id: "read-newest".into(),
            message: id.into(),
            create_at: 10,
            edit_at: 0,
            root_id: "".into(),
            reply_count: 0,
            is_pinned: false,
            file_ids: Vec::new(),
            metadata: Default::default(),
            props: Default::default(),
            post_type: String::new(),
            username: "Alice".into(),
        },
        last_reply: None,
    };
    state.threads.threads = vec![
        mk_thread("thread-read-newest", 500, 0),
        mk_thread("thread-unread", 200, 1),
    ];

    let previews = crate::preview::PreviewCache::default();
    let rows = build_conversation_rows(&state, &previews, true);
    let ids = rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            "unread-newest",
            "thread-unread",
            "dm-unread",
            "unread-oldest",
            "thread-read-newest",
            "read-newest",
            "dm-read",
            "read-oldest",
        ]
    );

    let rows = build_conversation_rows(&state, &previews, false);
    let ids = rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            "thread-read-newest",
            "read-newest",
            "dm-read",
            "unread-newest",
            "thread-unread",
            "dm-unread",
            "unread-oldest",
            "read-oldest",
        ]
    );
}
