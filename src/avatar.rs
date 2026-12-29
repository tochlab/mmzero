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
#[path = "tests/avatar.rs"]
mod tests;
