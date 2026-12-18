use std::collections::HashSet;

use crate::images::ImageCache;
use crate::mattermost::{ApiError, MentionUser};
use crate::state::{Action, PresenceState};
use crate::ui;

use super::App;
use super::events::{AppEvent, TaskKind};
use super::user_directory::{
    DIRECTORY_PAGE_SIZE, SEARCH_LIMIT, UserDirectorySearch, poll_directory_search,
};

pub(super) struct AddMembersModal {
    channel_id: String,
    pub(super) search: UserDirectorySearch,
    selected: Vec<MentionUser>,
    submitting: bool,
    request_id: Option<u64>,
    submit_error: Option<String>,
}

impl AddMembersModal {
    fn new(channel_id: String) -> Self {
        Self {
            channel_id,
            search: UserDirectorySearch::new(),
            selected: Vec::new(),
            submitting: false,
            request_id: None,
            submit_error: None,
        }
    }

    fn is_selected(&self, user_id: &str) -> bool {
        self.selected.iter().any(|user| user.id == user_id)
    }

    fn toggle_selection(&mut self, user: &MentionUser) {
        if let Some(index) = self.selected.iter().position(|entry| entry.id == user.id) {
            self.selected.remove(index);
        } else {
            self.selected.push(user.clone());
        }
        self.submit_error = None;
    }

    fn remove_selected(&mut self, user_id: &str) {
        self.selected.retain(|user| user.id != user_id);
        self.submit_error = None;
    }

    fn begin_search(&mut self, ctx: &egui::Context) {
        self.submit_error = None;
        self.search.begin_search(ctx);
    }

    fn can_submit(&self) -> bool {
        !self.selected.is_empty() && !self.submitting && !self.search.loading
    }
}

enum AddMembersAction {
    Close,
    Submit(Vec<MentionUser>),
}

#[derive(Clone, Copy)]
struct ModalKeys {
    escape: bool,
    enter: bool,
}

