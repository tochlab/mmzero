use std::collections::HashSet;

use crate::images::ImageCache;
use crate::mattermost::MentionUser;
use crate::state::PresenceState;
use crate::ui;

use super::navigation::next_selection_index;
use super::user_directory::{DIRECTORY_PAGE_SIZE, SEARCH_LIMIT, UserDirectorySearch};

pub(super) enum UserPickerAction {
    Submit,
    Close,
}

pub(super) struct UserPicker {
    pub(super) search: UserDirectorySearch,
    pub(super) selected: Vec<MentionUser>,
}

impl UserPicker {
    pub(super) fn new() -> Self {
        Self {
            search: UserDirectorySearch::new(),
            selected: Vec::new(),
        }
    }

    pub(super) fn selected_id(&self) -> Option<&str> {
        self.selected.first().map(|user| user.id.as_str())
    }

    pub(super) fn is_selected(&self, user_id: &str) -> bool {
        self.selected.iter().any(|user| user.id == user_id)
    }

    pub(super) fn set_only(&mut self, user: MentionUser) {
        self.selected.clear();
        self.selected.push(user);
    }

    pub(super) fn toggle(&mut self, user: &MentionUser) {
        if let Some(index) = self.selected.iter().position(|entry| entry.id == user.id) {
            self.selected.remove(index);
        } else {
            self.selected.push(user.clone());
        }
    }

    pub(super) fn remove(&mut self, user_id: &str) {
        self.selected.retain(|user| user.id != user_id);
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected.clear();
    }
}

pub(super) struct UserPickerConfig<'a> {
    pub modal_id: &'a str,
    pub list_id: &'a str,
    pub title: &'a str,
    pub description: &'a str,
    pub search_hint: &'a str,
    pub min_width: f32,
    pub max_width: f32,
    pub submit_label: &'a str,
    pub pending_label: &'a str,
    pub multi: bool,
    pub pending: bool,
    pub close_on_backdrop: bool,
    pub disabled_label: Option<&'a str>,
}

#[derive(Clone, Copy)]
pub(super) struct UserPickerKeys {
    pub escape: bool,
    pub enter: bool,
}

pub(super) struct UserPickerRender<'a> {
    pub images: &'a mut ImageCache,
    pub presence: &'a mut PresenceState,
    pub load_images: bool,
}

