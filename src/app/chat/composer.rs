use super::*;

impl App {
    pub(in crate::app) fn show_composer_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let in_thread = self.state.thread.selected_thread.is_some();
        let editing = self.edit_post.is_some();
        let sending = self.state.sending();
        let request_focus = !editing && self.focus_composer && !sending;
        let hint = if in_thread {
            "Reply in thread…"
        } else if self.state.selected_channel.is_none() {
            "Select a channel first…"
        } else {
            "Write a message…"
        };
        let send_label = if in_thread { "Reply" } else { "Send" };
        let composer_key = self.current_composer_key();
        let selected_files = composer_key
            .as_ref()
            .and_then(|key| self.attachments.get(key))
            .cloned()
            .unwrap_or_default();
        let draft_empty = if in_thread {
            self.state.thread.thread_draft.trim().is_empty()
        } else {
            self.state.draft.trim().is_empty()
        };
        let reply_channel = self
            .state
            .thread
            .thread_channel_id
            .clone()
            .or_else(|| self.state.selected_channel.clone());
        let target_available = if in_thread {
            reply_channel.is_some()
        } else {
            self.state.selected_channel.is_some()
        };
        let composer_enabled = !sending && target_available;
        let send_enabled =
            target_available && !sending && (!draft_empty || !selected_files.is_empty());
        let attach_enabled = composer_enabled && reply_channel.is_some();
        let mention_channel = if in_thread {
            reply_channel.clone()
        } else {
            self.state.selected_channel.clone()
        };
        self.prepare_mention_channel(mention_channel.as_deref());
        let modal_open = self.has_modal();
        if sending {
            self.overlays.composer_menu = None;
        }
        let secondary_click = (!modal_open && !sending)
            .then(|| context_secondary_click(&ctx))
            .flatten();
        let mut send = false;
        let mut attach = false;
        let mut mention_active = false;
        let mut remove_files = Vec::new();
        let spellcheck_ranges = self.spellcheck_ranges();
        let mut edit_outcome = EditComposerOutcome::default();
        let mut row_outcome = None;
        egui::Panel::bottom(ui::COMPOSER_PANEL_ID)
            .default_size(ui::composer_panel_height(&ctx))
            .show(ui, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| {
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            if editing {
                                edit_outcome = self.show_edit_composer_row(
                                    ui,
                                    self.settings.send_shortcut,
                                    &spellcheck_ranges,
                                );
                            } else {
                                remove_files = ui
                                    .add_enabled_ui(!sending, |ui| {
                                        attachment_chips(ui, &selected_files)
                                    })
                                    .inner;
                                let draft = if in_thread {
                                    &mut self.state.thread.thread_draft
                                } else {
                                    &mut self.state.draft
                                };
                                let outcome = ui::composer_row_with_mentions(
                                    ui,
                                    ui::ComposerRow {
                                        draft,
                                        mention_state: &mut self.mention_input,
                                        hint,
                                        send_label,
                                        send_enabled,
                                        attach_enabled,
                                        enabled: composer_enabled,
                                        show_attach: true,
                                        editor_id: None,
                                        send_shortcut: self.settings.send_shortcut,
                                        users: self.mention_users.as_deref().unwrap_or_default(),
                                        loading: self.mention_loading,
                                        error: self.mention_error.as_deref(),
                                        request_focus,
                                        secondary_click,
                                        spellcheck_ranges: &spellcheck_ranges,
                                    },
                                );
                                send = outcome.send;
                                attach = outcome.attach;
                                mention_active = outcome.mention_active;
                                row_outcome = Some(outcome);
                            }
                        });
                });
            });
        if !editing
            && !modal_open
            && !sending
            && target_available
            && let Some(outcome) = row_outcome
        {
            let draft = if in_thread {
                &mut self.state.thread.thread_draft
            } else {
                &mut self.state.draft
            };
            show_composer_context_menu(
                &mut self.overlays.composer_menu,
                &ctx,
                outcome.editor_id,
                composer_key.as_deref(),
                outcome.editor_rect,
                outcome.secondary_click,
                draft,
            );
        }
        if editing {
            if ui::keyboard_available(ui) {
                let escaped = ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                if edit_outcome.cancel || escaped {
                    self.cancel_edit_post();
                } else if edit_outcome.save {
                    self.submit_edit_post();
                } else if edit_outcome.mention_active
                    && let Some(channel_id) = reply_channel.clone()
                {
                    self.load_mention_users(channel_id);
                }
            }
            return;
        }
        if request_focus && ui::composer_input_has_focus(&ctx) {
            self.focus_composer = false;
        }
        if ui::keyboard_available(ui) {
            self.attach_pasted_image(&ctx, composer_key.as_deref());
        }
        if mention_active && let Some(channel_id) = reply_channel.clone() {
            self.load_mention_users(channel_id);
        }
        if send {
            self.focus_composer = true;
            if in_thread {
                let (Some(channel_id), Some(root_id)) = (
                    reply_channel.clone(),
                    self.state.thread.selected_thread.clone(),
                ) else {
                    return;
                };
                let message = self.state.thread.thread_draft.clone();
                let files = composer_key
                    .as_ref()
                    .and_then(|key| self.attachments.get(key))
                    .cloned()
                    .unwrap_or_default();
                self.handle_action(Action::SendPost {
                    channel_id,
                    root_id: Some(root_id),
                    message,
                    composer_key: composer_key.clone().unwrap_or_default(),
                    files,
                });
            } else if let Some(channel_id) = self.state.selected_channel.clone() {
                let message = self.state.draft.clone();
                let files = composer_key
                    .as_ref()
                    .and_then(|key| self.attachments.get(key))
                    .cloned()
                    .unwrap_or_default();
                self.handle_action(Action::SendPost {
                    channel_id,
                    root_id: None,
                    message,
                    composer_key: composer_key.clone().unwrap_or_default(),
                    files,
                });
            }
        }
        if let Some(key) = composer_key.as_deref() {
            let emptied = remove_selected_files(&mut self.attachments, key, &remove_files);
            if emptied && !remove_files.is_empty() {
                ui::reset_composer_panel_height(&ctx);
            }
            if attach {
                self.pick_attachments(key.to_owned());
            }
        }
    }

    pub(in crate::app) fn current_composer_key(&self) -> Option<String> {
        if let Some(root) = self.state.thread.selected_thread.as_deref() {
            let channel = self
                .state
                .thread
                .thread_channel_id
                .as_deref()
                .or(self.state.selected_channel.as_deref())?;
            return Some(thread_composer_key(channel, root));
        }
        self.state
            .selected_channel
            .as_deref()
            .map(channel_composer_key)
    }
}