impl App {
    pub(super) fn open_add_members(&mut self, channel_id: String) {
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.is_pending())
        {
            return;
        }
        if self.state.is_one_to_one_channel(&channel_id) {
            return;
        }
        let Some(team_id) = self.state.selected_team.clone() else {
            self.state
                .set_error_status("Select a team before adding channel members");
            return;
        };
        self.close_transient_menus();
        self.requests.directory = self.requests.directory.wrapping_add(1);
        let request_id = self.requests.directory;
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
        let mut modal = AddMembersModal::new(channel_id);
        modal.search.generation = request_id;
        self.overlays.add_members = Some(modal);
        self.handle_action(Action::LoadUserDirectory {
            team_id,
            term: String::new(),
            request_id,
        });
    }

    pub(super) fn close_add_members(&mut self) {
        self.overlays.add_members = None;
        self.cancel_task(TaskKind::AddMembers);
        self.cancel_task(TaskKind::UserDirectory);
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
    }

    fn poll_add_members_search(&mut self, ctx: &egui::Context) {
        let selected_team = self.state.selected_team.clone();
        let request = {
            let Some(modal) = self.overlays.add_members.as_mut() else {
                return;
            };
            poll_directory_search(ctx, &mut modal.search, selected_team)
        };
        let Some((team_id, term)) = request else {
            return;
        };
        self.requests.directory = self.requests.directory.wrapping_add(1);
        let request_id = self.requests.directory;
        if let Some(modal) = self.overlays.add_members.as_mut() {
            modal.search.generation = request_id;
        }
        self.handle_action(Action::LoadUserDirectory {
            team_id,
            term,
            request_id,
        });
    }

    pub(super) fn show_add_members_modal(&mut self, ctx: &egui::Context) {
        if self.overlays.add_members.is_none() {
            return;
        }
        let channel_mismatch = self.overlays.add_members.as_ref().is_some_and(|modal| {
            self.state.selected_channel.as_deref() != Some(modal.channel_id.as_str())
        });
        if channel_mismatch {
            self.close_add_members();
            return;
        }
        self.poll_add_members_search(ctx);
        let escape =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let enter =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let Some(mut modal) = self.overlays.add_members.take() else {
            return;
        };
        let mut member_ids = self
            .state
            .members
            .members
            .iter()
            .map(|member| member.id.clone())
            .collect::<HashSet<_>>();
        if let Some(user_id) = self.state.current_user_id() {
            member_ids.insert(user_id.to_owned());
        }
        let load_images = self.image_viewer.is_none();
        let mut images = std::mem::take(&mut self.images);
        let mut presence = std::mem::take(&mut self.state.presence);
        let action = add_members_modal(
            ctx,
            &mut modal,
            &member_ids,
            &mut images,
            &mut presence,
            load_images,
            ModalKeys { escape, enter },
        );
        self.images = images;
        self.state.presence = presence;
        match action {
            None => self.overlays.add_members = Some(modal),
            Some(AddMembersAction::Close) => {
                if modal.submitting {
                    self.overlays.add_members = Some(modal);
                } else {
                    self.close_add_members();
                }
            }
            Some(AddMembersAction::Submit(users)) => self.submit_add_members(modal, users),
        }
    }

    fn submit_add_members(&mut self, mut modal: AddMembersModal, users: Vec<MentionUser>) {
        if modal.submitting || users.is_empty() {
            self.overlays.add_members = Some(modal);
            return;
        }
        let Some(api) = self.state.api.clone() else {
            self.overlays.add_members = Some(modal);
            return;
        };
        self.requests.add_members = self.requests.add_members.wrapping_add(1);
        let request_id = self.requests.add_members;
        modal.submitting = true;
        modal.request_id = Some(request_id);
        modal.submit_error = None;
        let channel_id = modal.channel_id.clone();
        let user_ids = users.iter().map(|user| user.id.clone()).collect::<Vec<_>>();
        self.overlays.add_members = Some(modal);
        let events = self.sender();
        self.spawn_task(TaskKind::AddMembers, async move {
            let result = api.add_channel_members(&channel_id, &user_ids).await;
            events.send_app(AppEvent::MembersAdded {
                request_id,
                channel_id,
                users,
                result,
            });
        });
    }

    pub(super) fn complete_add_members(
        &mut self,
        request_id: u64,
        channel_id: String,
        users: Vec<MentionUser>,
        result: Result<(), ApiError>,
    ) {
        if request_id != self.requests.add_members {
            return;
        }
        let modal_matches = self.overlays.add_members.as_ref().is_some_and(|modal| {
            modal.channel_id == channel_id && modal.request_id == Some(request_id)
        });
        match result {
            Ok(()) => {
                self.overlays.add_members = None;
                self.requests.add_members = self.requests.add_members.wrapping_add(1);
                let count = users.len();
                let message = if count == 1 {
                    "Added 1 member to channel".to_owned()
                } else {
                    format!("Added {count} members to channel")
                };
                self.state.set_status(message);
                self.state.apply_added_members(&channel_id, users);
                if self.state.members.open
                    && self.state.members.channel_id.as_deref() == Some(channel_id.as_str())
                {
                    self.load_members(channel_id);
                }
            }
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
            }
            Err(error) => {
                if modal_matches && let Some(modal) = self.overlays.add_members.as_mut() {
                    modal.submitting = false;
                    modal.request_id = None;
                    modal.submit_error = Some(error.to_string());
                }
                self.events.ctx.request_repaint();
            }
        }
    }

    pub(super) fn recover_add_members_after_event_overflow(&mut self) {
        let mut cancel_task = false;
        if let Some(modal) = self.overlays.add_members.as_mut() {
            if modal.search.loading {
                modal.search.loading = false;
                modal.search.pending_search = None;
                modal.search.error =
                    Some("The people search result was lost; try again".to_owned());
            }
            if modal.submitting {
                modal.submitting = false;
                modal.request_id = None;
                modal.submit_error = Some("The add members result was lost; try again".to_owned());
                self.requests.add_members = self.requests.add_members.wrapping_add(1);
                cancel_task = true;
            }
        }
        if cancel_task {
            self.cancel_task(TaskKind::AddMembers);
        }
    }
}

