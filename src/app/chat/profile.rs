use super::*;
use crate::mattermost::{PresenceStatus, UserPresence};
use crate::state::PresenceState;

pub(crate) fn show_profile_card(app: &mut App, ctx: &egui::Context) {
    let Some(user_id) = app
        .overlays
        .profile_card
        .as_ref()
        .map(|card| card.user_id.clone())
    else {
        return;
    };
    if app.profiles.get(&user_id).is_none() {
        app.load_user_profile(user_id);
    }
    let esc = !app.has_modal()
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if esc {
        app.overlays.profile_card = None;
        return;
    }

    let card_state = app.overlays.profile_card.as_ref().expect("checked above");
    let user_id = card_state.user_id.clone();
    let anchor = card_state.anchor;
    let fallback_name = card_state.fallback_name.clone();
    let opened_frame = card_state.opened_frame;
    let current_frame = ctx.cumulative_frame_nr();
    let entry = app.profiles.get(&user_id);
    let load_images = app.image_viewer.is_none();
    let images = &mut app.images;
    let mut presence = std::mem::take(&mut app.state.presence);
    let close_clicked = std::cell::Cell::new(false);
    let open_direct_chat = std::cell::Cell::new(false);
    let root_id = ctx.viewport_id().root_ui_id();
    let layer_id = egui::LayerId::new(
        egui::Order::Foreground,
        root_id.with_salt(egui::IdSalt::new("profile-card-layer")),
    );
    let popup_id = root_id.with_salt(egui::IdSalt::new("author-profile-popup"));
    let popup_width = (ctx.content_rect().width() - 32.0).clamp(240.0, 360.0);
    let popup_result = egui::Popup::new(popup_id, ctx.clone(), anchor, layer_id)
        .open(true)
        .align(egui::RectAlign::TOP_START)
        .align_alternatives(&[egui::RectAlign::BOTTOM_START, egui::RectAlign::TOP_END])
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .width(popup_width)
        .show(|ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        profile_card(
                            ui,
                            &user_id,
                            entry,
                            &fallback_name,
                            images,
                            &mut presence,
                            load_images,
                        )
                    });
                ui.horizontal(|ui| {
                    if user_id != app.state.current_user_id().unwrap_or_default()
                        && ui.button("Direct chat").clicked()
                    {
                        open_direct_chat.set(true);
                    }
                    if ui.button("Close").clicked() {
                        close_clicked.set(true);
                    }
                });
            });
        });
    app.state.presence = presence;
    if let Some(popup) = popup_result {
        if open_direct_chat.get() {
            app.overlays.profile_card = None;
            let author_name = match entry {
                Some(ProfileEntry::Loaded(profile)) => profile.author_name.clone(),
                _ => fallback_name,
            };
            app.open_direct_chat(user_id, author_name);
            return;
        }
        let pointer_clicked_outside = ctx.input(|input| {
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
        });
        if close_clicked.get() || (pointer_clicked_outside && current_frame > opened_frame) {
            app.overlays.profile_card = None;
        }
    } else {
        app.overlays.profile_card = None;
    }
}

pub(super) fn profile_card(
    ui: &mut egui::Ui,
    user_id: &str,
    entry: Option<&ProfileEntry>,
    fallback_name: &str,
    images: &mut ImageCache,
    presence: &mut PresenceState,
    load_images: bool,
) {
    ui.set_max_width(360.0);
    match entry {
        Some(ProfileEntry::Loaded(profile)) => {
            profile_details(ui, profile, images, presence, load_images);
        }
        Some(ProfileEntry::Failed { .. }) => {
            ui.horizontal_top(|ui| {
                avatar::user_avatar(
                    ui,
                    user_id,
                    fallback_name,
                    avatar::PROFILE_SIZE,
                    images,
                    presence,
                    load_images,
                );
                ui.vertical(|ui| {
                    ui.strong(fallback_name);
                    ui.colored_label(ui.visuals().error_fg_color, "Could not load profile");
                });
            });
        }
        Some(ProfileEntry::Loading) | None => {
            ui.horizontal_top(|ui| {
                avatar::user_avatar(
                    ui,
                    user_id,
                    fallback_name,
                    avatar::PROFILE_SIZE,
                    images,
                    presence,
                    load_images,
                );
                ui.vertical(|ui| {
                    ui.strong(fallback_name);
                    ui.weak("Loading profile…");
                });
            });
        }
    }
}

