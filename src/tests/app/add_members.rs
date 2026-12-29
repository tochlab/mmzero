use super::*;
use crate::app::user_picker::{UserRowOptions, user_row};
use crate::ui::TestContextExt;

fn user(id: &str, username: &str, first: &str, last: &str) -> MentionUser {
    MentionUser {
        id: id.to_owned(),
        username: username.to_owned(),
        display_name: String::new(),
        first_name: first.to_owned(),
        last_name: last.to_owned(),
        nickname: String::new(),
    }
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
fn selection_toggles_multiple_users_and_removes_them() {
    let mut modal = AddMembersModal::new("channel-1".to_owned());
    modal.picker.search.loading = false;
    let alice = user("u1", "alice", "Alice", "Example");
    let bob = user("u2", "bob", "Bob", "Example");
    assert!(modal.picker.selected.is_empty());
    modal.picker.toggle(&alice);
    modal.picker.toggle(&bob);
    assert!(modal.picker.is_selected("u1"));
    assert!(modal.picker.is_selected("u2"));
    assert!(!modal.picker.selected.is_empty());
    modal.picker.toggle(&alice);
    assert!(!modal.picker.is_selected("u1"));
    assert!(modal.picker.is_selected("u2"));
    modal.picker.remove("u2");
    assert!(modal.picker.selected.is_empty());
}

#[test]
fn modal_renders_users_and_submits_selected_with_enter() {
    let ctx = egui::Context::default();
    let mut modal = AddMembersModal::new("channel-1".to_owned());
    modal.picker.search.loading = false;
    modal.picker.search.users = vec![
        user("u1", "alice", "Alice", "Example"),
        user("u2", "bob", "Bob", "Example"),
    ];
    modal.picker.selected = vec![user("u1", "alice", "Alice", "Example")];
    let member_ids = HashSet::from(["u2".to_owned()]);
    let mut images = ImageCache::default();
    let mut presence = PresenceState::default();
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        let _ = add_members_modal(
            ctx,
            &mut modal,
            &member_ids,
            &mut images,
            &mut presence,
            false,
            UserPickerKeys {
                escape: false,
                enter: false,
            },
        );
    });
    let output = ctx.run_test_ui(modal_input(), |ctx| {
        let _ = add_members_modal(
            ctx,
            &mut modal,
            &member_ids,
            &mut images,
            &mut presence,
            false,
            UserPickerKeys {
                escape: false,
                enter: false,
            },
        );
    });
    let mut labels = Vec::new();
    for clipped in &output.shapes {
        collect_labels(&clipped.shape, &mut labels);
    }
    for expected in [
        "Add members",
        "Search for teammates by username or name.",
        "Add",
        "Cancel",
        "Already in channel",
    ] {
        assert!(
            labels.iter().any(|label| label == expected),
            "missing {expected}: {labels:?}"
        );
    }
    assert!(
        labels
            .iter()
            .any(|label| label.contains("Alice Example") && label.contains("@alice")),
        "the user row is missing: {labels:?}"
    );

    let mut action = None;
    let _ = ctx.run_test_ui(modal_input(), |ctx| {
        action = add_members_modal(
            ctx,
            &mut modal,
            &member_ids,
            &mut images,
            &mut presence,
            false,
            UserPickerKeys {
                escape: false,
                enter: true,
            },
        );
    });
    assert!(matches!(
        action,
        Some(AddMembersAction::Submit(users)) if users.len() == 1 && users[0].id == "u1"
    ));
}

fn click_row(already_member: bool) -> bool {
    let ctx = egui::Context::default();
    let user = if already_member {
        user("u2", "bob", "Bob", "Example")
    } else {
        user("u1", "alice", "Alice", "Example")
    };
    let clicked = std::cell::Cell::new(false);
    let pos = egui::pos2(60.0, 22.0);
    for events in [
        vec![egui::Event::PointerMoved(pos)],
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ] {
        let mut input = modal_input();
        input.events = events;
        let mut images = ImageCache::default();
        let mut presence = PresenceState::default();
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = user_row(
                    ui,
                    &user,
                    UserRowOptions {
                        selected: false,
                        disabled: already_member,
                        checkbox: true,
                        scroll_to: false,
                        disabled_label: already_member.then_some("Already in channel"),
                        load_images: false,
                    },
                    &mut images,
                    &mut presence,
                );
                if response.clicked() {
                    clicked.set(true);
                }
            });
        });
    }
    clicked.get()
}

#[test]
fn clicking_a_available_user_row_selects_it() {
    assert!(click_row(false));
}

#[test]
fn clicking_an_existing_member_row_does_nothing() {
    assert!(!click_row(true));
}
