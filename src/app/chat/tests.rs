use super::profile::*;
use super::*;

mod attachment_tests {
    use super::*;

    #[test]
    fn attachment_composer_keys_distinguish_channels_and_threads() {
        assert_eq!(channel_composer_key("channel"), "channel:channel");
        assert_eq!(
            thread_composer_key("channel", "root"),
            "thread:channel:root"
        );
        assert_ne!(
            channel_composer_key("channel"),
            thread_composer_key("channel", "root")
        );
    }

    #[test]
    fn removing_one_attachment_preserves_the_others() {
        let first = std::path::PathBuf::from("first.txt");
        let second = std::path::PathBuf::from("second.txt");
        let mut attachments = HashMap::from([(
            "channel:one".to_owned(),
            vec![first.clone(), second.clone()],
        )]);

        assert!(!remove_selected_files(
            &mut attachments,
            "channel:one",
            &[first]
        ));
        assert_eq!(attachments["channel:one"], vec![second.clone()]);

        assert!(remove_selected_files(
            &mut attachments,
            "channel:one",
            &[second]
        ));
        assert!(!attachments.contains_key("channel:one"));
    }

    #[test]
    fn merging_attachments_filters_non_files_dedupes_and_caps_the_list() {
        let dir = std::env::temp_dir().join(format!(
            "mmzero-attachment-test-{}-{:016x}",
            std::process::id(),
            getrandom::u64().expect("system random source is unavailable")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = (0..MAX_ATTACHMENTS + 2)
            .map(|index| {
                let path = dir.join(format!("file-{index}.txt"));
                std::fs::write(&path, b"x").unwrap();
                path
            })
            .collect::<Vec<_>>();

        let mut selected = Vec::new();
        let (added, skipped) = merge_attachments(&mut selected, &paths);
        assert_eq!(added, MAX_ATTACHMENTS);
        assert_eq!(skipped, 2);

        let (added, skipped) = merge_attachments(&mut selected, &[paths[0].clone(), dir.clone()]);
        assert_eq!(added, 0);
        assert_eq!(skipped, 1);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}

use crate::mattermost::{CustomEmoji, CustomStatus, Reaction, UserPresence};
use crate::ui::TestContextExt;

fn sample_post(reply_count: i64) -> Post {
    Post {
        id: "post-1".to_owned().into(),
        user_id: "user-1".to_owned().into(),
        channel_id: "channel-1".to_owned().into(),
        message: "Hello".to_owned().into(),
        create_at: 1_700_000_000_000,
        edit_at: 0,
        root_id: String::new().into(),
        reply_count,
        is_pinned: false,
        file_ids: Vec::new(),
        metadata: crate::mattermost::PostMetadata::default(),
        props: Default::default(),
        post_type: String::new(),
        username: "Alice".to_owned().into(),
    }
}

fn sample_profile() -> UserProfile {
    UserProfile {
        id: "user-1".to_owned(),
        username: "alice".to_owned(),
        author_name: "Alice Example".to_owned(),
        first_name: "Alice".to_owned(),
        last_name: "Example".to_owned(),
        nickname: "Ali".to_owned(),
        position: "Engineer".to_owned(),
        email: "alice@example.org".to_owned(),
        locale: "en".to_owned(),
        roles: "system_user system_admin".to_owned(),
        auth_service: "ldap".to_owned(),
        create_at: 1_700_000_000_000,
        update_at: 1_700_000_100_000,
        delete_at: 0,
        timezone: "Europe/Berlin".to_owned(),
        status: Some(UserPresence {
            status: "online".to_owned(),
            manual: false,
            last_activity_at: 1_700_000_200_000,
            dnd_end_time: 0,
        }),
        custom_status: Some(CustomStatus {
            emoji: "calendar".to_owned(),
            text: "In a meeting".to_owned(),
            expires_at: "2999-01-01T00:00:00Z".to_owned(),
        }),
    }
}

#[test]
fn message_author_uses_the_prepared_full_name() {
    let mut post = sample_post(0);
    post.username = "Alice Example".to_owned().into();
    let (texts, action, _) = message_frame(&egui::Context::default(), &post, true, Vec::new());

    assert_eq!(action, MessageAction::None);
    assert!(has_text(&texts, "Alice Example"));
    assert!(!has_text(&texts, "Alice"));
}

#[test]
fn message_author_uses_fallback_username_when_full_name_is_unavailable() {
    let mut post = sample_post(0);
    post.username = "alice-login".to_owned().into();
    let (texts, _, _) = message_frame(&egui::Context::default(), &post, true, Vec::new());

    assert!(has_text(&texts, "alice-login"));
}

#[test]
fn an_edited_message_shows_the_edited_marker() {
    let mut post = sample_post(0);
    post.edit_at = 1_700_000_100_000;
    let ctx = egui::Context::default();
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());

    assert!(has_text(&texts, "(edited)"), "{texts:?}");
}

#[test]
fn join_leave_messages_are_hidden_only_when_enabled() {
    let regular = sample_post(0);
    let mut join = sample_post(0);
    join.post_type = "system_join_channel".to_owned();
    let mut leave = sample_post(0);
    leave.post_type = "system_leave_channel".to_owned();
    let mut header = sample_post(0);
    header.post_type = "system_header_change".to_owned();

    assert!(!post_is_hidden(&regular, true));
    assert!(post_is_hidden(&join, true));
    assert!(post_is_hidden(&leave, true));
    assert!(!post_is_hidden(&join, false));
    assert!(!post_is_hidden(&header, true));
}

#[test]
fn only_own_regular_posts_can_be_edited() {
    let post = sample_post(0);
    assert!(super::message::can_edit_post(&post, true));
    assert!(!super::message::can_edit_post(&post, false));

    let mut system = sample_post(0);
    system.post_type = "system_join_channel".to_owned();
    assert!(!super::message::can_edit_post(&system, true));
}

#[test]
fn the_authors_message_menu_allows_editing() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let (texts, _, _) = message_frame_owned(&ctx, &post, Vec::new());
    let pos = text_rect(&texts, "Hello").left_center();
    message_frame_owned(&ctx, &post, vec![egui::Event::PointerMoved(pos)]);
    message_frame_owned(&ctx, &post, vec![secondary(pos, true)]);
    let (_, action, _) = message_frame_owned(&ctx, &post, vec![secondary(pos, false)]);

    let MessageAction::ShowThreadMenu { can_edit, .. } = action else {
        panic!("expected a message context menu");
    };
    assert!(can_edit);
}

type RenderedText = (String, egui::Pos2, egui::Vec2);

fn raw_input(events: Vec<egui::Event>) -> egui::RawInput {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(360.0, 220.0),
        )),
        ..Default::default()
    };
    input.events.extend(events);
    input
}

fn collect_texts(shape: &egui::epaint::Shape, texts: &mut Vec<RenderedText>) {
    match shape {
        egui::epaint::Shape::Text(text) => {
            texts.push((text.galley.text().to_owned(), text.pos, text.galley.size()))
        }
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, texts);
            }
        }
        _ => {}
    }
}

fn rendered_texts(output: &egui::FullOutput) -> Vec<RenderedText> {
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_texts(&clipped.shape, &mut texts);
    }
    texts
}

fn copied_text(output: &egui::FullOutput) -> Option<String> {
    output
        .platform_output
        .commands
        .iter()
        .find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
}

fn has_text(texts: &[RenderedText], needle: &str) -> bool {
    texts.iter().any(|(text, _, _)| text == needle)
}

fn text_rect(texts: &[RenderedText], needle: &str) -> egui::Rect {
    texts
        .iter()
        .find(|(text, _, _)| text == needle)
        .map(|(_, pos, size)| egui::Rect::from_min_size(*pos, *size))
        .unwrap_or_else(|| panic!("{needle:?} was not rendered: {texts:?}"))
}

fn primary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn message_frame(
    ctx: &egui::Context,
    post: &Post,
    can_open_thread: bool,
    events: Vec<egui::Event>,
) -> (Vec<RenderedText>, MessageAction, Option<String>) {
    let mut images = ImageCache::default();
    message_frame_with_images(ctx, post, can_open_thread, events, &mut images, true)
}

fn message_frame_with_images(
    ctx: &egui::Context,
    post: &Post,
    can_open_thread: bool,
    events: Vec<egui::Event>,
    images: &mut ImageCache,
    load_images: bool,
) -> (Vec<RenderedText>, MessageAction, Option<String>) {
    message_frame_with_custom(
        ctx,
        post,
        can_open_thread,
        events,
        images,
        load_images,
        &CustomEmojiState::default(),
    )
}

