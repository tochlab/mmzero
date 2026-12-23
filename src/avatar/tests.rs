use super::*;

#[test]
fn initials_use_two_words_and_fall_back_to_a_question_mark() {
    assert_eq!(text("Alice Example"), "AE");
    assert_eq!(text("Сергей Петров"), "СП");
    assert_eq!(text("alice"), "A");
    assert_eq!(text(""), "?");
}

#[test]
fn colors_are_deterministic() {
    assert_eq!(color("user-1"), color("user-1"));
    assert_ne!(color("user-1"), color("user-2"));
}

#[test]
fn fallback_avatar_paints_both_initials_centered() {
    use crate::ui::TestContextExt;

    let ctx = egui::Context::default();
    let mut images = ImageCache::default();
    let mut presence = PresenceState::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(200.0, 200.0),
        )),
        ..Default::default()
    };
    let mut avatar_center = None;
    let output = ctx.run_test_ui(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let rect = egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(72.0, 72.0));
            avatar_center = Some(rect.center());
            user_avatar(
                ui,
                "user-1",
                "Maksim Romanovskiy",
                72.0,
                &mut images,
                &mut presence,
                false,
            );
        });
    });
    let text = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Text(text) => Some(text),
            _ => None,
        })
        .expect("fallback avatar text");
    assert_eq!(text.galley.text(), "MR");
    let galley_width = text.galley.size().x;
    let center_offset = (text.pos.x + galley_width * 0.5 - avatar_center.unwrap().x).abs();
    assert!(center_offset < 1.0, "text is not centered: {text:?}");
}

#[test]
fn presence_dots_use_the_mattermost_status_colors() {
    assert_eq!(
        presence_color(PresenceStatus::Online),
        Some(egui::Color32::from_rgb(61, 184, 135))
    );
    assert_eq!(
        presence_color(PresenceStatus::Away),
        Some(egui::Color32::from_rgb(255, 188, 66))
    );
    assert_eq!(
        presence_color(PresenceStatus::Dnd),
        Some(egui::Color32::from_rgb(210, 75, 78))
    );
    assert_eq!(
        presence_color(PresenceStatus::Offline),
        Some(egui::Color32::from_rgb(143, 155, 168))
    );
    assert_eq!(
        presence_color(PresenceStatus::OutOfOffice),
        Some(egui::Color32::from_rgb(61, 137, 226))
    );
    assert_eq!(presence_color(PresenceStatus::Unknown), None);
}

#[test]
fn presence_dot_is_painted_at_the_bottom_right_corner() {
    use crate::ui::TestContextExt;

    let ctx = egui::Context::default();
    let mut images = ImageCache::default();
    let mut presence = PresenceState::default();
    presence.apply_status("user-1", PresenceStatus::Online, std::time::Instant::now());
    let mut avatar_rect = None;
    let output = ctx.run_test_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(200.0, 200.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let rect =
                    egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(72.0, 72.0));
                avatar_rect = Some(rect);
                user_avatar(
                    ui,
                    "user-1",
                    "Alice Example",
                    72.0,
                    &mut images,
                    &mut presence,
                    false,
                );
            });
        },
    );
    let rect = avatar_rect.unwrap();
    let (center, radius) = presence_dot_geometry(rect, 72.0);
    let dot = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Circle(circle)
                if circle.fill == egui::Color32::from_rgb(61, 184, 135) =>
            {
                Some(circle)
            }
            _ => None,
        });
    let dot = dot.expect("online presence dot");
    assert_eq!(dot.center, center);
    assert_eq!(dot.radius, radius);
    assert!(dot.center.x > rect.center().x);
    assert!(dot.center.y > rect.center().y);
}

#[test]
fn presence_is_requested_for_visible_avatars_only() {
    use crate::ui::TestContextExt;
    use std::time::Instant;

    let ctx = egui::Context::default();
    let mut images = ImageCache::default();
    let mut presence = PresenceState::default();
    ctx.run_test_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(40.0, 40.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                user_avatar(
                    ui,
                    "visible",
                    "Alice",
                    24.0,
                    &mut images,
                    &mut presence,
                    false,
                );
                ui.add_space(200.0);
                user_avatar(
                    ui,
                    "offscreen",
                    "Bob",
                    24.0,
                    &mut images,
                    &mut presence,
                    false,
                );
            });
        },
    );
    let (_, ids) = presence.take_request(Instant::now()).unwrap();
    assert_eq!(ids, vec!["visible".to_owned()]);
}
