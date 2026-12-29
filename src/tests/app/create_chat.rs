use super::*;
use crate::app::navigation::next_selection_index;
use crate::ui::TestContextExt;

fn user(id: &str, username: &str, first: &str, last: &str, nickname: &str) -> MentionUser {
    MentionUser {
        id: id.to_owned(),
        username: username.to_owned(),
        display_name: nickname.to_owned(),
        first_name: first.to_owned(),
        last_name: last.to_owned(),
        nickname: nickname.to_owned(),
    }
}

#[test]
fn slugs_are_generated_from_latin_names_and_drop_cyrillic() {
    assert_eq!(
        channel_name_from_display_name("Project Alpha"),
        "project-alpha"
    );
    assert_eq!(channel_name_from_display_name("  Café  "), "cafe");
    assert_eq!(channel_name_from_display_name("A--B"), "a--b");
    assert_eq!(channel_name_from_display_name("Проект Альфа"), "");
    assert_eq!(channel_name_from_display_name("Проект Alpha"), "alpha");
    assert_eq!(channel_name_from_display_name("a_b"), "a_b");
    assert_eq!(channel_name_from_display_name("_Team"), "team");
    assert_eq!(channel_name_from_display_name("Project_"), "project");
    let long = format!("{}_", "a".repeat(63));
    assert!(valid_channel_name(&channel_name_from_display_name(&long)));
}

#[test]
fn generated_slugs_are_truncated_without_a_trailing_separator() {
    let name = channel_name_from_display_name(&"a".repeat(63));
    assert_eq!(name.len(), 63);
    let name = channel_name_from_display_name(&format!("{} b", "a".repeat(63)));
    assert!(name.len() <= MAX_CHANNEL_NAME_CHARS);
    assert!(!name.ends_with('-'));
}

#[test]
fn channel_names_follow_mattermost_rules() {
    assert!(valid_channel_name("a"));
    assert!(valid_channel_name("project-alpha"));
    assert!(valid_channel_name("project_alpha"));
    assert!(!valid_channel_name(""));
    assert!(!valid_channel_name("-project"));
    assert!(!valid_channel_name("project-"));
    assert!(!valid_channel_name("Project"));
    assert!(!valid_channel_name("project alpha"));
    assert!(!valid_channel_name("проект"));
    assert!(!valid_channel_name(&"a".repeat(65)));
    assert!(!valid_channel_name(&format!(
        "{}__{}",
        "a".repeat(26),
        "b".repeat(26)
    )));
}

#[test]
fn random_slugs_are_valid_channel_names() {
    let slug = random_channel_slug();
    assert_eq!(slug.len(), 32);
    assert!(slug.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert!(valid_channel_name(&slug));
}

#[test]
fn manual_url_input_is_lowercased_and_spaces_become_hyphens() {
    assert_eq!(
        normalize_channel_url_input("Project Alpha"),
        "project-alpha"
    );
    assert_eq!(normalize_channel_url_input("A B"), "a-b");
    assert_eq!(normalize_channel_url_input("already-good"), "already-good");
}

fn modal_input() -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    }
}

fn collect_labels(shape: &egui::epaint::Shape, labels: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_labels(shape, labels);
            }
        }
        _ => {}
    }
}

#[test]
fn channel_modal_validates_and_submits_with_enter() {
    let ctx = egui::Context::default();
    let mut draft = ChannelDraft::new();
    draft.display_name = "Project Alpha".to_owned();
    draft.url_name = "project-alpha".to_owned();
    let mut action = None;
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        action = channel_modal(ctx, &mut draft, "/team/channels/", false, true);
    });
    assert!(matches!(action, Some(CreateChatAction::SubmitChannel)));
}

#[test]
fn channel_modal_generates_a_slug_before_submitting_with_enter() {
    let ctx = egui::Context::default();
    let mut draft = ChannelDraft::new();
    draft.display_name = "Проект Альфа".to_owned();
    let mut action = None;
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        action = channel_modal(ctx, &mut draft, "/team/channels/", false, true);
    });
    assert!(matches!(action, Some(CreateChatAction::SubmitChannel)));
    assert_eq!(draft.url_name.len(), 32);
    assert!(valid_channel_name(&draft.url_name));
}

#[test]
fn channel_modal_renders_its_fields() {
    let ctx = egui::Context::default();
    let mut draft = ChannelDraft::new();
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        let _ = channel_modal(ctx, &mut draft, "/team/channels/", false, false);
    });
    let output = ctx.run_test_ui(modal_input(), |ctx| {
        let _ = channel_modal(ctx, &mut draft, "/team/channels/", false, false);
    });
    let mut labels = Vec::new();
    for clipped in &output.shapes {
        collect_labels(&clipped.shape, &mut labels);
    }
    for expected in [
        "Create a channel",
        "Channel name",
        "URL name",
        "Visibility",
        "Public",
        "Private",
        "Create",
        "Cancel",
    ] {
        assert!(
            labels.iter().any(|label| label == expected),
            "missing {expected}: {labels:?}"
        );
    }
}

#[test]
fn direct_modal_starts_the_first_user_with_enter() {
    let ctx = egui::Context::default();
    let mut picker = DirectPicker::new();
    picker.picker.search.loading = false;
    picker.picker.search.users = vec![user("u1", "alice", "Alice", "Example", "")];
    let mut images = ImageCache::default();
    let mut presence = crate::state::PresenceState::default();
    let mut action = None;
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        action = direct_modal(ctx, &mut picker, &mut images, &mut presence, false, true);
    });
    assert!(matches!(
        action,
        Some(CreateChatAction::StartDirect { ref user_id, ref name })
            if user_id == "u1" && name == "Alice Example"
    ));
}

#[test]
fn direct_modal_renders_the_filter_and_people() {
    let ctx = egui::Context::default();
    let mut picker = DirectPicker::new();
    picker.picker.search.loading = false;
    picker.picker.search.users = vec![user("u1", "alice", "Alice", "Example", "Ali")];
    let mut images = ImageCache::default();
    let mut presence = crate::state::PresenceState::default();
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        let _ = direct_modal(ctx, &mut picker, &mut images, &mut presence, false, false);
    });
    let output = ctx.run_test_ui(modal_input(), |ctx| {
        let _ = direct_modal(ctx, &mut picker, &mut images, &mut presence, false, false);
    });
    let mut labels = Vec::new();
    for clipped in &output.shapes {
        collect_labels(&clipped.shape, &mut labels);
    }
    for expected in ["Start a direct message", "Start", "Cancel"] {
        assert!(
            labels.iter().any(|label| label == expected),
            "missing {expected}: {labels:?}"
        );
    }
    assert!(
        labels
            .iter()
            .any(|label| label.contains("Alice Example") && label.contains("@alice")),
        "the person row is missing: {labels:?}"
    );
}

#[test]
fn selection_moves_and_clamps_at_the_edges() {
    assert_eq!(next_selection_index(None, 3, false), Some(0));
    assert_eq!(next_selection_index(None, 3, true), Some(2));
    assert_eq!(next_selection_index(Some(0), 3, false), Some(1));
    assert_eq!(next_selection_index(Some(2), 3, false), Some(2));
    assert_eq!(next_selection_index(Some(0), 3, true), Some(0));
    assert_eq!(next_selection_index(None, 0, false), None);
}