fn message_frame_with_custom(
    ctx: &egui::Context,
    post: &Post,
    can_open_thread: bool,
    events: Vec<egui::Event>,
    images: &mut ImageCache,
    load_images: bool,
    custom_emoji: &CustomEmojiState,
) -> (Vec<RenderedText>, MessageAction, Option<String>) {
    message_frame_with_owner(
        ctx,
        post,
        can_open_thread,
        false,
        events,
        images,
        load_images,
        custom_emoji,
        &mut crate::state::ReactorNamesState::default(),
    )
}

fn message_frame_owned(
    ctx: &egui::Context,
    post: &Post,
    events: Vec<egui::Event>,
) -> (Vec<RenderedText>, MessageAction, Option<String>) {
    message_frame_with_owner(
        ctx,
        post,
        true,
        true,
        events,
        &mut ImageCache::default(),
        true,
        &CustomEmojiState::default(),
        &mut crate::state::ReactorNamesState::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn message_frame_with_owner(
    ctx: &egui::Context,
    post: &Post,
    can_open_thread: bool,
    is_own: bool,
    events: Vec<egui::Event>,
    images: &mut ImageCache,
    load_images: bool,
    custom_emoji: &CustomEmojiState,
    reactor_names: &mut crate::state::ReactorNamesState,
) -> (Vec<RenderedText>, MessageAction, Option<String>) {
    ctx.add_plugin(SelectionCapture::new());
    let mut markdown = MarkdownCache::default();
    let mut emoji_textures = EmojiTextures::default();
    let mut heights = HeightCache::default();
    let mut reactions = ReactionCache::default();
    let mut presence = crate::state::PresenceState::default();
    let mut caches = CardCaches {
        images,
        markdown: &mut markdown,
        emoji_textures: &mut emoji_textures,
        custom_emoji,
        heights: &mut heights,
        reactions: &mut reactions,
    };
    let mut card_context = CardContext {
        current_user_id: Some("me"),
        caches: &mut caches,
        presence: &mut presence,
        reactor_names,
        load_images,
    };
    let action = std::cell::RefCell::new(MessageAction::None);
    let output = ctx.run_test_ui(raw_input(events), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            action.replace(message_card(
                ui,
                post,
                can_open_thread,
                is_own,
                &mut card_context,
            ));
        });
    });
    (
        rendered_texts(&output),
        action.into_inner(),
        copied_text(&output),
    )
}

fn image_post() -> (Post, FileAttachment) {
    let mut post = sample_post(0);
    let file = FileAttachment {
        id: "file-1".to_owned(),
        name: "photo.jpg".to_owned(),
        extension: "jpg".to_owned(),
        mime_type: "image/jpeg".to_owned(),
        size: 2048,
        width: 800,
        height: 600,
    };
    post.metadata.files.push(file.clone());
    (post, file)
}

#[test]
fn only_clicking_the_author_requests_a_profile() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let pos = text_rect(&texts, "Alice").center();

    let (_, hover_action, _) =
        message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    assert_eq!(hover_action, MessageAction::None);
    let (_, action, _) = message_frame(
        &ctx,
        &post,
        true,
        vec![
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
        ],
    );
    assert!(
        matches!(action, MessageAction::OpenUserProfile { user_id, fallback_name, .. } if user_id == "user-1" && fallback_name == "Alice")
    );
}

#[test]
fn profile_popup_remains_open_while_pointer_moves_away() {
    let ctx = egui::Context::default();
    let popup_id = ctx
        .viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new("author-profile-popup"));
    let anchor = egui::Rect::from_min_size(egui::pos2(80.0, 80.0), egui::vec2(70.0, 20.0));
    let mut card = Some(ProfileCardState {
        user_id: "u1".to_owned(),
        anchor,
        fallback_name: "Alice".to_owned(),
        opened_frame: ctx.cumulative_frame_nr(),
    });
    let profiles = super::super::profiles::ProfileCache::default();
    let mut input = raw_input(Vec::new());
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(500.0, 700.0),
    ));
    ctx.run_test_ui(input, |ctx| {
        egui::Popup::open_id(ctx, popup_id);
        show_test_profile_popup(ctx, &mut card, &profiles);
    });
    assert!(card.is_some());

    let mut input = raw_input(vec![egui::Event::PointerMoved(egui::pos2(20.0, 20.0))]);
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(500.0, 700.0),
    ));
    ctx.run_test_ui(input, |ctx| {
        show_test_profile_popup(ctx, &mut card, &profiles)
    });
    assert!(card.is_some());
}

#[test]
fn profile_popup_closes_on_escape() {
    let ctx = egui::Context::default();
    let popup_id = ctx
        .viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new("author-profile-popup"));
    let anchor = egui::Rect::from_min_size(egui::pos2(80.0, 80.0), egui::vec2(70.0, 20.0));
    let mut card = Some(ProfileCardState {
        user_id: "u1".to_owned(),
        anchor,
        fallback_name: "Alice".to_owned(),
        opened_frame: ctx.cumulative_frame_nr(),
    });
    let profiles = super::super::profiles::ProfileCache::default();
    let mut input = raw_input(Vec::new());
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(500.0, 700.0),
    ));
    ctx.run_test_ui(input, |ctx| {
        egui::Popup::open_id(ctx, popup_id);
        show_test_profile_popup(ctx, &mut card, &profiles);
    });
    let mut input = raw_input(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: Some(egui::Key::Escape),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(500.0, 700.0),
    ));
    ctx.run_test_ui(input, |ctx| {
        show_test_profile_popup(ctx, &mut card, &profiles)
    });
    assert!(card.is_none());
}

#[test]
fn profile_popup_closes_on_outside_click() {
    let ctx = egui::Context::default();
    let popup_id = ctx
        .viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new("author-profile-popup"));
    let anchor = egui::Rect::from_min_size(egui::pos2(80.0, 80.0), egui::vec2(70.0, 20.0));
    let mut card = Some(ProfileCardState {
        user_id: "u1".to_owned(),
        anchor,
        fallback_name: "Alice".to_owned(),
        opened_frame: ctx.cumulative_frame_nr(),
    });
    let profiles = super::super::profiles::ProfileCache::default();
    let pos = egui::pos2(20.0, 20.0);
    let mut input = raw_input(vec![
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
    ]);
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(500.0, 700.0),
    ));
    ctx.run_test_ui(input, |ctx| {
        egui::Popup::open_id(ctx, popup_id);
        show_test_profile_popup(ctx, &mut card, &profiles);
    });
    assert!(card.is_some());
    let mut input = raw_input(vec![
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
    ]);
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(500.0, 700.0),
    ));
    ctx.run_test_ui(input, |ctx| {
        show_test_profile_popup(ctx, &mut card, &profiles)
    });
    assert!(card.is_none());
}

fn show_test_profile_popup(
    ctx: &egui::Context,
    card: &mut Option<ProfileCardState>,
    profiles: &super::super::profiles::ProfileCache,
) {
    let Some(state) = card.as_ref() else {
        return;
    };
    let user_id = state.user_id.clone();
    let name = state.fallback_name.clone();
    let anchor = state.anchor;
    let opened_frame = state.opened_frame;
    let current_frame = ctx.cumulative_frame_nr();
    let root_id = ctx.viewport_id().root_ui_id();
    let layer_id = egui::LayerId::new(
        egui::Order::Foreground,
        root_id.with_salt(egui::IdSalt::new("profile-card-layer")),
    );
    let id = root_id.with_salt(egui::IdSalt::new("author-profile-popup"));
    let mut images = ImageCache::default();
    let mut presence = crate::state::PresenceState::default();
    if let Some(popup) = egui::Popup::new(id, ctx.clone(), anchor, layer_id)
        .open(true)
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .width(360.0)
        .show(|ui| {
            profile_card(
                ui,
                &user_id,
                profiles.get(&user_id),
                &name,
                &mut images,
                &mut presence,
                false,
            )
        })
    {
        if current_frame > opened_frame
            && ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            ..
                        } if !popup.response.rect.contains(*pos)
                    )
                })
            })
        {
            *card = None;
        }
    } else {
        *card = None;
    }
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        *card = None;
    }
}