pub(super) fn show_user_picker(
    ctx: &egui::Context,
    picker: &mut UserPicker,
    render: UserPickerRender<'_>,
    disabled_ids: Option<&HashSet<String>>,
    error: &mut Option<String>,
    keys: UserPickerKeys,
    config: &UserPickerConfig<'_>,
) -> Option<UserPickerAction> {
    let UserPickerRender {
        images,
        presence,
        load_images,
    } = render;
    let width = crate::ui::modal_width(ctx, config.min_width, config.max_width);
    let moved = if config.multi {
        false
    } else {
        let (up, down) = ctx.input_mut(|input| {
            if picker.search.users.is_empty() {
                (false, false)
            } else {
                (
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                )
            }
        });
        if up || down {
            let current = picker
                .selected_id()
                .and_then(|id| picker.search.users.iter().position(|user| user.id == id));
            if let Some(index) = next_selection_index(current, picker.search.users.len(), up) {
                picker.set_only(picker.search.users[index].clone());
            }
        }
        up || down
    };

    let mut action = None;
    let mut close = false;
    let modal = ui::show_modal(ctx, config.modal_id, config.title, width, |ui| {
        ui.label(config.description);
        ui.add_space(8.0);
        let filter_response = ui.add(
            egui::TextEdit::singleline(&mut picker.search.filter)
                .hint_text(config.search_hint)
                .desired_width(f32::INFINITY),
        );
        if picker.search.focus_filter {
            picker.search.focus_filter = false;
            filter_response.request_focus();
        }
        if filter_response.changed() {
            if !config.multi {
                picker.clear_selection();
            }
            *error = None;
            picker.search.begin_search(ui.ctx());
        }

        if let Some(search_error) = picker.search.error.clone() {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, &search_error);
            if ui.button("Retry").clicked() {
                if !config.multi {
                    picker.clear_selection();
                }
                *error = None;
                picker.search.begin_search(ui.ctx());
            }
        }
        if let Some(error) = error.as_deref() {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
        }

        if config.multi && !picker.selected.is_empty() {
            let mut remove = None;
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Selected ({})", picker.selected.len()));
                for user in &picker.selected {
                    let label = format!("@{} ×", user.username);
                    if ui
                        .add_enabled(!config.pending, egui::Button::new(label).small())
                        .on_hover_text(format!("Remove {}", user.full_name()))
                        .clicked()
                    {
                        remove = Some(user.id.clone());
                    }
                }
            });
            if let Some(user_id) = remove {
                picker.remove(&user_id);
                *error = None;
            }
        }

        ui.add_space(6.0);
        let mut clicked = None;
        let mut double_clicked = None;
        egui::ScrollArea::vertical()
            .id_salt(config.list_id)
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if picker.search.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Searching…");
                    });
                }
                if picker.search.users.is_empty() {
                    if !picker.search.loading && picker.search.error.is_none() {
                        ui.weak(if picker.search.filter.trim().is_empty() {
                            "No teammates found"
                        } else {
                            "No matches"
                        });
                    }
                    return;
                }
                for user in &picker.search.users {
                    let selected = picker.is_selected(&user.id);
                    let disabled = disabled_ids.is_some_and(|ids| ids.contains(&user.id));
                    let response = user_row(
                        ui,
                        user,
                        UserRowOptions {
                            selected,
                            disabled,
                            checkbox: config.multi,
                            scroll_to: !config.multi && moved && selected,
                            disabled_label: disabled.then_some(config.disabled_label).flatten(),
                            load_images,
                        },
                        images,
                        presence,
                    );
                    if response.clicked() && !disabled && !config.pending && !picker.search.loading
                    {
                        clicked = Some(user.clone());
                    }
                    if response.double_clicked()
                        && !config.multi
                        && !disabled
                        && !config.pending
                        && !picker.search.loading
                    {
                        double_clicked = Some(user.clone());
                    }
                }
            });
        if let Some(user) = clicked {
            if config.multi {
                picker.toggle(&user);
            } else {
                picker.set_only(user);
            }
            *error = None;
        }
        if let Some(user) = double_clicked
            && !config.multi
        {
            picker.set_only(user);
            action = Some(UserPickerAction::Submit);
        }
        if picker.search.truncated {
            if picker.search.filter.trim().is_empty() {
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
        let pending = config.pending;
        let can_submit = !picker.selected.is_empty() && !pending && !picker.search.loading;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(can_submit, egui::Button::new(config.submit_label))
                    .clicked()
                {
                    action = Some(UserPickerAction::Submit);
                }
                if ui
                    .add_enabled(!pending, egui::Button::new("Cancel"))
                    .clicked()
                {
                    close = true;
                }
                if pending {
                    ui.spinner();
                    ui.weak(config.pending_label);
                }
            });
        });
    });

    if action.is_none() && keys.enter && !config.pending && !picker.search.loading {
        if config.multi {
            if !picker.selected.is_empty() {
                action = Some(UserPickerAction::Submit);
            }
        } else {
            if picker.selected.is_empty()
                && let Some(user) = picker.search.users.first().cloned()
            {
                picker.set_only(user);
            }
            let available = picker
                .selected_id()
                .is_some_and(|id| picker.search.users.iter().any(|user| user.id == id));
            if available {
                action = Some(UserPickerAction::Submit);
            }
        }
    }
    if action.is_none() && !config.pending {
        let backdrop = config.close_on_backdrop && modal.dismissed;
        if close || modal.header_closed || keys.escape || backdrop {
            action = Some(UserPickerAction::Close);
        }
    }
    action
}

pub(super) struct UserRowOptions<'a> {
    pub selected: bool,
    pub disabled: bool,
    pub checkbox: bool,
    pub scroll_to: bool,
    pub disabled_label: Option<&'a str>,
    pub load_images: bool,
}

pub(super) fn user_row(
    ui: &mut egui::Ui,
    user: &MentionUser,
    options: UserRowOptions<'_>,
    images: &mut ImageCache,
    presence: &mut PresenceState,
) -> egui::Response {
    let UserRowOptions {
        selected,
        disabled,
        checkbox,
        scroll_to,
        disabled_label,
        load_images,
    } = options;
    let name = user.full_name();
    ui.push_id(("user-picker-row", &user.id), |ui| {
        let background = ui.painter().add(egui::Shape::Noop);
        let response = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    if checkbox {
                        paint_checkbox(ui, selected && !disabled, !disabled);
                    }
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
                    if disabled && let Some(label) = disabled_label {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(label);
                        });
                    }
                });
            })
            .response
            .interact(if disabled {
                egui::Sense::hover()
            } else {
                egui::Sense::click()
            });
        let fill = if selected && !disabled {
            ui.visuals().selection.bg_fill
        } else if response.hovered() && !disabled {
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
        if scroll_to {
            response.scroll_to_me(None);
        }
        if response.hovered() && !disabled {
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
