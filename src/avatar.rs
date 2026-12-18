use crate::images::{ImageCache, ImageKey, ImageSlot};
use crate::mattermost::PresenceStatus;
use crate::state::PresenceState;

pub const MESSAGE_SIZE: f32 = 32.0;
pub const HEADER_SIZE: f32 = 32.0;
pub const PINNED_SIZE: f32 = 24.0;
pub const PROFILE_SIZE: f32 = 72.0;

pub fn text(value: &str) -> String {
    let initials = value
        .split_whitespace()
        .filter_map(|part| part.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect::<String>();
    if initials.is_empty() {
        "?".to_owned()
    } else {
        initials
    }
}

pub fn color(value: &str) -> egui::Color32 {
    const PALETTE: [egui::Color32; 8] = [
        egui::Color32::from_rgb(76, 145, 205),
        egui::Color32::from_rgb(78, 160, 139),
        egui::Color32::from_rgb(206, 132, 78),
        egui::Color32::from_rgb(157, 117, 190),
        egui::Color32::from_rgb(200, 103, 119),
        egui::Color32::from_rgb(94, 145, 166),
        egui::Color32::from_rgb(177, 145, 72),
        egui::Color32::from_rgb(103, 151, 101),
    ];
    let hash = value.bytes().fold(0usize, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    PALETTE[hash % PALETTE.len()]
}

pub fn presence_color(status: PresenceStatus) -> Option<egui::Color32> {
    match status {
        PresenceStatus::Online => Some(egui::Color32::from_rgb(61, 184, 135)),
        PresenceStatus::Away => Some(egui::Color32::from_rgb(255, 188, 66)),
        PresenceStatus::Dnd => Some(egui::Color32::from_rgb(210, 75, 78)),
        PresenceStatus::Offline => Some(egui::Color32::from_rgb(143, 155, 168)),
        PresenceStatus::OutOfOffice => Some(egui::Color32::from_rgb(61, 137, 226)),
        PresenceStatus::Unknown => None,
    }
}

pub fn presence_dot_geometry(rect: egui::Rect, size: f32) -> (egui::Pos2, f32) {
    let radius = (size * 0.16).clamp(3.0, 9.0);
    let center = rect.max - egui::vec2(radius * 0.95, radius * 0.95);
    (center, radius)
}

fn paint_presence_dot(
    painter: &egui::Painter,
    rect: egui::Rect,
    size: f32,
    status: PresenceStatus,
    background: egui::Color32,
) {
    let Some(color) = presence_color(status) else {
        return;
    };
    let (center, radius) = presence_dot_geometry(rect, size);
    painter.circle_filled(center, radius + 1.5, background);
    painter.circle_filled(center, radius, color);
}

pub fn user_avatar(
    ui: &mut egui::Ui,
    user_id: &str,
    name: &str,
    size: f32,
    images: &mut ImageCache,
    presence: &mut PresenceState,
    load_images: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let key = ImageKey::user_avatar(user_id);
    let on_screen = !user_id.is_empty() && ui.clip_rect().intersects(rect.expand(size));
    if on_screen {
        presence.mark_visible(user_id);
    }
    let status = presence.status(user_id);
    let background = ui.visuals().faint_bg_color;
    let visible = load_images && on_screen;
    let (texture, request) = if visible {
        match images.slot(&key) {
            ImageSlot::Ready(texture) => (Some(texture.id()), false),
            ImageSlot::Missing => (None, true),
            ImageSlot::Loading | ImageSlot::Failed => (None, false),
        }
    } else {
        match images.peek(&key) {
            ImageSlot::Ready(texture) => (Some(texture.id()), false),
            ImageSlot::Loading | ImageSlot::Failed | ImageSlot::Missing => (None, false),
        }
    };
    if request {
        images.request(key);
    }
    if let Some(texture_id) = texture {
        let side = (size * 0.5).round().clamp(0.0, f32::from(u8::MAX)) as u8;
        ui.put(
            rect,
            egui::Image::new(egui::load::SizedTexture::new(
                texture_id,
                egui::vec2(size, size),
            ))
            .corner_radius(egui::CornerRadius::same(side)),
        );
    } else {
        let color_key = if user_id.is_empty() { name } else { user_id };
        ui.painter()
            .circle_filled(rect.center(), size * 0.5, color(color_key));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text(name),
            egui::FontId::proportional(size * 0.4),
            egui::Color32::WHITE,
        );
    }
    if let Some(status) = status {
        paint_presence_dot(ui.painter(), rect, size, status, background);
    }
    response
}

#[cfg(test)]
mod tests {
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
                let rect =
                    egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(72.0, 72.0));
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
                    let rect = egui::Rect::from_min_size(
                        ui.next_widget_position(),
                        egui::vec2(72.0, 72.0),
                    );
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
}