#[test]
fn profile_card_shows_selected_profile_fields_and_presence() {
    let ctx = egui::Context::default();
    let profile = sample_profile();
    let mut input = raw_input(Vec::new());
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(480.0, 700.0),
    ));
    let mut images = ImageCache::default();
    let mut presence = crate::state::PresenceState::default();
    let output = ctx.run_test_ui(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            profile_details(ui, &profile, &mut images, &mut presence, false);
        });
    });
    let texts = rendered_texts(&output);
    for expected in [
        "Alice Example",
        "@alice",
        ":calendar: In a meeting",
        "@alice",
        "Alice Example",
        "Ali",
        "Engineer",
        "alice@example.org",
        "System administrator",
        "Europe/Berlin",
        "LDAP",
        "Language",
        "en",
        "Online",
        "Member since",
        "Profile updated",
    ] {
        assert!(
            has_text(&texts, expected),
            "{expected:?} missing: {texts:?}"
        );
    }
}

#[test]
fn an_image_attachment_reserves_a_placeholder() {
    let ctx = egui::Context::default();
    let (post, _) = image_post();
    let (texts, action, _) = message_frame(&ctx, &post, true, Vec::new());
    assert!(has_text(&texts, "Image"), "{texts:?}");
    assert_eq!(action, MessageAction::None);
}

#[test]
fn a_covered_conversation_does_not_start_image_loads() {
    let ctx = egui::Context::default();
    let (post, file) = image_post();
    let mut images = ImageCache::default();
    let key = ImageKey::preview(&file.id);
    let (texts, action, _) =
        message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, false);
    assert!(has_text(&texts, "Image"), "{texts:?}");
    assert_eq!(action, MessageAction::None);
    assert!(
        matches!(images.peek(&key), ImageSlot::Missing),
        "an image behind the viewer was requested"
    );
}

#[test]
fn clicking_an_unloaded_image_placeholder_opens_the_viewer() {
    let ctx = egui::Context::default();
    let (post, file) = image_post();
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let pos = text_rect(&texts, "Image").center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, true, vec![primary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(pos, false)]);
    assert_eq!(
        action,
        MessageAction::OpenImage {
            files: vec![file],
            index: 0,
        }
    );
}

#[test]
fn clicking_a_loading_placeholder_opens_the_viewer() {
    let ctx = egui::Context::default();
    let (post, file) = image_post();
    let mut images = ImageCache::default();
    let key = ImageKey::preview(&file.id);
    assert!(images.request(key));
    let (texts, _, _) = message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, true);
    let pos = text_rect(&texts, "Loading image…").center();
    message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![egui::Event::PointerMoved(pos)],
        &mut images,
        true,
    );
    message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![primary(pos, true)],
        &mut images,
        true,
    );
    let (_, action, _) = message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![primary(pos, false)],
        &mut images,
        true,
    );
    assert_eq!(
        action,
        MessageAction::OpenImage {
            files: vec![file],
            index: 0,
        }
    );
}

#[test]
fn clicking_a_failed_placeholder_opens_the_viewer_and_retries() {
    let ctx = egui::Context::default();
    let (post, file) = image_post();
    let mut images = ImageCache::default();
    let key = ImageKey::preview(&file.id);
    assert!(images.request(key.clone()));
    images.fail(key.clone());
    let (texts, _, _) = message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, true);
    let pos = text_rect(&texts, "Failed to load image").center();
    message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![egui::Event::PointerMoved(pos)],
        &mut images,
        true,
    );
    message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![primary(pos, true)],
        &mut images,
        true,
    );
    let (_, action, _) = message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![primary(pos, false)],
        &mut images,
        true,
    );
    assert_eq!(
        action,
        MessageAction::OpenImage {
            files: vec![file],
            index: 0,
        }
    );
    assert!(
        matches!(images.peek(&key), ImageSlot::Loading),
        "the failed preview was not retried"
    );
}

#[test]
fn opening_the_second_image_carries_the_whole_message_gallery() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    let first = FileAttachment {
        id: "file-1".to_owned(),
        name: "first.jpg".to_owned(),
        extension: "jpg".to_owned(),
        mime_type: "image/jpeg".to_owned(),
        size: 1024,
        width: 800,
        height: 100,
    };
    let second = FileAttachment {
        id: "file-2".to_owned(),
        name: "second.jpg".to_owned(),
        extension: "jpg".to_owned(),
        mime_type: "image/jpeg".to_owned(),
        size: 2048,
        width: 800,
        height: 100,
    };
    post.metadata.files.push(first.clone());
    post.metadata.files.push(second.clone());

    let mut images = ImageCache::default();
    let first_key = ImageKey::preview(&first.id);
    assert!(images.request(first_key.clone()));
    images.fail(first_key);

    let (texts, _, _) = message_frame_with_images(&ctx, &post, true, Vec::new(), &mut images, true);
    let pos = text_rect(&texts, "Image").center();
    message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![egui::Event::PointerMoved(pos)],
        &mut images,
        true,
    );
    message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![primary(pos, true)],
        &mut images,
        true,
    );
    let (_, action, _) = message_frame_with_images(
        &ctx,
        &post,
        true,
        vec![primary(pos, false)],
        &mut images,
        true,
    );
    assert_eq!(
        action,
        MessageAction::OpenImage {
            files: vec![first, second],
            index: 1,
        }
    );
}

#[test]
fn a_non_image_attachment_is_listed_with_its_size() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.metadata.files.push(FileAttachment {
        id: "file-1".to_owned(),
        name: "report.pdf".to_owned(),
        extension: "pdf".to_owned(),
        mime_type: "application/pdf".to_owned(),
        size: 2048,
        ..FileAttachment::default()
    });
    let (texts, action, _) = message_frame(&ctx, &post, true, Vec::new());
    assert!(
        texts.iter().any(|(text, _, _)| text.contains("report.pdf")),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|(text, _, _)| text.contains("2.0 KiB")),
        "{texts:?}"
    );
    assert_eq!(action, MessageAction::None);
}

#[test]
fn clicking_download_requests_the_non_image_attachment() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    let file = FileAttachment {
        id: "file-1".to_owned(),
        name: "report.pdf".to_owned(),
        extension: "pdf".to_owned(),
        mime_type: "application/pdf".to_owned(),
        size: 2048,
        ..FileAttachment::default()
    };
    post.metadata.files.push(file.clone());
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let pos = text_rect(&texts, "Download").center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, true, vec![primary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(pos, false)]);
    assert_eq!(action, MessageAction::DownloadFile(file));
}

#[test]
fn forced_bottom_scroll_reaches_the_latest_content() {
    let ctx = egui::Context::default();
    for frame in 0..3 {
        let mut reached_latest = false;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let output = egui::ScrollArea::vertical()
                    .id_salt("forced-bottom-test")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .animated(false)
                    .show(ui, |ui| {
                        for index in 0..200 {
                            ui.label(format!("message {index}"));
                        }
                        ui.scroll_to_cursor_animation(
                            Some(egui::Align::BOTTOM),
                            egui::style::ScrollAnimation::none(),
                        );
                    });
                reached_latest = output.state.clamped_offset().y + output.inner_rect.height()
                    >= output.content_size.y - 12.0;
            });
        });
        assert!(
            reached_latest,
            "frame {frame}: scroll area did not reach the bottom"
        );
    }
}

#[test]
fn thread_screen_composer_and_reply_controls_fit_first_frame() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));
    let mut composer_rect = None;
    let mut back_rect = None;
    let mut draft = String::new();
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let _ = ctx.run_test_ui(input, |ctx| {
        egui::Panel::bottom("thread-screen-test-composer")
            .default_size(ui::composer_panel_height(ctx))
            .show(ctx, |ui| {
                let _ = ui::composer_row(
                    ui,
                    &mut draft,
                    "Reply in thread…",
                    "Reply",
                    true,
                    crate::settings::SendShortcut::CtrlEnter,
                );
                composer_rect = Some(ui.min_rect());
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                back_rect = Some(ui.button("← Back to channel").rect);
            });
            ui.separator();
            ui.add_space(240.0);
            let _ = ui.button("Show earlier replies");
        });
    });
    assert!(screen.contains_rect(composer_rect.unwrap()));
    assert!(screen.contains_rect(back_rect.unwrap()));
}

#[test]
fn a_thread_with_replies_keeps_the_reply_count_button() {
    let ctx = egui::Context::default();
    let (texts, action, _) = message_frame(&ctx, &sample_post(3), true, Vec::new());
    assert!(has_text(&texts, "3 replies"), "{texts:?}");
    assert_eq!(action, MessageAction::None);
}

#[test]
fn an_empty_thread_has_no_open_thread_button() {
    let ctx = egui::Context::default();
    let (texts, action, _) = message_frame(&ctx, &sample_post(0), true, Vec::new());
    assert!(!has_text(&texts, "Open thread"), "{texts:?}");
    assert_eq!(action, MessageAction::None);
}

