use crate::mattermost::MentionUser;

use super::side_panel::{SidePanelConfig, show_side_panel};
use super::*;

const MEMBER_AVATAR_SIZE: f32 = 28.0;

impl App {
    pub(in crate::app) fn show_members_panel(&mut self, ui: &mut egui::Ui) {
        if !self.state.members.open {
            return;
        }
        let Some(channel_id) = self.state.selected_channel.clone() else {
            self.state.reset_members();
            return;
        };
        if self.state.is_one_to_one_channel(&channel_id) {
            self.state.hide_members();
            return;
        }
        let width = side_panel_width(ui.ctx().content_rect().width());
        let mut add = false;
        let mut clicked_member = None;
        let load_images = self.image_viewer.is_none();
        let mut presence = std::mem::take(&mut self.state.presence);
        let outcome = {
            let members = &self.state.members;
            let images = &mut self.images;
            let members_loaded = members.loaded;
            let title = if members.loaded {
                format!("Members ({})", members.members.len())
            } else {
                "Members".to_owned()
            };
            show_side_panel(
                ui,
                SidePanelConfig {
                    id: "channel-members",
                    width,
                    title: &title,
                    loading: members.loading,
                    failed: members.failed,
                    empty: members.members.is_empty(),
                    loading_text: "Loading members…",
                    error_text: "Could not load members",
                    empty_text: "No members",
                },
                |ui| {
                    if members_loaded
                        && ui
                            .small_button("Add")
                            .on_hover_text("Add members to this channel")
                            .clicked()
                    {
                        add = true;
                    }
                },
                |ui| {
                    let area = ui.available_rect_before_wrap();
                    let key_scrolled = ui::keyboard_scroll_in(ui, area, area.height());
                    let row_height = member_row_height(ui);
                    egui::ScrollArea::vertical()
                        .id_salt(("channel-members", channel_id.as_str()))
                        .auto_shrink([false, false])
                        .animated(!key_scrolled)
                        .show_rows(ui, row_height, members.members.len(), |ui, range| {
                            for index in range {
                                if let Some(target) = member_row(
                                    ui,
                                    &members.members[index],
                                    images,
                                    &mut presence,
                                    load_images,
                                    row_height,
                                ) {
                                    clicked_member = Some(target);
                                }
                            }
                        });
                },
            )
        };
        self.state.presence = presence;
        if outcome.close {
            self.state.hide_members();
            return;
        }
        if add {
            self.open_add_members(channel_id);
            return;
        }
        if let Some((user_id, anchor, fallback_name)) = clicked_member {
            self.open_user_profile(user_id, anchor, fallback_name);
            return;
        }
        if outcome.retry {
            self.handle_action(Action::LoadMembers { channel_id });
        }
    }
}

fn member_row_height(ui: &egui::Ui) -> f32 {
    let body = ui.text_style_height(&egui::TextStyle::Body);
    let small = ui.text_style_height(&egui::TextStyle::Small);
    (body + small + 8.0).max(MEMBER_AVATAR_SIZE + 10.0)
}

pub(super) fn member_row(
    ui: &mut egui::Ui,
    user: &MentionUser,
    images: &mut ImageCache,
    presence: &mut crate::state::PresenceState,
    load_images: bool,
    row_height: f32,
) -> Option<(String, egui::Rect, String)> {
    let name = user.full_name();
    let row_width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(row_width, row_height), egui::Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    avatar::user_avatar(
        &mut child,
        &user.id,
        &name,
        MEMBER_AVATAR_SIZE,
        images,
        presence,
        load_images,
    );
    child.add_space(2.0);
    child.vertical(|ui| {
        ui.add(egui::Label::new(name.clone()).truncate());
        if name != user.username {
            ui.small(format!("@{}", user.username));
        }
    });
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("member-row", &user.id)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(name.clone());
    response
        .clicked()
        .then(|| (user.id.clone(), response.rect, name))
}