#[cfg(test)]
pub(crate) fn context_menu_item_rect(ctx: &egui::Context, name: &str) -> Option<egui::Rect> {
    ctx.data(|data| data.get_temp(egui::Id::unique(("composer-context-menu-item", name))))
}

#[cfg(test)]
fn remember_menu_item(ctx: &egui::Context, name: &str, response: &egui::Response) {
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::unique(("composer-context-menu-item", name)),
            response.rect,
        );
    });
}

#[cfg(not(test))]
fn remember_menu_item(_ctx: &egui::Context, _name: &str, _response: &egui::Response) {}

pub(crate) struct ComposerMenu {
    editor_id: egui::Id,
    composer_key: Option<String>,
    pos: egui::Pos2,
    fresh: bool,
    selection: Option<(std::ops::Range<usize>, String)>,
}

#[derive(Clone, Copy)]
enum ComposerMenuAction {
    Cut,
    Copy,
    Paste,
    Format(ui::ComposerFormat),
}

pub(crate) fn show_composer_context_menu(
    menu: &mut Option<ComposerMenu>,
    ctx: &egui::Context,
    editor_id: egui::Id,
    composer_key: Option<&str>,
    editor_rect: egui::Rect,
    click: Option<egui::Pos2>,
    draft: &mut String,
) {
    let key = composer_key.map(str::to_owned);
    if let Some(pos) = click.filter(|pos| editor_rect.contains(*pos)) {
        let selection = ui::text_edit_selection(ctx, editor_id)
            .map(|range| (range.clone(), ui::text_in_char_range(draft, range)));
        *menu = Some(ComposerMenu {
            editor_id,
            composer_key: key.clone(),
            pos,
            fresh: true,
            selection,
        });
    }
    if menu
        .as_ref()
        .is_some_and(|menu| menu.editor_id != editor_id || menu.composer_key != key)
    {
        *menu = None;
    }
    let Some(open) = menu.as_mut() else {
        return;
    };
    let selection = open.selection.as_ref().and_then(|(range, text)| {
        (ui::text_in_char_range(draft, range.clone()) == *text).then_some(range.clone())
    });
    let has_selection = selection.is_some();
    let format_available = ui::selection_has_formattable_text(draft, selection.clone());
    let mut action = None;
    let rect = show_context_menu(ctx, "composer-context-menu", open.pos, [180.0, 0.0], |ui| {
        ui.set_min_width(180.0);
        let cut = ui.add_enabled(has_selection, egui::Button::new("Cut"));
        remember_menu_item(ui.ctx(), "cut", &cut);
        if cut.clicked() {
            action = Some(ComposerMenuAction::Cut);
        }
        let copy = ui.add_enabled(has_selection, egui::Button::new("Copy"));
        remember_menu_item(ui.ctx(), "copy", &copy);
        if copy.clicked() {
            action = Some(ComposerMenuAction::Copy);
        }
        let paste = ui.button("Paste");
        remember_menu_item(ui.ctx(), "paste", &paste);
        if paste.clicked() {
            action = Some(ComposerMenuAction::Paste);
        }
        ui.separator();
        ui.add_enabled_ui(format_available, |ui| {
            let formatting = ui.menu_button("Formatting", |ui| {
                for (name, label, format) in [
                    ("bold", "Bold", ui::ComposerFormat::Bold),
                    ("italic", "Italic", ui::ComposerFormat::Italic),
                    (
                        "strikethrough",
                        "Strikethrough",
                        ui::ComposerFormat::Strikethrough,
                    ),
                    ("heading", "Heading", ui::ComposerFormat::Heading),
                    ("code", "Code", ui::ComposerFormat::Code),
                    ("quote", "Quote", ui::ComposerFormat::Quote),
                ] {
                    let item = ui.button(label);
                    remember_menu_item(ui.ctx(), name, &item);
                    if item.clicked() {
                        action = Some(ComposerMenuAction::Format(format));
                    }
                }
            });
            remember_menu_item(ui.ctx(), "formatting", &formatting.response);
        });
    });
    let dismissed = context_menu_dismissed(ctx, rect, open.fresh);
    open.fresh = false;
    if let Some(action) = action {
        *menu = None;
        match action {
            ComposerMenuAction::Copy => {
                if let Some(range) = selection {
                    ctx.copy_text(ui::text_in_char_range(draft, range));
                }
            }
            ComposerMenuAction::Cut => {
                if let Some(range) = selection {
                    ctx.copy_text(ui::text_in_char_range(draft, range.clone()));
                    let caret = ui::delete_char_range(draft, range);
                    ui::set_text_selection(ctx, editor_id, caret..caret);
                }
            }
            ComposerMenuAction::Paste => {
                if let Some(range) = selection.clone() {
                    ui::set_text_selection(ctx, editor_id, range);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            ComposerMenuAction::Format(format) => {
                if let Some(range) = selection
                    && let Some(selected) = ui::apply_composer_format(draft, range, format)
                {
                    ui::set_text_selection(ctx, editor_id, selected);
                }
            }
        }
        ctx.request_repaint();
    } else if dismissed {
        *menu = None;
        return;
    }
    ctx.memory_mut(|memory| memory.request_focus(editor_id));
}