#[test]
fn right_clicking_the_message_text_requests_the_thread_menu() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let pos = text_rect(&texts, "Hello").left_center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, true, vec![secondary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![secondary(pos, false)]);
    assert_eq!(
        action,
        MessageAction::ShowThreadMenu {
            pos,
            copy_text: None,
            links: Vec::new(),
            images: Vec::new(),
            message: "Hello".to_owned(),
            can_open_thread: true,
            can_edit: false,
            pinned: false,
        }
    );
}

#[test]
fn a_reply_card_does_not_offer_open_thread_from_the_channel_context_menu() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.root_id = "root-post".to_owned().into();
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let pos = text_rect(&texts, "Hello").center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, true, vec![secondary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![secondary(pos, false)]);
    let MessageAction::ShowThreadMenu {
        can_open_thread, ..
    } = action
    else {
        panic!("expected a message context menu");
    };
    assert!(!can_open_thread);
}

#[test]
fn right_click_without_selection_or_link_offers_copy_message_for_replies() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let (texts, _, _) = message_frame(&ctx, &post, false, Vec::new());
    let pos = text_rect(&texts, "Hello").center();
    message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, false, vec![secondary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, false, vec![secondary(pos, false)]);
    assert_eq!(
        action,
        MessageAction::ShowThreadMenu {
            pos,
            copy_text: None,
            links: Vec::new(),
            images: Vec::new(),
            message: "Hello".to_owned(),
            can_open_thread: false,
            can_edit: false,
            pinned: false,
        }
    );
}

#[test]
fn right_clicking_a_hyperlink_requests_a_link_copy_menu() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.message = "[Docs](https://example.com/docs)".to_owned().into();
    let (texts, _, _) = message_frame(&ctx, &post, false, Vec::new());
    let pos = text_rect(&texts, "Docs").center();
    message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, false, vec![secondary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, false, vec![secondary(pos, false)]);
    assert_eq!(
        action,
        MessageAction::ShowThreadMenu {
            pos,
            copy_text: None,
            links: vec!["https://example.com/docs".to_owned()],
            images: Vec::new(),
            message: "[Docs](https://example.com/docs)".to_owned(),
            can_open_thread: false,
            can_edit: false,
            pinned: false,
        }
    );
}

#[test]
fn right_clicking_a_message_with_images_carries_them_for_copying() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.metadata.files = vec![
        sample_image(),
        FileAttachment {
            id: "file-2".to_owned(),
            name: "notes.txt".to_owned(),
            mime_type: "text/plain".to_owned(),
            ..FileAttachment::default()
        },
    ];
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let pos = text_rect(&texts, "Hello").center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, true, vec![secondary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![secondary(pos, false)]);
    let MessageAction::ShowThreadMenu { images, .. } = action else {
        panic!("expected a message context menu");
    };
    assert_eq!(images, vec![sample_image()]);
}

#[test]
fn right_click_after_selecting_text_carries_only_that_selection() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let (texts, _, _) = message_frame(&ctx, &post, false, Vec::new());
    let rect = text_rect(&texts, "Hello");
    let from = rect.left_center() + egui::vec2(1.0, 0.0);
    let to = rect.right_center() - egui::vec2(1.0, 0.0);
    message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(from)]);
    message_frame(&ctx, &post, false, vec![primary(from, true)]);
    message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(to)]);
    message_frame(&ctx, &post, false, vec![primary(to, false)]);
    message_frame(&ctx, &post, false, vec![egui::Event::PointerMoved(to)]);
    message_frame(&ctx, &post, false, vec![secondary(to, true)]);
    let (_, action, _) = message_frame(&ctx, &post, false, vec![secondary(to, false)]);
    assert_eq!(
        action,
        MessageAction::ShowThreadMenu {
            pos: to,
            copy_text: Some("Hello".to_owned()),
            links: Vec::new(),
            images: Vec::new(),
            message: "Hello".to_owned(),
            can_open_thread: false,
            can_edit: false,
            pinned: false,
        }
    );
    let (_, _, copied) = message_frame(&ctx, &post, false, vec![egui::Event::Copy]);
    assert_eq!(copied.as_deref(), Some("Hello"));
}

#[test]
fn dragging_over_the_message_text_copies_the_selection() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let rect = text_rect(&texts, "Hello");
    let from = rect.left_center() + egui::vec2(1.0, 0.0);
    let to = rect.right_center() - egui::vec2(1.0, 0.0);
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(from)]);
    message_frame(&ctx, &post, true, vec![primary(from, true)]);
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(to)]);
    message_frame(&ctx, &post, true, vec![primary(to, false)]);
    let (_, _, copied) = message_frame(&ctx, &post, true, vec![egui::Event::Copy]);
    assert_eq!(copied.as_deref(), Some("Hello"));
}

#[test]
fn the_reply_count_button_opens_the_thread() {
    let ctx = egui::Context::default();
    let post = sample_post(3);
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let center = text_rect(&texts, "3 replies").center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(center)]);
    message_frame(&ctx, &post, true, vec![primary(center, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(center, false)]);
    assert_eq!(action, MessageAction::OpenThread);
}

fn sample_image() -> FileAttachment {
    FileAttachment {
        id: "file-1".to_owned(),
        name: "photo.png".to_owned(),
        mime_type: "image/png".to_owned(),
        width: 640,
        height: 480,
        ..FileAttachment::default()
    }
}

fn sample_menu() -> Option<ThreadMenu> {
    Some(ThreadMenu {
        post_id: "post-1".to_owned(),
        channel_id: "channel-1".to_owned(),
        view_thread_id: None,
        copy_text: Some("Hello".to_owned()),
        links: Vec::new(),
        images: Vec::new(),
        message: "Hello".to_owned(),
        can_open_thread: true,
        can_edit: true,
        pinned: false,
        followed: false,
        follow_pending: false,
        pos: egui::pos2(80.0, 80.0),
        fresh: true,
    })
}

fn menu_frame(
    ctx: &egui::Context,
    menu: &mut Option<ThreadMenu>,
    events: Vec<egui::Event>,
) -> (Vec<RenderedText>, Option<ThreadMenuAction>, Option<String>) {
    let mut opened = None;
    let output = ctx.run_test_ui(raw_input(events), |ctx| {
        opened = thread_context_menu(ctx, menu);
    });
    (rendered_texts(&output), opened, copied_text(&output))
}

fn open_menu(ctx: &egui::Context, menu: &mut Option<ThreadMenu>) -> Vec<RenderedText> {
    menu_frame(ctx, menu, Vec::new());
    menu_frame(ctx, menu, Vec::new()).0
}

#[test]
fn reaction_chips_show_group_counts_and_toggle_the_users_own_reaction() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.metadata.reactions = vec![
        Reaction {
            user_id: "me".into(),
            post_id: "post-1".into(),
            emoji_name: "smile".to_owned(),
            create_at: 1,
        },
        Reaction {
            user_id: "u2".into(),
            post_id: "post-1".into(),
            emoji_name: "smile".to_owned(),
            create_at: 2,
        },
        Reaction {
            user_id: "u2".into(),
            post_id: "post-1".into(),
            emoji_name: "+1".to_owned(),
            create_at: 3,
        },
    ];
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    assert!(has_text(&texts, "2"), "{texts:?}");
    let pos = text_rect(&texts, "2").center();
    message_frame(&ctx, &post, true, vec![egui::Event::PointerMoved(pos)]);
    message_frame(&ctx, &post, true, vec![primary(pos, true)]);
    let (_, action, _) = message_frame(&ctx, &post, true, vec![primary(pos, false)]);
    assert_eq!(
        action,
        MessageAction::ToggleReaction {
            post_id: "post-1".to_owned(),
            emoji_name: "smile".to_owned(),
            own: true,
        }
    );
}

#[test]
fn reaction_hash_includes_reaction_timestamps() {
    let mut post = sample_post(0);
    post.metadata.reactions = vec![Reaction {
        user_id: "u1".into(),
        post_id: "post-1".into(),
        emoji_name: "smile".to_owned(),
        create_at: 100,
    }];
    let base = super::message::reaction_hash(&post);
    post.metadata.reactions[0].create_at = 200;
    assert_ne!(base, super::message::reaction_hash(&post));
}