pub(super) fn profile_details(
    ui: &mut egui::Ui,
    profile: &UserProfile,
    images: &mut ImageCache,
    presence: &mut PresenceState,
    load_images: bool,
) {
    let live_status = presence.status(&profile.id);
    ui.horizontal_top(|ui| {
        avatar::user_avatar(
            ui,
            &profile.id,
            &profile.author_name,
            avatar::PROFILE_SIZE,
            images,
            presence,
            load_images,
        );
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(&profile.author_name)
                        .strong()
                        .size(16.0),
                );
                if !profile.username.is_empty() && profile.author_name != profile.username {
                    ui.label(egui::RichText::new(format!("@{}", profile.username)).weak());
                }
            });
            if profile.delete_at > 0 {
                ui.colored_label(ui.visuals().warn_fg_color, "Deactivated account");
            }
            if let Some(custom) = &profile.custom_status
                && crate::custom_status::is_active(custom)
            {
                let text = crate::custom_status::status_text(custom);
                if !text.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(text);
                        if let Some(expires) = crate::custom_status::expiry_label(custom) {
                            ui.weak(format!("until {expires}"));
                        }
                    });
                }
            }
        });
    });
    ui.add_space(4.0);
    egui::Grid::new(ui.scope_id().with("user-profile-fields"))
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            if !profile.username.is_empty() {
                profile_field(ui, "Username", format!("@{}", profile.username));
            }
            let full_name = format!("{} {}", profile.first_name.trim(), profile.last_name.trim());
            if !full_name.trim().is_empty() {
                profile_field(ui, "Full name", full_name.trim());
            }
            if !profile.nickname.trim().is_empty() {
                profile_field(ui, "Nickname", profile.nickname.trim());
            }
            if !profile.position.trim().is_empty() {
                profile_field(ui, "Position", profile.position.trim());
            }
            if !profile.email.trim().is_empty() {
                profile_field(ui, "Email", profile.email.trim());
            }
            if let Some(roles) = role_label(&profile.roles) {
                profile_field(ui, "Roles", roles);
            }
            if !profile.timezone.trim().is_empty() {
                profile_field(ui, "Time zone", profile.timezone.trim());
            }
            if !profile.locale.trim().is_empty() {
                profile_field(ui, "Language", profile.locale.trim());
            }
            if let Some(service) = auth_service_label(&profile.auth_service) {
                profile_field(ui, "Sign-in", service);
            }
            if let Some(status) = live_status {
                profile_field(ui, "Status", presence_status_label(status));
                if let Some(status) = &profile.status
                    && status.last_activity_at > 0
                {
                    profile_field(
                        ui,
                        "Last activity",
                        display::format_full_local(status.last_activity_at),
                    );
                }
            } else if let Some(status) = &profile.status {
                profile_field(ui, "Status", presence_label(status));
                if status.last_activity_at > 0 {
                    profile_field(
                        ui,
                        "Last activity",
                        display::format_full_local(status.last_activity_at),
                    );
                }
            }
            if profile.create_at > 0 {
                profile_field(
                    ui,
                    "Member since",
                    display::format_full_local(profile.create_at),
                );
            }
            if profile.update_at > 0 {
                profile_field(
                    ui,
                    "Profile updated",
                    display::format_full_local(profile.update_at),
                );
            }
        });
}

fn profile_field(ui: &mut egui::Ui, label: &str, value: impl Into<String>) {
    ui.label(egui::RichText::new(label).weak());
    ui.add(egui::Label::new(value.into()).wrap());
    ui.end_row();
}

fn presence_status_label(status: PresenceStatus) -> String {
    match status {
        PresenceStatus::Online => "Online",
        PresenceStatus::Away => "Away",
        PresenceStatus::Dnd => "Do not disturb",
        PresenceStatus::Offline => "Offline",
        PresenceStatus::OutOfOffice => "Out of office",
        PresenceStatus::Unknown => "Unknown",
    }
    .to_owned()
}

fn presence_label(status: &UserPresence) -> String {
    let mut label = match status.status.to_ascii_lowercase().as_str() {
        "online" => "Online".to_owned(),
        "away" => "Away".to_owned(),
        "dnd" => "Do not disturb".to_owned(),
        "offline" => "Offline".to_owned(),
        "" => "Unknown".to_owned(),
        other => other.to_owned(),
    };
    if status.manual {
        label.push_str(" (set manually)");
    }
    if status.status.eq_ignore_ascii_case("dnd") && status.dnd_end_time > 0 {
        label.push_str(&format!(
            " until {}",
            display::format_full_local(status.dnd_end_time)
        ));
    }
    label
}

fn role_label(roles: &str) -> Option<String> {
    let roles = roles.split_whitespace().collect::<Vec<_>>();
    if roles.is_empty() {
        return None;
    }
    let mut labels = Vec::new();
    if roles.contains(&"system_admin") {
        labels.push("System administrator");
    }
    if roles.contains(&"team_admin") {
        labels.push("Team administrator");
    }
    if labels.is_empty() {
        if roles.contains(&"system_user") {
            labels.push("Member");
        } else {
            return Some(roles.join(", "));
        }
    }
    Some(labels.join(", "))
}

fn auth_service_label(service: &str) -> Option<&str> {
    let service = service.trim();
    if service.is_empty() {
        return None;
    }
    Some(match service.to_ascii_lowercase().as_str() {
        "email" => "Email and password",
        "gitlab" => "GitLab",
        "ldap" => "LDAP",
        "saml" => "SAML",
        "openid" => "OpenID Connect",
        "oauth" => "OAuth",
        _ => service,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_label_includes_manual_and_dnd_expiry() {
        let mut status = UserPresence {
            status: "dnd".to_owned(),
            manual: true,
            last_activity_at: 0,
            dnd_end_time: 1_700_000_000_000,
        };
        let label = presence_label(&status);
        assert!(label.contains("Do not disturb"));
        assert!(label.contains("set manually"));
        assert!(label.contains(" until "));

        status.manual = false;
        status.status = "online".to_owned();
        status.dnd_end_time = 0;
        assert_eq!(presence_label(&status), "Online");
    }
}