fn add_members_modal(
    ctx: &egui::Context,
    modal: &mut AddMembersModal,
    member_ids: &HashSet<String>,
    images: &mut ImageCache,
    presence: &mut PresenceState,
    load_images: bool,
    keys: ModalKeys,
) -> Option<AddMembersAction> {
    let width = (ctx.content_rect().width() - 48.0).clamp(300.0, 520.0);
    let mut action = None;
    let mut close = false;
    let modal_response = egui::Modal::new(egui::Id::unique("add-members-modal")).show(ctx, |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        if ui::modal_header(ui, "Add members") {
            close = true;
        }
        ui.label("Search for teammates by username or name.");
        ui.add_space(6.0);
        let filter_response = ui.add(
            egui::TextEdit::singleline(&mut modal.search.filter)
                .hint_text("Search by username or name")
                .desired_width(f32::INFINITY),
        );
        if modal.search.focus_filter {
            modal.search.focus_filter = false;
            filter_response.request_focus();
        }
        if filter_response.changed() {
            modal.begin_search(ui.ctx());
        }
        if let Some(error) = &modal.search.error {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Retry").clicked() {
                modal.begin_search(ui.ctx());
            }
        }
        if let Some(error) = &modal.submit_error {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if !modal.selected.is_empty() {
            let mut remove = None;
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Selected ({})", modal.selected.len()));
                for user in &modal.selected {
                    let label = format!("@{} ×", user.username);
                    if ui
                        .add_enabled(!modal.submitting, egui::Button::new(label).small())
                        .on_hover_text(format!("Remove {}", user.full_name()))
                        .clicked()
                    {
                        remove = Some(user.id.clone());
                    }
                }
            });
            if let Some(user_id) = remove {
                modal.remove_selected(&user_id);
            }
        }
        ui.add_space(6.0);
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("add-members-people")
            .max_height(300.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if modal.search.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Searching…");
                    });
                }
                if modal.search.users.is_empty() {
                    if !modal.search.loading && modal.search.error.is_none() {
                        ui.weak(if modal.search.filter.trim().is_empty() {
                            "No teammates found"
                        } else {
                            "No matches"
                        });
                    }
                    return;
                }
                for user in &modal.search.users {
                    let already_member = member_ids.contains(&user.id);
                    let selected = modal.is_selected(&user.id);
                    let response = add_user_row(
                        ui,
                        user,
                        selected,
                        already_member,
                        images,
                        presence,
                        load_images,
                    );
                    if !already_member && !modal.submitting && response.clicked() {
                        clicked = Some(user.clone());
                    }
                }
            });
        if let Some(user) = clicked {
            modal.toggle_selection(&user);
        }
        if modal.search.truncated {
            if modal.search.filter.trim().is_empty() {
                ui.weak(format!(
                    "Showing the first {DIRECTORY_PAGE_SIZE} teammates. Type to search."
                ));
            } else {
                ui.weak(format!(
                    "Showing the first {SEARCH_LIMIT} matches. Refine your search."
                ));
            }
        }
        ui.add_space(12.0);
        let pending = modal.submitting;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add_enabled = modal.can_submit();
                if ui
                    .add_enabled(add_enabled, egui::Button::new("Add"))
                    .clicked()
                {
                    action = Some(AddMembersAction::Submit(modal.selected.clone()));
                }
                if ui
                    .add_enabled(!pending, egui::Button::new("Cancel"))
                    .clicked()
                {
                    close = true;
                }
                if pending {
                    ui.spinner();
                    ui.weak("Adding…");
                }
            });
        });
    });
    if action.is_none() && keys.enter && modal.can_submit() {
        action = Some(AddMembersAction::Submit(modal.selected.clone()));
    }
    if action.is_none()
        && (close || modal_response.should_close() || (keys.escape && !modal.submitting))
    {
        action = Some(AddMembersAction::Close);
    }
    action
}