#[test]
fn reaction_cache_invalidates_when_a_reaction_timestamp_changes() {
    let mut cache = ReactionCache::default();
    let mut post = sample_post(0);
    post.metadata.reactions = vec![Reaction {
        user_id: "u1".into(),
        post_id: "post-1".into(),
        emoji_name: "smile".to_owned(),
        create_at: 100,
    }];
    let hash_v1 = super::message::reaction_hash(&post);
    let create_at_v1 =
        cache.get_or_compute("post-1", hash_v1, &post.metadata.reactions, Some("me"))[0].reactors
            [0]
        .create_at;
    assert_eq!(create_at_v1, 100);

    post.metadata.reactions[0].create_at = 200;
    let hash_v2 = super::message::reaction_hash(&post);
    assert_ne!(hash_v1, hash_v2);
    let create_at_v2 =
        cache.get_or_compute("post-1", hash_v2, &post.metadata.reactions, Some("me"))[0].reactors
            [0]
        .create_at;
    assert_eq!(create_at_v2, 200);
}

#[test]
fn reaction_hover_panel_lists_reactors_with_names_and_times() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.metadata.reactions = vec![
        Reaction {
            user_id: "u2".into(),
            post_id: "post-1".into(),
            emoji_name: "smile".to_owned(),
            create_at: 1,
        },
        Reaction {
            user_id: "u3".into(),
            post_id: "post-1".into(),
            emoji_name: "smile".to_owned(),
            create_at: 2,
        },
        Reaction {
            user_id: "u4".into(),
            post_id: "post-1".into(),
            emoji_name: "smile".to_owned(),
            create_at: 3,
        },
    ];
    let mut reactor_names = crate::state::ReactorNamesState::default();
    reactor_names.mark_visible("u3");
    reactor_names.mark_visible("u4");
    let (request_id, _) = reactor_names
        .take_request(std::time::Instant::now())
        .unwrap();
    let result: Result<Vec<(String, Option<String>)>, crate::mattermost::ApiError> =
        Ok(vec![("u3".to_owned(), Some("Bob".to_owned()))]);
    assert!(reactor_names.complete_request(request_id, &result, std::time::Instant::now()));

    let mut images = ImageCache::default();
    let custom_emoji = CustomEmojiState::default();
    let (texts, _, _) = message_frame_with_owner(
        &ctx,
        &post,
        true,
        false,
        Vec::new(),
        &mut images,
        true,
        &custom_emoji,
        &mut reactor_names,
    );
    let pos = text_rect(&texts, "3").center();
    let hover = vec![egui::Event::PointerMoved(pos)];
    // The first hover frame only runs egui's tooltip sizing pass, which measures the panel
    // without painting it; the panel is painted on the following frame.
    message_frame_with_owner(
        &ctx,
        &post,
        true,
        false,
        hover.clone(),
        &mut images,
        true,
        &custom_emoji,
        &mut reactor_names,
    );
    let (texts, _, _) = message_frame_with_owner(
        &ctx,
        &post,
        true,
        false,
        hover,
        &mut images,
        true,
        &custom_emoji,
        &mut reactor_names,
    );
    assert!(has_text(&texts, "3 reactions"), "{texts:?}");
    assert!(has_text(&texts, "Bob"), "{texts:?}");
    assert!(has_text(&texts, "Loading\u{2026}"), "{texts:?}");
    assert!(
        has_text(&texts, crate::mattermost::UNKNOWN_USER),
        "{texts:?}"
    );
    let time = crate::display::format_full_local(3);
    assert!(has_text(&texts, &time), "{texts:?}");
}

#[test]
fn custom_emoji_reactions_fall_back_to_text_and_toggle() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.metadata.reactions = vec![Reaction {
        user_id: "me".into(),
        post_id: "post-1".into(),
        emoji_name: "party_parrot".to_owned(),
        create_at: 1,
    }];
    let mut custom = CustomEmojiState::default();
    custom.add(CustomEmoji {
        id: "emoji-1".into(),
        name: "party_parrot".to_owned(),
    });
    let mut images = ImageCache::default();
    let (texts, _, _) =
        message_frame_with_custom(&ctx, &post, true, Vec::new(), &mut images, true, &custom);
    assert!(has_text(&texts, ":party_parrot:"), "{texts:?}");

    let pos = text_rect(&texts, ":party_parrot:").center();
    message_frame_with_custom(
        &ctx,
        &post,
        true,
        vec![egui::Event::PointerMoved(pos)],
        &mut images,
        true,
        &custom,
    );
    message_frame_with_custom(
        &ctx,
        &post,
        true,
        vec![primary(pos, true)],
        &mut images,
        true,
        &custom,
    );
    let (_, action, _) = message_frame_with_custom(
        &ctx,
        &post,
        true,
        vec![primary(pos, false)],
        &mut images,
        true,
        &custom,
    );
    assert_eq!(
        action,
        MessageAction::ToggleReaction {
            post_id: "post-1".to_owned(),
            emoji_name: "party_parrot".to_owned(),
            own: true,
        }
    );
}

#[test]
fn the_message_menu_opens_the_reaction_picker() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Add reaction"), "{texts:?}");

    let center = text_rect(&texts, "Add reaction").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(matches!(
        opened,
        Some(ThreadMenuAction::AddReaction(ref post_id)) if post_id == "post-1"
    ));
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_opens_the_thread() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Open thread"), "{texts:?}");
    assert!(menu.is_some());

    let center = text_rect(&texts, "Open thread").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(matches!(
        opened,
        Some(ThreadMenuAction::OpenThread(ref post_id)) if post_id == "post-1"
    ));
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_follows_the_thread() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Follow thread"), "{texts:?}");
    assert!(menu.is_some());

    let center = text_rect(&texts, "Follow thread").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert_eq!(
        opened,
        Some(ThreadMenuAction::SetFollowing {
            thread_id: "post-1".to_owned(),
            following: true,
        })
    );
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_unfollows_the_thread() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().expect("sample menu").followed = true;
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Unfollow thread"), "{texts:?}");

    let center = text_rect(&texts, "Unfollow thread").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert_eq!(
        opened,
        Some(ThreadMenuAction::SetFollowing {
            thread_id: "post-1".to_owned(),
            following: false,
        })
    );
}

#[test]
fn the_message_menu_ignores_follow_clicks_while_a_request_is_pending() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().expect("sample menu").follow_pending = true;
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Follow thread"), "{texts:?}");

    let center = text_rect(&texts, "Follow thread").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert_eq!(opened, None);
}

#[test]
fn the_message_menu_offers_editing_for_the_authors_message() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Edit message"), "{texts:?}");
    assert!(menu.is_some());

    let center = text_rect(&texts, "Edit message").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(matches!(
        opened,
        Some(ThreadMenuAction::EditMessage {
            ref post_id,
            ref channel_id,
            ref message,
        }) if post_id == "post-1" && channel_id == "channel-1" && message == "Hello"
    ));
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_hides_editing_for_other_messages() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().can_edit = false;
    let texts = open_menu(&ctx, &mut menu);

    assert!(!has_text(&texts, "Edit message"), "{texts:?}");
}

#[test]
fn the_message_menu_offers_deletion_for_the_authors_message() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Delete message"), "{texts:?}");
    assert!(menu.is_some());

    let center = text_rect(&texts, "Delete message").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(matches!(
        opened,
        Some(ThreadMenuAction::DeleteMessage {
            ref post_id,
            ref channel_id,
        }) if post_id == "post-1" && channel_id == "channel-1"
    ));
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_hides_deletion_for_other_messages() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().can_edit = false;
    let texts = open_menu(&ctx, &mut menu);

    assert!(!has_text(&texts, "Delete message"), "{texts:?}");
}

#[test]
fn the_message_menu_copies_a_message_link() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Copy message link"), "{texts:?}");

    let center = text_rect(&texts, "Copy message link").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, action, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert_eq!(
        action,
        Some(ThreadMenuAction::CopyMessageLink("post-1".to_owned()))
    );
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_copies_only_the_selected_text() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().copy_text = Some("Hello".to_owned());
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Copy"), "{texts:?}");

    let center = text_rect(&texts, "Copy").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(opened.is_none(), "copying must not open the thread");
    assert_eq!(copied.as_deref(), Some("Hello"));
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_copies_a_single_image() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().images = vec![sample_image()];
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Copy image"), "{texts:?}");

    let center = text_rect(&texts, "Copy image").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, action, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert_eq!(action, Some(ThreadMenuAction::CopyImage(sample_image())));
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn the_message_menu_hides_image_copying_without_images() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);

    assert!(!has_text(&texts, "Copy image"), "{texts:?}");
}

#[test]
fn the_message_menu_pins_and_unpins_the_message() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Pin message"), "{texts:?}");
    let center = text_rect(&texts, "Pin message").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, action, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(matches!(
        action,
        Some(ThreadMenuAction::SetPinned {
            ref channel_id,
            ref post_id,
            pinned: true,
        }) if channel_id == "channel-1" && post_id == "post-1"
    ));
    assert!(menu.is_none());

    let mut menu = sample_menu();
    menu.as_mut().unwrap().pinned = true;
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Unpin message"), "{texts:?}");
    let center = text_rect(&texts, "Unpin message").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, action, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(matches!(
        action,
        Some(ThreadMenuAction::SetPinned { pinned: false, .. })
    ));
}
#[test]
fn thread_message_menu_allows_copy_without_open_thread() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().copy_text = None;
    menu.as_mut().unwrap().can_open_thread = false;
    let texts = open_menu(&ctx, &mut menu);
    assert!(!has_text(&texts, "Open thread"), "{texts:?}");
    assert!(has_text(&texts, "Copy message"), "{texts:?}");

    let center = text_rect(&texts, "Copy message").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, opened, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(opened.is_none());
    assert_eq!(copied.as_deref(), Some("Hello"));
    assert!(menu.is_none());
}

#[test]
fn message_menu_labels_the_fallback_as_copy_message() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().copy_text = None;
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Copy message"), "{texts:?}");
    assert!(menu.is_some());
}

#[test]
fn message_menu_copies_a_single_link_instead_of_selected_text() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu.as_mut().unwrap().links = vec!["https://example.com/path".to_owned()];
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Copy link"), "{texts:?}");

    let center = text_rect(&texts, "Copy link").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, _, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert_eq!(copied.as_deref(), Some("https://example.com/path"));
}

#[test]
fn message_menu_lists_multiple_links() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let state = menu.as_mut().unwrap();
    state.copy_text = None;
    state.links = vec![
        "https://one.test/a".to_owned(),
        "https://two.test/b".to_owned(),
    ];
    let texts = open_menu(&ctx, &mut menu);
    assert!(has_text(&texts, "Copy link"), "{texts:?}");

    let center = text_rect(&texts, "Copy link").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (texts, _, _) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    let texts = if has_text(&texts, "https://one.test/a") {
        texts
    } else {
        menu_frame(&ctx, &mut menu, Vec::new()).0
    };
    assert!(has_text(&texts, "https://one.test/a"), "{texts:?}");
    assert!(has_text(&texts, "https://two.test/b"), "{texts:?}");

    let item = text_rect(&texts, "https://one.test/a").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(item)]);
    menu_frame(&ctx, &mut menu, vec![primary(item, true)]);
    let (_, _, copied) = menu_frame(&ctx, &mut menu, vec![primary(item, false)]);
    assert_eq!(copied.as_deref(), Some("https://one.test/a"));
}

#[test]
fn the_message_menu_stays_open_until_it_is_dismissed() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    let outside = text_rect(&texts, "Open thread").left_top() - egui::vec2(40.0, 40.0);

    menu_frame(&ctx, &mut menu, Vec::new());
    assert!(menu.is_some());

    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(outside)]);
    menu_frame(&ctx, &mut menu, vec![primary(outside, true)]);
    menu_frame(&ctx, &mut menu, vec![primary(outside, false)]);
    assert!(menu.is_none(), "a click outside must close the menu");
}

#[test]
fn the_message_menu_closes_on_secondary_click_outside() {
    let ctx = egui::Context::default();
    ctx.add_plugin(SelectionCapture::new());
    let mut menu = sample_menu();
    let texts = open_menu(&ctx, &mut menu);
    let outside = text_rect(&texts, "Open thread").left_top() - egui::vec2(40.0, 40.0);

    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(outside)]);
    menu_frame(&ctx, &mut menu, vec![secondary(outside, true)]);
    menu_frame(&ctx, &mut menu, vec![secondary(outside, false)]);

    assert!(menu.is_none(), "a right click outside must close the menu");
}

#[test]
fn a_thread_menu_is_dismissed_when_its_thread_is_closed() {
    let mut menu = sample_menu();
    menu.as_mut().unwrap().view_thread_id = Some("thread-1".to_owned());
    let current = menu.as_ref().unwrap();
    assert!(menu_matches_view(
        current,
        Some("channel-1"),
        Some("thread-1")
    ));

    if menu
        .as_ref()
        .is_some_and(|menu| !menu_matches_view(menu, Some("channel-1"), None))
    {
        menu = None;
    }
    assert!(menu.is_none());
}

#[test]
fn the_message_menu_closes_on_escape() {
    let ctx = egui::Context::default();
    let mut menu = sample_menu();
    menu_frame(&ctx, &mut menu, Vec::new());
    let (_, opened, _) = menu_frame(
        &ctx,
        &mut menu,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(opened.is_none());
    assert!(menu.is_none(), "Escape must close the menu");
}

fn many_posts(count: usize) -> Vec<Post> {
    (0..count)
        .map(|i| {
            let mut post = sample_post(0);
            post.id = format!("post-{i}").into();
            post.message = format!("message {i}").into();
            post
        })
        .collect()
}

fn render_cull_frame(
    posts: &[Post],
    images: &mut ImageCache,
    markdown: &mut MarkdownCache,
    heights: &mut HeightCache,
    scroll_anchor: Option<&str>,
) -> (Vec<RenderedText>, f32) {
    let ctx = egui::Context::default();
    let content_height = std::cell::Cell::new(0.0);
    let mut emoji_textures = EmojiTextures::default();
    let mut reactions = ReactionCache::default();
    let mut presence = crate::state::PresenceState::default();
    let mut reactor_names = crate::state::ReactorNamesState::default();
    let custom_emoji = CustomEmojiState::default();
    let output = ctx.run_test_ui(raw_input(Vec::new()), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let output = egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let font_size = ui
                        .style()
                        .text_styles
                        .get(&egui::TextStyle::Body)
                        .map(|font_id| font_id.size)
                        .unwrap_or(12.0);
                    heights.prepare(
                        ui.clip_rect().width(),
                        font_size,
                        ui.ctx().pixels_per_point(),
                    );
                    let mut caches = CardCaches {
                        images,
                        markdown,
                        emoji_textures: &mut emoji_textures,
                        custom_emoji: &custom_emoji,
                        heights,
                        reactions: &mut reactions,
                    };
                    let mut card_context = CardContext {
                        current_user_id: None,
                        caches: &mut caches,
                        presence: &mut presence,
                        reactor_names: &mut reactor_names,
                        load_images: true,
                    };
                    for post in posts {
                        draw_or_cull_card(
                            ui,
                            post,
                            true,
                            false,
                            &mut card_context,
                            false,
                            scroll_anchor == Some(post.id.as_str()),
                        );
                    }
                });
            content_height.set(output.content_size.y);
        });
    });
    (rendered_texts(&output), content_height.get())
}

fn collect_filled_rects(
    shape: &egui::epaint::Shape,
    fill: egui::Color32,
    rects: &mut Vec<egui::Rect>,
) {
    match shape {
        egui::epaint::Shape::Rect(rect) if rect.fill == fill => rects.push(rect.rect),
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_filled_rects(shape, fill, rects);
            }
        }
        _ => {}
    }
}

#[test]
fn message_cards_fill_the_available_width() {
    let ctx = egui::Context::default();
    let post = sample_post(0);
    let available = std::cell::Cell::new(0.0);
    let mut images = ImageCache::default();
    let mut markdown = MarkdownCache::default();
    let mut emoji_textures = EmojiTextures::default();
    let mut heights = HeightCache::default();
    let mut reactions = ReactionCache::default();
    let mut presence = crate::state::PresenceState::default();
    let mut reactor_names = crate::state::ReactorNamesState::default();
    let custom_emoji = CustomEmojiState::default();
    let output = ctx.run_test_ui(raw_input(Vec::new()), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            available.set(ui.available_width());
            let mut caches = CardCaches {
                images: &mut images,
                markdown: &mut markdown,
                emoji_textures: &mut emoji_textures,
                custom_emoji: &custom_emoji,
                heights: &mut heights,
                reactions: &mut reactions,
            };
            let mut card_context = CardContext {
                current_user_id: Some("me"),
                caches: &mut caches,
                presence: &mut presence,
                reactor_names: &mut reactor_names,
                load_images: true,
            };
            let _ = message_card(ui, &post, true, false, &mut card_context);
        });
    });
    let fill = ctx.global_style().visuals.faint_bg_color;
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        collect_filled_rects(&clipped.shape, fill, &mut rects);
    }
    let width = rects
        .iter()
        .map(|rect| rect.width())
        .fold(0.0_f32, f32::max);
    assert!(
        width >= available.get() - 1.0,
        "card width {width} must fill available width {}",
        available.get()
    );
}