fn add_user_row(
    ui: &mut egui::Ui,
    user: &MentionUser,
    selected: bool,
    already_member: bool,
    images: &mut ImageCache,
    presence: &mut PresenceState,
    load_images: bool,
) -> egui::Response {
    let name = user.full_name();
    ui.push_id(("add-member-user", &user.id), |ui| {
        let background = ui.painter().add(egui::Shape::Noop);
        let response = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    paint_checkbox(ui, selected && !already_member, !already_member);
                    crate::avatar::user_avatar(
                        ui,
                        &user.id,
                        &name,
                        24.0,
                        images,
                        presence,
                        load_images,
                    );
                    let font_id = egui::TextStyle::Body.resolve(ui.style());
                    let mut job = egui::text::LayoutJob::default();
                    job.append(
                        &name,
                        0.0,
                        egui::TextFormat {
                            font_id: font_id.clone(),
                            color: ui.visuals().text_color(),
                            ..Default::default()
                        },
                    );
                    job.append(
                        &format!("  @{}", user.username),
                        0.0,
                        egui::TextFormat {
                            font_id,
                            color: ui.visuals().weak_text_color(),
                            ..Default::default()
                        },
                    );
                    ui.add(egui::Label::new(job).truncate());
                    if already_member {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak("Already in channel");
                        });
                    }
                });
            })
            .response
            .interact(if already_member {
                egui::Sense::hover()
            } else {
                egui::Sense::click()
            });
        let fill = if selected && !already_member {
            ui.visuals().selection.bg_fill
        } else if response.hovered() && !already_member {
            ui.visuals().widgets.hovered.weak_bg_fill
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().set(
            background,
            egui::epaint::RectShape::new(
                response.rect,
                egui::CornerRadius::same(6),
                fill,
                egui::Stroke::NONE,
                egui::epaint::StrokeKind::Inside,
            ),
        );
        if response.hovered() && !already_member {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    })
    .inner
}

fn paint_checkbox(ui: &mut egui::Ui, checked: bool, enabled: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    let visuals = ui.visuals();
    let fill = if checked && enabled {
        visuals.selection.bg_fill
    } else if enabled {
        visuals.extreme_bg_color
    } else {
        visuals.widgets.noninteractive.bg_fill
    };
    let stroke = if enabled {
        visuals.widgets.inactive.bg_stroke
    } else {
        visuals.widgets.noninteractive.bg_stroke
    };
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(3),
        fill,
        stroke,
        egui::epaint::StrokeKind::Inside,
    );
    if checked && enabled {
        let center = rect.center();
        ui.painter().add(egui::Shape::line(
            vec![
                center + egui::vec2(-4.0, 0.0),
                center + egui::vec2(-1.0, 3.0),
                center + egui::vec2(4.5, -3.0),
            ],
            egui::Stroke::new(2.0, visuals.strong_text_color()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        modal.search.loading = false;
        let alice = user("u1", "alice", "Alice", "Example");
        let bob = user("u2", "bob", "Bob", "Example");
        assert!(!modal.can_submit());
        modal.toggle_selection(&alice);
        modal.toggle_selection(&bob);
        assert!(modal.is_selected("u1"));
        assert!(modal.is_selected("u2"));
        assert!(modal.can_submit());
        modal.toggle_selection(&alice);
        assert!(!modal.is_selected("u1"));
        assert!(modal.is_selected("u2"));
        modal.remove_selected("u2");
        assert!(!modal.can_submit());
    }

    #[test]
    fn modal_renders_users_and_submits_selected_with_enter() {
        let ctx = egui::Context::default();
        let mut modal = AddMembersModal::new("channel-1".to_owned());
        modal.search.loading = false;
        modal.search.users = vec![
            user("u1", "alice", "Alice", "Example"),
            user("u2", "bob", "Bob", "Example"),
        ];
        modal.selected = vec![user("u1", "alice", "Alice", "Example")];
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
                ModalKeys {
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
                ModalKeys {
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
                ModalKeys {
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
                    let response = add_user_row(
                        ui,
                        &user,
                        false,
                        already_member,
                        &mut images,
                        &mut presence,
                        false,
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
}