#[test]
fn culling_preserves_content_height_and_hides_offscreen_cards() {
    let posts = many_posts(400);
    let mut images = ImageCache::default();
    let mut markdown = MarkdownCache::default();
    let mut heights = HeightCache::default();

    cull_stats::reset();
    let (_, first_height) =
        render_cull_frame(&posts, &mut images, &mut markdown, &mut heights, None);
    let first_drawn = cull_stats::drawn();
    assert!(
        first_drawn >= 400,
        "the first frame draws every card, drawn={first_drawn}"
    );

    cull_stats::reset();
    let (_, second_height) =
        render_cull_frame(&posts, &mut images, &mut markdown, &mut heights, None);
    let second_drawn = cull_stats::drawn();
    let second_culled = cull_stats::culled();
    assert!(
        second_drawn < first_drawn && second_culled > 0,
        "off-screen cards must be culled, drawn={second_drawn} culled={second_culled}"
    );
    assert!(
        (first_height - second_height).abs() < 0.5,
        "culling must not change the content height: {first_height} vs {second_height}"
    );
}

#[test]
fn the_scroll_anchor_card_is_never_culled() {
    let posts = many_posts(400);
    let mut images = ImageCache::default();
    let mut markdown = MarkdownCache::default();
    let mut heights = HeightCache::default();

    render_cull_frame(&posts, &mut images, &mut markdown, &mut heights, None);

    cull_stats::reset();
    render_cull_frame(
        &posts,
        &mut images,
        &mut markdown,
        &mut heights,
        Some("post-399"),
    );
    let culled = cull_stats::culled();
    let drawn = cull_stats::drawn();
    assert!(culled > 0, "other off-screen cards are still culled");

    assert!(drawn >= 1, "the anchor card must be drawn, drawn={drawn}");
}

#[test]
fn height_cache_invalidates_on_message_and_layout_change() {
    let mut heights = HeightCache::default();
    heights.prepare(400.0, 12.0, 1.0);
    heights.insert("p".to_owned(), 1, 40.0);
    assert_eq!(heights.get("p", 1), Some(40.0));
    assert_eq!(heights.get("p", 2), None, "an edited message re-measures");

    heights.prepare(401.0, 12.0, 1.0);
    assert_eq!(heights.get("p", 1), None);

    heights.insert("p".to_owned(), 1, 40.0);
    heights.prepare(401.0, 14.0, 1.0);
    assert_eq!(heights.get("p", 1), None);
}

#[test]
fn the_jump_focus_ignores_the_initial_anchor_scroll() {
    assert!(!focus_cleared_by_scroll(
        true,
        false,
        true,
        20.0,
        Some(0.0),
        20.0,
        true
    ));
}

#[test]
fn the_jump_focus_clears_on_the_first_user_scroll() {
    assert!(focus_cleared_by_scroll(
        false,
        false,
        true,
        1.0,
        Some(0.0),
        0.0,
        false
    ));
    assert!(focus_cleared_by_scroll(
        false, true, false, 0.0, None, 0.0, false
    ));
    assert!(focus_cleared_by_scroll(
        false,
        false,
        true,
        0.0,
        Some(0.0),
        5.0,
        true
    ));
    assert!(!focus_cleared_by_scroll(
        false,
        false,
        false,
        5.0,
        Some(0.0),
        0.0,
        true
    ));
}

fn has_visible_stroke(shape: &egui::epaint::Shape) -> bool {
    match shape {
        egui::epaint::Shape::Rect(rect) => rect.stroke.width >= 2.0,
        egui::epaint::Shape::Vec(shapes) => shapes.iter().any(has_visible_stroke),
        _ => false,
    }
}

#[test]
fn a_secondary_click_outside_the_visible_history_is_ignored() {
    let card = egui::Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(300.0, 400.0));
    let clip = egui::Rect::from_min_size(egui::pos2(0.0, 200.0), egui::vec2(300.0, 300.0));

    assert!(
        !super::message::secondary_click_hits(card, clip, egui::pos2(10.0, 150.0)),
        "a click above the scroll viewport must not hit a scrolled-out card"
    );
    assert!(super::message::secondary_click_hits(
        card,
        clip,
        egui::pos2(10.0, 250.0)
    ));
    assert!(
        !super::message::secondary_click_hits(card, clip, egui::pos2(-10.0, 250.0)),
        "a click outside the card must not hit it"
    );
}

#[test]
fn the_favorite_star_alternates_outer_and_inner_points() {
    let center = egui::pos2(50.0, 50.0);
    let star = favorite_star_points(center, 10.0);
    assert_eq!(star.len(), 10);
    for index in (0..star.len()).step_by(2) {
        assert!(((star[index] - center).length() - 10.0).abs() < 0.01);
    }
    for index in (1..star.len()).step_by(2) {
        assert!((star[index] - center).length() < 10.0);
    }
    assert!((star[0].x - center.x).abs() < 0.01);
    assert!(star[0].y < center.y);
}

#[test]
fn the_focused_message_border_is_thick_enough_to_see() {
    let ctx = egui::Context::default();
    let output = ctx.run_test_ui(raw_input(Vec::new()), |ui| {
        draw_focus_border(
            ui,
            egui::Rect::from_min_size(egui::pos2(4.0, 4.0), egui::vec2(200.0, 50.0)),
        );
    });
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| has_visible_stroke(&clipped.shape)),
        "the focus border must be drawn with a visible stroke"
    );
}

#[test]
fn attachment_only_messages_render_their_text() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.message = String::new().into();
    post.props.attachments = vec![crate::mattermost::MessageAttachment {
        text: "**Attachment title**\n\nAttachment body".to_owned().into(),
        ..Default::default()
    }];
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    assert!(
        texts.iter().any(|(text, _, _)| text == "Attachment title"),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|(text, _, _)| text == "Attachment body"),
        "{texts:?}"
    );
}

fn member_frame(
    ctx: &egui::Context,
    user: &crate::mattermost::MentionUser,
    images: &mut ImageCache,
    events: Vec<egui::Event>,
) -> (Option<(String, egui::Rect, String)>, Vec<RenderedText>) {
    let clicked = std::cell::RefCell::new(None);
    let mut presence = crate::state::PresenceState::default();
    let output = ctx.run_test_ui(raw_input(events), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            clicked.replace(super::members::member_row(
                ui,
                user,
                images,
                &mut presence,
                true,
                40.0,
            ));
        });
    });
    (clicked.into_inner(), rendered_texts(&output))
}

#[test]
fn a_member_row_renders_the_chat_author_name() {
    let ctx = egui::Context::default();
    let user = crate::mattermost::MentionUser {
        id: "u1".to_owned(),
        username: "alice".to_owned(),
        display_name: "Ali".to_owned(),
        first_name: "Alice".to_owned(),
        last_name: "Smith".to_owned(),
        nickname: "Ali".to_owned(),
    };
    let mut images = ImageCache::default();
    let mut presence = crate::state::PresenceState::default();
    let output = ctx.run_test_ui(raw_input(Vec::new()), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            super::members::member_row(ui, &user, &mut images, &mut presence, true, 40.0);
        });
    });
    let texts = rendered_texts(&output);
    assert!(has_text(&texts, "Alice Smith"), "{texts:?}");
}

#[test]
fn clicking_a_member_row_targets_the_profile_card() {
    let ctx = egui::Context::default();
    let user = crate::mattermost::MentionUser {
        id: "u1".to_owned(),
        username: "alice".to_owned(),
        display_name: "Alice".to_owned(),
        first_name: "Alice".to_owned(),
        last_name: "Smith".to_owned(),
        nickname: String::new(),
    };
    let mut images = ImageCache::default();
    let pos = egui::pos2(60.0, 22.0);

    assert!(
        member_frame(&ctx, &user, &mut images, Vec::new())
            .0
            .is_none()
    );
    member_frame(
        &ctx,
        &user,
        &mut images,
        vec![egui::Event::PointerMoved(pos)],
    );
    member_frame(&ctx, &user, &mut images, vec![primary(pos, true)]);
    let (clicked, texts) = member_frame(&ctx, &user, &mut images, vec![primary(pos, false)]);
    let clicked = clicked.expect("the row click must open the profile card");

    assert_eq!(clicked.0, "u1");
    assert_eq!(clicked.2, "Alice Smith");
    let name = text_rect(&texts, "Alice Smith");
    assert!(
        clicked.1.contains(name.min) && clicked.1.contains(name.max),
        "the name must be laid out inside the row: {name:?} vs {:?}",
        clicked.1
    );
}

#[test]
fn live_presence_overrides_the_profile_status_snapshot() {
    use crate::mattermost::PresenceStatus;

    let ctx = egui::Context::default();
    let profile = sample_profile();
    let mut input = raw_input(Vec::new());
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(480.0, 700.0),
    ));
    let mut images = ImageCache::default();
    let mut presence = crate::state::PresenceState::default();
    presence.apply_status(
        &profile.id,
        PresenceStatus::OutOfOffice,
        std::time::Instant::now(),
    );
    let output = ctx.run_test_ui(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            profile_details(ui, &profile, &mut images, &mut presence, false);
        });
    });
    let texts = rendered_texts(&output);
    assert!(has_text(&texts, "Out of office"), "{texts:?}");
    assert!(!has_text(&texts, "Online"), "{texts:?}");
}

mod composer_menu_tests {
    use super::*;

    const EDITOR_ID: &str = ui::COMPOSER_INPUT_ID;

    fn pointer(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            pointer(pos, egui::PointerButton::Primary, true),
            pointer(pos, egui::PointerButton::Primary, false),
        ]
    }

    fn frame(
        ctx: &egui::Context,
        draft: &mut String,
        events: Vec<egui::Event>,
        menu: &mut Option<ComposerMenu>,
        editor_rect: &mut egui::Rect,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input, |ui| {
            let context = ui.ctx().clone();
            let click = context_secondary_click(&context);
            let mut mention = ui::MentionInputState::default();
            let outcome = ui::composer_row_with_mentions(
                ui,
                ui::ComposerRow {
                    draft: &mut *draft,
                    mention_state: &mut mention,
                    hint: "Write…",
                    send_label: "Send",
                    send_enabled: true,
                    attach_enabled: false,
                    enabled: true,
                    show_attach: true,
                    editor_id: None,
                    send_shortcut: crate::settings::SendShortcut::CtrlEnter,
                    users: &[],
                    loading: false,
                    error: None,
                    request_focus: false,
                    secondary_click: click,
                    spellcheck_ranges: &[],
                },
            );
            *editor_rect = outcome.editor_rect;
            show_composer_context_menu(
                menu,
                &context,
                outcome.editor_id,
                None,
                outcome.editor_rect,
                outcome.secondary_click,
                draft,
            );
        });
    }

    #[test]
    fn strikethrough_menu_item_wraps_the_selection() {
        let ctx = egui::Context::default();
        ctx.add_plugin(SelectionCapture::new());
        let mut menu = None;
        let mut draft = "hello world".to_owned();
        let mut editor_rect = egui::Rect::NOTHING;

        frame(&ctx, &mut draft, Vec::new(), &mut menu, &mut editor_rect);
        let editor_id = egui::Id::unique(EDITOR_ID);
        ctx.memory_mut(|memory| memory.request_focus(editor_id));
        ui::set_text_selection(&ctx, editor_id, 0..draft.chars().count());

        let pos = editor_rect.center();
        frame(
            &ctx,
            &mut draft,
            vec![
                pointer(pos, egui::PointerButton::Secondary, true),
                pointer(pos, egui::PointerButton::Secondary, false),
            ],
            &mut menu,
            &mut editor_rect,
        );
        assert!(menu.is_some(), "the right click did not open the menu");

        let formatting = super::composer::context_menu_item_rect(&ctx, "formatting")
            .expect("the Formatting item must exist");
        frame(
            &ctx,
            &mut draft,
            click(formatting.center()),
            &mut menu,
            &mut editor_rect,
        );

        frame(&ctx, &mut draft, Vec::new(), &mut menu, &mut editor_rect);
        let strikethrough = super::composer::context_menu_item_rect(&ctx, "strikethrough")
            .expect("the Strikethrough item must exist");
        frame(
            &ctx,
            &mut draft,
            click(strikethrough.center()),
            &mut menu,
            &mut editor_rect,
        );
        assert_eq!(draft, "~~hello world~~");
    }
}

#[test]
fn channel_description_preview_prefers_header_and_collapses_whitespace() {
    assert_eq!(channel_description_preview(None, None), None);
    assert_eq!(channel_description_preview(Some("   \n\t "), None), None);
    assert_eq!(
        channel_description_preview(None, Some("Team  updates\nweekly")),
        Some("Team updates weekly".to_owned())
    );
    assert_eq!(
        channel_description_preview(Some("Line 1\n  Line 2"), Some("Purpose text")),
        Some("Line 1 Line 2".to_owned())
    );
}

#[test]
fn channel_description_expands_on_click_and_renders_purpose_and_header() {
    let ctx = egui::Context::default();
    let mut markdown = MarkdownCache::default();
    let custom_emoji = CustomEmojiState::default();
    let header = Some("[Runbook](https://example.com/ops)");
    let purpose = Some("Incident response channel");

    let mut empty_height = 0.0;
    let _ = ctx.run_test_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let start = ui.cursor().top();
            assert!(!show_channel_description(
                ui,
                "ch-empty",
                None,
                None,
                false,
                &mut markdown,
                &custom_emoji,
            ));
            empty_height = ui.cursor().top() - start;
        });
    });
    assert_eq!(empty_height, 0.0);

    let mut preview_rect = egui::Rect::NOTHING;
    let _ = ctx.run_test_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let top = ui.cursor().top();
            let _ = show_channel_description(
                ui,
                "ch-1",
                header,
                purpose,
                false,
                &mut markdown,
                &custom_emoji,
            );
            preview_rect = egui::Rect::from_min_max(
                egui::pos2(ui.min_rect().left(), top),
                egui::pos2(ui.min_rect().left() + 80.0, ui.cursor().top()),
            );
        });
    });
    assert!(preview_rect.height() > 0.0);

    let mut toggled = false;
    let click = egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(preview_rect.center()),
            egui::Event::PointerButton {
                pos: preview_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: preview_rect.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..egui::RawInput::default()
    };
    let _ = ctx.run_test_ui(click, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            toggled = show_channel_description(
                ui,
                "ch-1",
                header,
                purpose,
                false,
                &mut markdown,
                &custom_emoji,
            );
        });
    });
    assert!(
        toggled,
        "clicking the preview line should expand the description"
    );

    let mut expanded_height = 0.0;
    let _ = ctx.run_test_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let top = ui.cursor().top();
            let _ = show_channel_description(
                ui,
                "ch-1",
                header,
                purpose,
                true,
                &mut markdown,
                &custom_emoji,
            );
            expanded_height = ui.cursor().top() - top;
        });
    });
    assert!(
        expanded_height > preview_rect.height(),
        "expanded description should show both purpose and header"
    );
}

#[test]
fn long_messages_wrap_inside_the_card() {
    let ctx = egui::Context::default();
    let mut post = sample_post(0);
    post.message = format!(
        "Не удалось получить ATF данные из harts: GitLabError: get_content_of_file req to <unknown> with data None failed: Action CMD IsServiceAllowed: {{\"service_name\":\"ymp-bsp-test-notifier\",\"resource\":{{\"instance\":\"gitlab.tel.yadro.com\",\"method\":\"get_content_of_file\",\"object\":\"soc-bsp-team/harts\"}},\"action\":\"get_content_of_file\",\"context\":\"gitlab\"}} for 'gitlab' is not available (status 403) {}",
        "x".repeat(500)
    )
    .into();
    let (texts, _, _) = message_frame(&ctx, &post, true, Vec::new());
    let max_right = texts
        .iter()
        .map(|(_, pos, size)| pos.x + size.x)
        .fold(0.0_f32, f32::max);
    assert!(
        max_right <= 353.0,
        "message text must stay inside the card: max right={max_right}, texts={texts:?}"
    );
}

#[test]
fn zz_debug_widths() {
    let ctx = egui::Context::default();
    crate::app::chrome::install_navigation_fonts(&ctx);
    crate::app::chrome::install_ui_icon_font(&ctx);
    let mut markdown = MarkdownCache::default();
    let custom = CustomEmojiState::default();
    let p = "message='Unauthorized', url='https://gitlab.tel.yadro.com/api/v4/projects/soc-bsp-t";
    let p2 = "message='Unauthorized', url='https://gitlab.tel.yadro.com/api/v4/projects/soc-bsp-te";
    for frame in 0..2 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(3000.0, 200.0),
            )),
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                markdown.render(ui, p, &custom);
                markdown.render(ui, p2, &custom);
            });
        });
        let texts = rendered_texts(&output);
        eprintln!("frame {frame} {texts:#?}");
    }
}
