use crate::settings::SendShortcut;

const COMPOSER_INPUT_HEIGHT: f32 = 54.0;

const COMPOSER_PANEL_EXTRA: f32 = 17.0;

pub const COMPOSER_PANEL_ID: &str = "message-composer";

pub const COMPOSER_INPUT_ID: &str = "message-composer-input";

pub const EDIT_POST_INPUT_ID: &str = "edit-post-input";

fn composer_input_id() -> egui::Id {
    egui::Id::unique(COMPOSER_INPUT_ID)
}

pub fn edit_post_input_id() -> egui::Id {
    egui::Id::unique(EDIT_POST_INPUT_ID)
}

fn composer_control<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let offset = ((COMPOSER_INPUT_HEIGHT - ui.spacing().interact_size.y) * 0.5).max(0.0);
    egui::Frame::new()
        .inner_margin(egui::Margin {
            top: offset.round() as i8,
            ..Default::default()
        })
        .show(ui, add_contents)
        .inner
}

fn attach_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let response = if let Some(texture) = attach_icon_texture(ui.ctx()) {
        let image = egui::Image::new(egui::load::SizedTexture::new(
            texture.id(),
            egui::vec2(18.0, 15.0),
        ));
        ui.add_enabled(
            enabled,
            egui::Button::image(image).image_tint_follows_text_color(true),
        )
    } else {
        ui.add_enabled(enabled, egui::Button::new("📎"))
    };
    response.on_hover_text("Attach files")
}

fn attach_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique("mmzero-attach-icon");
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let entry = crate::emoji::find_exact("paperclip")?;
    let png = crate::emoji::png(entry)?;
    let image = crate::images::decode_image(png, 128).ok()?;
    let texture = ctx.load_texture(
        "mmzero-attach-icon",
        image.into_color_image(),
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}

pub const LOGIN_PASSWORD_ID: &str = "login-password";

pub fn composer_input_has_focus(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| memory.has_focus(composer_input_id()))
}

pub fn take_pasted_image(ctx: &egui::Context) -> Option<egui::ColorImage> {
    ctx.input_mut(|input| {
        let index = input
            .events
            .iter()
            .position(|event| matches!(event, egui::Event::PasteImage(_)))?;
        let egui::Event::PasteImage(image) = input.events.remove(index) else {
            unreachable!("position matched a PasteImage event");
        };
        Some(image.as_ref().clone())
    })
}

#[cfg(test)]
pub(crate) trait TestContextExt {
    fn run_test_ui(
        &self,
        input: egui::RawInput,
        run: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput;
}

#[cfg(test)]
impl TestContextExt for egui::Context {
    fn run_test_ui(
        &self,
        input: egui::RawInput,
        run: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let mut output = self.run_ui(input, run);

        output.textures_delta.clear();
        output
    }
}

pub fn clear_text_edit_state(ctx: &egui::Context, id: egui::Id) {
    egui::TextEdit::store_state(ctx, id, egui::widgets::text_edit::TextEditState::default());
}

pub fn composer_panel_height(ctx: &egui::Context) -> f32 {
    let style = ctx.global_style();
    let text_height =
        ctx.fonts_mut(|fonts| fonts.row_height(&egui::TextStyle::Body.resolve(&style)));
    let button_height = text_height + 2.0 * style.spacing.button_padding.y;
    button_height.max(COMPOSER_INPUT_HEIGHT) + COMPOSER_PANEL_EXTRA
}

pub fn reset_composer_panel_height(ctx: &egui::Context) {
    let height = composer_panel_height(ctx);
    let width = ctx.content_rect().width();
    let panel_id = composer_panel_id(ctx);
    ctx.data_mut(|data| {
        data.insert_persisted(
            panel_id,
            egui::containers::panel::PanelState {
                outer_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height)),
            },
        );
    });
}

pub fn reset_status_bar_height(ctx: &egui::Context) {
    let style = ctx.global_style();
    let line_height =
        ctx.fonts_mut(|fonts| fonts.row_height(&egui::TextStyle::Body.resolve(&style)));
    let height = line_height + 6.0;
    let width = ctx.content_rect().width();
    let panel_id = ctx
        .viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new("status-bar"));
    ctx.data_mut(|data| {
        data.insert_persisted(
            panel_id,
            egui::containers::panel::PanelState {
                outer_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height)),
            },
        );
    });
}

fn composer_panel_id(ctx: &egui::Context) -> egui::Id {
    ctx.viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new(COMPOSER_PANEL_ID))
}

pub fn modal_header(ui: &mut egui::Ui, title: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.strong(title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Close").clicked() {
                close = true;
            }
        });
    });
    ui.separator();
    close
}

pub fn keyboard_available(ui: &egui::Ui) -> bool {
    ui.ctx()
        .memory(|memory| memory.is_above_modal_layer(ui.layer_id()))
}

pub fn keyboard_scroll(ui: &egui::Ui, page_height: f32) -> bool {
    if !keyboard_available(ui) {
        return false;
    }
    let line = ui.text_style_height(&egui::TextStyle::Body) * 3.0;
    let page = (page_height * 0.85).max(line);
    let typing = ui.ctx().egui_wants_keyboard_input();
    let mut delta = 0.0;
    ui.ctx().input_mut(|input| {
        if !typing {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                delta += line;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                delta -= line;
            }
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) {
            delta += page;
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) {
            delta -= page;
        }
    });
    if delta == 0.0 {
        return false;
    }
    ui.scroll_with_delta(egui::vec2(0.0, delta));
    true
}

pub fn keyboard_scroll_in(ui: &egui::Ui, area: egui::Rect, page_height: f32) -> bool {
    if !ui.rect_contains_pointer(area) {
        return false;
    }
    keyboard_scroll(ui, page_height)
}

#[cfg(test)]
pub fn composer_row(
    ui: &mut egui::Ui,
    draft: &mut String,
    hint: &str,
    send_label: &str,
    send_enabled: bool,
    send_shortcut: SendShortcut,
) -> bool {
    composer_row_with_attach(
        ui,
        draft,
        hint,
        send_label,
        send_enabled,
        false,
        send_shortcut,
    )
    .0
}

#[cfg(test)]
pub fn composer_row_with_attach(
    ui: &mut egui::Ui,
    draft: &mut String,
    hint: &str,
    send_label: &str,
    send_enabled: bool,
    attach_enabled: bool,
    send_shortcut: SendShortcut,
) -> (bool, bool) {
    let mut mention_state = MentionInputState::default();
    let outcome = composer_row_with_mentions(
        ui,
        ComposerRow {
            draft,
            mention_state: &mut mention_state,
            hint,
            send_label,
            send_enabled,
            attach_enabled,
            enabled: true,
            show_attach: true,
            editor_id: None,
            send_shortcut,
            users: &[],
            loading: false,
            error: None,
            request_focus: false,
            secondary_click: None,
            spellcheck_ranges: &[],
        },
    );
    (outcome.send, outcome.attach)
}

#[derive(Default)]
pub struct MentionInputState {
    selected: usize,
    dismissed: Option<String>,
}

pub struct ComposerRow<'a> {
    pub draft: &'a mut String,
    pub mention_state: &'a mut MentionInputState,
    pub hint: &'a str,
    pub send_label: &'a str,
    pub send_enabled: bool,
    pub attach_enabled: bool,
    pub enabled: bool,
    pub show_attach: bool,
    pub editor_id: Option<egui::Id>,
    pub send_shortcut: SendShortcut,
    pub users: &'a [crate::mattermost::MentionUser],
    pub loading: bool,
    pub error: Option<&'a str>,
    pub request_focus: bool,
    pub secondary_click: Option<egui::Pos2>,
    pub spellcheck_ranges: &'a [std::ops::Range<usize>],
}

#[derive(Clone, Copy)]
pub struct ComposerOutcome {
    pub send: bool,
    pub attach: bool,
    pub mention_active: bool,
    pub editor_id: egui::Id,
    pub editor_rect: egui::Rect,
    pub secondary_click: Option<egui::Pos2>,
    #[cfg(test)]
    pub input_height: f32,
}

pub fn composer_row_with_mentions(ui: &mut egui::Ui, row: ComposerRow<'_>) -> ComposerOutcome {
    if row.enabled {
        composer_row_content(ui, row)
    } else {
        ui.add_enabled_ui(false, |ui| composer_row_content(ui, row))
            .inner
    }
}

fn composer_row_content(ui: &mut egui::Ui, row: ComposerRow<'_>) -> ComposerOutcome {
    let ComposerRow {
        draft,
        mention_state,
        hint,
        send_label,
        send_enabled,
        attach_enabled,
        enabled: _,
        show_attach,
        editor_id,
        send_shortcut,
        users,
        loading,
        error,
        request_focus,
        secondary_click,
        spellcheck_ranges,
    } = row;
    let mut send_pressed = false;
    let mut attach_pressed = false;
    let mut mention_active = false;
    let mut editor_click = None;
    let mut editor_rect = egui::Rect::NOTHING;
    let editor_id = editor_id.unwrap_or_else(composer_input_id);
    let enabled = ui.is_enabled();
    if !enabled {
        ui.ctx()
            .memory_mut(|memory| memory.surrender_focus(editor_id));
    }
    #[cfg(test)]
    let mut input_height = 0.0;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        let send_tooltip = format!("{send_label} ({})", send_shortcut.label());
        let send = composer_control(ui, |ui| {
            ui.add_enabled(send_enabled, egui::Button::new(send_label))
                .on_hover_text(&send_tooltip)
                .on_disabled_hover_text(&send_tooltip)
        });
        if show_attach {
            attach_pressed = composer_control(ui, |ui| attach_button(ui, attach_enabled)).clicked();
        }
        if enabled && keyboard_available(ui) {
            handle_composer_word_shortcuts(ui.ctx(), editor_id, draft);
        }
        let focused = enabled
            && ui.ctx().memory(|memory| memory.has_focus(editor_id))
            && keyboard_available(ui);

        let query = focused
            .then(|| mention_query(ui.ctx(), editor_id, draft))
            .flatten();
        let query_available = query
            .as_ref()
            .is_some_and(|active| mention_state.dismissed.as_deref() != Some(active.raw.as_str()));
        if query_available && let Some(active) = query.as_ref() {
            let matching = filter_mention_users(users, &active.needle);
            let mut selected = mention_state.selected.min(matching.len().saturating_sub(1));
            let key = ui.ctx().input_mut(|input| {
                let up = !matching.is_empty()
                    && input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                let down = !matching.is_empty()
                    && input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                let accept = !matching.is_empty()
                    && (input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        || input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                let escape = input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                (up, down, accept, escape)
            });
            if key.0 && !matching.is_empty() {
                selected = if selected == 0 {
                    matching.len() - 1
                } else {
                    selected - 1
                };
            }
            if key.1 && !matching.is_empty() {
                selected = (selected + 1) % matching.len();
            }
            mention_state.selected = selected;
            if key.3 {
                mention_state.dismissed = Some(active.raw.clone());
            } else if key.2 && !matching.is_empty() {
                replace_mention(ui.ctx(), editor_id, draft, active, matching[selected]);
                mention_state.dismissed = None;
            }
        }
        let send_key = focused
            && ui
                .ctx()
                .input_mut(|input| consume_send_key(input, send_shortcut));
        let output = egui::TextEdit::multiline(draft)
            .id(editor_id)
            .desired_rows(2)
            .desired_width(ui.available_width())
            .min_size(egui::vec2(0.0, COMPOSER_INPUT_HEIGHT))
            .hint_text(hint)
            .show(ui);
        if !output.response.response.changed() && !spellcheck_ranges.is_empty() {
            paint_spellcheck_underlines(ui, &output, spellcheck_ranges);
        }
        let response = output.response.response;
        editor_rect = response.rect;
        if request_focus && enabled {
            response.request_focus();
        }
        if let Some(click) = secondary_click.filter(|pos| response.rect.contains(*pos)) {
            let cursor = output.galley.cursor_from_pos(click - output.galley_pos);
            let keep_selection = output.state.cursor.char_range().is_some_and(|range| {
                let [start, end] = range.sorted_cursors();
                start.index.0 < end.index.0
                    && start.index.0 <= cursor.index.0
                    && cursor.index.0 <= end.index.0
            });
            if !keep_selection {
                let mut state = output.state.clone();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                state.store(ui.ctx(), editor_id);
            }
            ui.ctx()
                .memory_mut(|memory| memory.request_focus(editor_id));
            editor_click = Some(click);
        }
        if focused && !response.has_focus() {
            ui.ctx().request_repaint();
        }
        if let Some(active) = mention_query(ui.ctx(), editor_id, draft)
            .filter(|_| (focused || response.has_focus()) && keyboard_available(ui))
        {
            if mention_state.dismissed.as_deref() != Some(&active.raw) {
                mention_active = true;
                let matching = filter_mention_users(users, &active.needle);
                mention_state.selected =
                    mention_state.selected.min(matching.len().saturating_sub(1));
                let popup_id = editor_id.with("mention-popup");
                egui::Area::new(popup_id)
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(response.rect.left(), response.rect.top() - 4.0))
                    .pivot(egui::Align2::LEFT_BOTTOM)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_min_width(response.rect.width().min(320.0));
                            if loading {
                                ui.label("Loading chat members…");
                            } else if let Some(error) = error {
                                ui.label(error);
                            } else if matching.is_empty() {
                                ui.label("No matching users");
                            } else {
                                egui::ScrollArea::vertical().max_height(8.0 * 28.0).show(
                                    ui,
                                    |ui| {
                                        for (index, user) in matching.iter().enumerate() {
                                            let title = if user.display_name == user.username {
                                                user.display_name.clone()
                                            } else {
                                                format!("{}  @{}", user.display_name, user.username)
                                            };
                                            let response = ui.selectable_label(
                                                index == mention_state.selected,
                                                title,
                                            );
                                            if index == mention_state.selected {
                                                ui.scroll_to_rect(response.rect, None);
                                            }
                                            if response.clicked() {
                                                replace_mention(
                                                    ui.ctx(),
                                                    editor_id,
                                                    draft,
                                                    &active,
                                                    user,
                                                );
                                                ui.ctx().memory_mut(|memory| {
                                                    memory.request_focus(editor_id)
                                                });
                                                mention_state.dismissed = None;
                                            }
                                        }
                                    },
                                );
                            }
                        });
                    });
            }
        } else {
            mention_state.dismissed = None;
        }
        if response.changed() {
            mention_state.selected = 0;
            mention_state.dismissed = None;
        }
        send_pressed = send.clicked() || (send_key && send_enabled);
        #[cfg(test)]
        {
            input_height = response.rect.height();
        }
    });
    ComposerOutcome {
        send: send_pressed,
        attach: attach_pressed,
        mention_active,
        editor_id,
        editor_rect,
        secondary_click: editor_click,
        #[cfg(test)]
        input_height,
    }
}

fn paint_spellcheck_underlines(
    ui: &egui::Ui,
    output: &egui::text_edit::TextEditOutput,
    ranges: &[std::ops::Range<usize>],
) {
    let clip = output
        .text_clip_rect
        .intersect(output.response.response.rect);
    if !clip.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    let stroke = egui::Stroke::new(1.0, ui.visuals().error_fg_color);
    let mut char_cursor = 0usize;
    for row in &output.galley.rows {
        let glyph_count = row.glyphs.len();
        let row_start = char_cursor;
        let row_end = row_start + glyph_count;
        char_cursor += glyph_count + usize::from(row.ends_with_newline);
        if glyph_count == 0 {
            continue;
        }
        for range in ranges {
            let start = range.start.max(row_start);
            let end = range.end.min(row_end);
            if start >= end {
                continue;
            }
            let first = &row.glyphs[start - row_start];
            let last = &row.glyphs[end - row_start - 1];
            let x0 = output.galley_pos.x + row.pos.x + first.pos.x;
            let x1 = output.galley_pos.x + row.pos.x + last.pos.x + last.advance_width;
            let y = output.galley_pos.y + row.pos.y + last.logical_rect().bottom() - 1.0;
            let points = wavy_underline_points(egui::pos2(x0, y), x1, 1.2);
            if points.len() >= 2 {
                painter.add(egui::Shape::line(points, stroke));
            }
        }
    }
}

fn wavy_underline_points(start: egui::Pos2, end_x: f32, amplitude: f32) -> Vec<egui::Pos2> {
    let length = end_x - start.x;
    if !length.is_finite() || length <= 0.0 {
        return Vec::new();
    }
    let segments = ((length / 3.0).ceil() as usize).max(1);
    let mut points = Vec::with_capacity(segments + 1);
    points.push(start);
    for index in 1..=segments {
        let x = start.x + length * index as f32 / segments as f32;
        let offset = if index % 2 == 1 {
            -amplitude
        } else {
            amplitude
        };
        points.push(egui::pos2(x, start.y + offset));
    }
    points
}

fn consume_send_key(input: &mut egui::InputState, shortcut: SendShortcut) -> bool {
    let modifiers = match shortcut {
        SendShortcut::Enter => egui::Modifiers::NONE,
        SendShortcut::CtrlEnter => egui::Modifiers::COMMAND,
        SendShortcut::ShiftEnter => egui::Modifiers::SHIFT,
    };
    let mut consumed = false;
    input.events.retain(|event| {
        let matches = matches!(
            event,
            egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                modifiers: event_modifiers,
                ..
            } if event_modifiers.matches_exact(modifiers)
        );
        consumed |= matches;
        !matches
    });
    consumed
}

struct MentionQuery {
    raw: String,
    needle: String,
    start: usize,
    end: usize,
}

fn mention_query(ctx: &egui::Context, id: egui::Id, text: &str) -> Option<MentionQuery> {
    let state = egui::TextEdit::load_state(ctx, id)?;
    let cursor = state
        .cursor
        .char_range()?
        .primary
        .index
        .0
        .min(text.chars().count());
    mention_query_at_cursor(text, cursor)
}

fn mention_query_at_cursor(text: &str, cursor: usize) -> Option<MentionQuery> {
    let chars = text.chars().collect::<Vec<_>>();
    let at = (0..cursor).rev().find(|index| chars[*index] == '@')?;
    if at > 0 && !chars[at - 1].is_whitespace() {
        return None;
    }
    let end = (at + 1..chars.len())
        .find(|index| !is_mention_token_char(chars[*index]))
        .unwrap_or(chars.len());
    if cursor < at + 1 || cursor > end {
        return None;
    }
    let needle = chars[at + 1..cursor].iter().collect::<String>();
    let raw = chars[at..end].iter().collect::<String>();
    Some(MentionQuery {
        raw,
        needle,
        start: at,
        end,
    })
}

fn is_mention_token_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '.')
}

fn filter_mention_users<'a>(
    users: &'a [crate::mattermost::MentionUser],
    needle: &str,
) -> Vec<&'a crate::mattermost::MentionUser> {
    let needle = needle.to_lowercase();
    users
        .iter()
        .filter(|user| {
            [
                user.username.as_str(),
                user.display_name.as_str(),
                user.nickname.as_str(),
                user.first_name.as_str(),
                user.last_name.as_str(),
            ]
            .iter()
            .any(|field| field.to_lowercase().contains(&needle))
        })
        .collect()
}

fn replace_mention(
    ctx: &egui::Context,
    id: egui::Id,
    draft: &mut String,
    query: &MentionQuery,
    user: &crate::mattermost::MentionUser,
) {
    let replacement = format!("@{} ", user.username);
    let start = byte_index_at_char(draft, query.start);
    let end = byte_index_at_char(draft, query.end);
    draft.replace_range(start..end, &replacement);
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(query.start + replacement.chars().count()),
        )));
    state.store(ctx, id);
}

#[cfg(test)]
mod mention_tests {
    use super::*;

    fn user(
        username: &str,
        display_name: &str,
        first_name: &str,
    ) -> crate::mattermost::MentionUser {
        crate::mattermost::MentionUser {
            id: username.to_owned(),
            username: username.to_owned(),
            display_name: display_name.to_owned(),
            first_name: first_name.to_owned(),
            last_name: String::new(),
            nickname: String::new(),
        }
    }

    #[test]
    fn mention_filter_matches_substrings_case_insensitively_across_profile_fields() {
        let users = vec![
            user("alice", "Alice Example", "Alice"),
            user("bob", "Bob Builder", "Bob"),
        ];
        assert_eq!(filter_mention_users(&users, "EXAM"), vec![&users[0]]);
        assert_eq!(filter_mention_users(&users, "bui"), vec![&users[1]]);
        assert_eq!(filter_mention_users(&users, "ali"), vec![&users[0]]);
        assert!(filter_mention_users(&users, "missing").is_empty());
        assert_eq!(filter_mention_users(&users, ""), vec![&users[0], &users[1]]);
    }

    #[test]
    fn byte_index_at_char_handles_unicode_and_end_of_text() {
        assert_eq!(byte_index_at_char("é@фи", 1), 2);
        assert_eq!(byte_index_at_char("é@фи", 4), "é@фи".len());
    }

    #[test]
    fn mention_trigger_is_at_word_boundary_and_tracks_full_token() {
        let query = mention_query_at_cursor("hello @алица tail", 10).unwrap();
        assert_eq!(query.needle, "али");
        assert_eq!(query.raw, "@алица");
        assert_eq!((query.start, query.end), (6, 12));
        assert!(mention_query_at_cursor("a@alice", 7).is_none());
        assert!(mention_query_at_cursor("hello @alice", 4).is_none());
        assert_eq!(mention_query_at_cursor("@ alice", 1).unwrap().needle, "");
        assert_eq!(mention_query_at_cursor("@", 1).unwrap().needle, "");
    }
}

#[derive(Clone, Copy)]
enum ComposerWordShortcut {
    Backspace,
    Left { shift: bool },
    Right { shift: bool },
}

fn word_shortcut_matches(modifiers: egui::Modifiers) -> bool {
    modifiers.matches_logically(word_shortcut_pattern())
}

fn word_shortcut_pattern() -> egui::Modifiers {
    if cfg!(target_os = "macos") {
        egui::Modifiers::ALT
    } else {
        egui::Modifiers::CTRL
    }
}

fn handle_composer_word_shortcuts(ctx: &egui::Context, id: egui::Id, text: &mut String) {
    if !ctx.memory(|memory| memory.has_focus(id)) {
        return;
    }

    let shortcuts = ctx.input_mut(|input| {
        let mut shortcuts = Vec::new();
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if !word_shortcut_matches(*modifiers) {
                return true;
            }
            let shortcut = match key {
                egui::Key::Backspace => ComposerWordShortcut::Backspace,
                egui::Key::ArrowLeft => ComposerWordShortcut::Left {
                    shift: modifiers.shift,
                },
                egui::Key::ArrowRight => ComposerWordShortcut::Right {
                    shift: modifiers.shift,
                },
                _ => return true,
            };
            shortcuts.push(shortcut);
            false
        });
        shortcuts
    });

    if shortcuts.is_empty() {
        return;
    }

    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let initial_count = text.chars().count();
    let mut range = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(initial_count)));

    for shortcut in shortcuts {
        let char_count = text.chars().count();
        let [start, end] = range.sorted_cursors();
        let low = start.index.0.min(char_count);
        let high = end.index.0.min(char_count);
        match shortcut {
            ComposerWordShortcut::Backspace => {
                let from = if low != high {
                    low
                } else {
                    previous_word_boundary(text, low)
                };
                if from < high {
                    let byte_start = byte_index_at_char(text, from);
                    let byte_end = byte_index_at_char(text, high);
                    text.replace_range(byte_start..byte_end, "");
                    range = CCursorRange::one(CCursor::new(from));
                }
            }
            ComposerWordShortcut::Left { shift } => {
                let cursor = range.primary.index.0.min(char_count);
                let next = if low != high && !shift {
                    low
                } else {
                    previous_word_boundary(text, cursor)
                };
                range = if shift {
                    CCursorRange {
                        primary: CCursor::new(next),
                        secondary: range.secondary,
                        h_pos: None,
                    }
                } else {
                    CCursorRange::one(CCursor::new(next))
                };
            }
            ComposerWordShortcut::Right { shift } => {
                let cursor = range.primary.index.0.min(char_count);
                let next = if low != high && !shift {
                    high
                } else {
                    next_word_boundary(text, cursor)
                };
                range = if shift {
                    CCursorRange {
                        primary: CCursor::new(next),
                        secondary: range.secondary,
                        h_pos: None,
                    }
                } else {
                    CCursorRange::one(CCursor::new(next))
                };
            }
        }
    }

    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
}

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn previous_word_boundary(text: &str, cursor: usize) -> usize {
    let characters: Vec<char> = text.chars().collect();
    let mut boundary = cursor.min(characters.len());
    if boundary > 0 && !is_word_char(characters[boundary - 1]) {
        while boundary > 0 && !is_word_char(characters[boundary - 1]) {
            boundary -= 1;
        }
    }
    while boundary > 0 && is_word_char(characters[boundary - 1]) {
        boundary -= 1;
    }
    boundary
}

fn next_word_boundary(text: &str, cursor: usize) -> usize {
    let characters: Vec<char> = text.chars().collect();
    let mut boundary = cursor.min(characters.len());
    while boundary < characters.len() && !is_word_char(characters[boundary]) {
        boundary += 1;
    }
    while boundary < characters.len() && is_word_char(characters[boundary]) {
        boundary += 1;
    }
    boundary
}

fn byte_index_at_char(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(byte_index, _)| byte_index)
}

pub(crate) fn text_edit_selection(
    ctx: &egui::Context,
    id: egui::Id,
) -> Option<std::ops::Range<usize>> {
    let state = egui::TextEdit::load_state(ctx, id)?;
    let [start, end] = state.cursor.char_range()?.sorted_cursors();
    (start.index.0 < end.index.0).then_some(start.index.0..end.index.0)
}

pub(crate) fn text_in_char_range(text: &str, range: std::ops::Range<usize>) -> String {
    let count = text.chars().count();
    let start = range.start.min(count);
    let end = range.end.min(count).max(start);
    text.chars().skip(start).take(end - start).collect()
}

pub(crate) fn selection_has_formattable_text(
    text: &str,
    selection: Option<std::ops::Range<usize>>,
) -> bool {
    selection.is_some_and(|range| !text_in_char_range(text, range).trim().is_empty())
}

pub(crate) fn delete_char_range(text: &mut String, range: std::ops::Range<usize>) -> usize {
    let count = text.chars().count();
    let start = range.start.min(count);
    let end = range.end.min(count).max(start);
    let byte_start = byte_index_at_char(text, start);
    let byte_end = byte_index_at_char(text, end);
    text.replace_range(byte_start..byte_end, "");
    start
}

pub(crate) fn set_text_selection(ctx: &egui::Context, id: egui::Id, range: std::ops::Range<usize>) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(range.start),
            egui::text::CCursor::new(range.end),
        )));
    state.store(ctx, id);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComposerFormat {
    Bold,
    Italic,
    Strikethrough,
    Heading,
    Code,
    Quote,
}

const BOLD_MARKER: [char; 2] = ['*', '*'];
const ITALIC_MARKER: [char; 1] = ['*'];
const STRIKETHROUGH_MARKER: [char; 2] = ['~', '~'];
const CODE_MARKER: [char; 1] = ['`'];
const HEADING_PREFIX: [char; 4] = ['#', '#', '#', ' '];
const QUOTE_PREFIX: [char; 2] = ['>', ' '];

pub(crate) fn apply_composer_format(
    text: &mut String,
    selection: std::ops::Range<usize>,
    format: ComposerFormat,
) -> Option<std::ops::Range<usize>> {
    let count = text.chars().count();
    let start = selection.start.min(count);
    let end = selection.end.min(count);
    if start >= end {
        return None;
    }
    let mut characters: Vec<char> = text.chars().collect();
    if characters[start..end]
        .iter()
        .all(|character| character.is_whitespace())
    {
        return None;
    }
    let result = match format {
        ComposerFormat::Bold => toggle_inline(&mut characters, start, end, &BOLD_MARKER),
        ComposerFormat::Italic => toggle_inline(&mut characters, start, end, &ITALIC_MARKER),
        ComposerFormat::Strikethrough => {
            toggle_inline(&mut characters, start, end, &STRIKETHROUGH_MARKER)
        }
        ComposerFormat::Heading => toggle_line_prefix(&mut characters, start, end, &HEADING_PREFIX),
        ComposerFormat::Quote => toggle_line_prefix(&mut characters, start, end, &QUOTE_PREFIX),
        ComposerFormat::Code => {
            if characters[start..end].contains(&'\n') {
                toggle_code_block(&mut characters, start, end)
            } else {
                toggle_inline(&mut characters, start, end, &CODE_MARKER)
            }
        }
    }?;
    *text = characters.into_iter().collect();
    Some(result)
}

fn inline_marker_present(core: &[char], marker: &[char]) -> bool {
    let Some(&unit) = marker.first() else {
        return false;
    };
    if marker.iter().any(|&character| character != unit) || core.len() < marker.len() * 2 {
        return false;
    }
    let leading = core
        .iter()
        .take_while(|&&character| character == unit)
        .count();
    let trailing = core
        .iter()
        .rev()
        .take_while(|&&character| character == unit)
        .count();
    if marker.len() == 1 && unit == '*' {
        leading % 2 == 1 && trailing % 2 == 1
    } else {
        leading >= marker.len() && trailing >= marker.len()
    }
}

fn toggle_inline(
    characters: &mut Vec<char>,
    mut start: usize,
    mut end: usize,
    marker: &[char],
) -> Option<std::ops::Range<usize>> {
    let len = marker.len();
    if len == 0 || start >= end {
        return None;
    }
    let unit = marker[0];
    if marker.iter().all(|&character| character == unit) {
        let mut left = start;
        while left > 0 && characters[left - 1] == unit {
            left -= 1;
        }
        let mut right = end;
        while right < characters.len() && characters[right] == unit {
            right += 1;
        }
        if left < start && right > end {
            start = left;
            end = right;
        }
    }
    let mut segments = Vec::new();
    let mut line_start = start;
    while line_start < end {
        let line_end = (line_start..end)
            .find(|&index| characters[index] == '\n')
            .unwrap_or(end);
        let leading = characters[line_start..line_end]
            .iter()
            .take_while(|character| character.is_whitespace())
            .count();
        let trailing = characters[line_start..line_end]
            .iter()
            .rev()
            .take_while(|character| character.is_whitespace())
            .count();
        let core_start = line_start + leading;
        let core_end = line_end.saturating_sub(trailing).max(core_start);
        segments.push((line_start, line_end, core_start, core_end));
        if line_end < end {
            line_start = line_end + 1;
        } else {
            line_start = end;
        }
    }
    let wrapped: Vec<bool> = segments
        .iter()
        .filter(|(_, _, core_start, core_end)| core_start < core_end)
        .map(|(_, _, core_start, core_end)| {
            inline_marker_present(&characters[*core_start..*core_end], marker)
        })
        .collect();
    let unwrap = !wrapped.is_empty() && wrapped.iter().all(|&present| present);
    let mut formatted = Vec::with_capacity(end - start + 2 * len);
    for (line_start, line_end, core_start, core_end) in segments {
        formatted.extend_from_slice(&characters[line_start..core_start]);
        if core_start < core_end {
            if unwrap && core_end - core_start >= 2 * len {
                formatted.extend_from_slice(&characters[core_start + len..core_end - len]);
            } else if inline_marker_present(&characters[core_start..core_end], marker) {
                formatted.extend_from_slice(&characters[core_start..core_end]);
            } else {
                formatted.extend_from_slice(marker);
                formatted.extend_from_slice(&characters[core_start..core_end]);
                formatted.extend_from_slice(marker);
            }
        }
        formatted.extend_from_slice(&characters[core_end..line_end]);
        if line_end < end {
            formatted.push('\n');
        }
    }
    let changed = formatted.len() != end - start;
    if !changed {
        return None;
    }
    let new_end = start + formatted.len();
    characters.splice(start..end, formatted);
    Some(start..new_end)
}

fn toggle_code_block(
    characters: &mut Vec<char>,
    start: usize,
    end: usize,
) -> Option<std::ops::Range<usize>> {
    let open: [char; 4] = ['`', '`', '`', '\n'];
    let close: [char; 4] = ['\n', '`', '`', '`'];
    if start >= open.len()
        && end + close.len() <= characters.len()
        && characters[start - open.len()..start] == open
        && characters[end..end + close.len()] == close
    {
        characters.drain(end..end + close.len());
        characters.drain(start - open.len()..start);
        return Some(start - open.len()..end - open.len());
    }
    if end - start >= open.len() + close.len()
        && characters[start..start + open.len()] == open
        && characters[end - close.len()..end] == close
    {
        let inner_len = end - start - open.len() - close.len();
        characters.drain(end - close.len()..end);
        characters.drain(start..start + open.len());
        return Some(start..start + inner_len);
    }
    let mut formatted = Vec::with_capacity(end - start + open.len() + close.len());
    formatted.extend_from_slice(&open);
    formatted.extend_from_slice(&characters[start..end]);
    formatted.extend_from_slice(&close);
    let inner = start + open.len();
    let inner_end = inner + (end - start);
    characters.splice(start..end, formatted);
    Some(inner..inner_end)
}

fn toggle_line_prefix(
    characters: &mut Vec<char>,
    start: usize,
    end: usize,
    prefix: &[char],
) -> Option<std::ops::Range<usize>> {
    if prefix.is_empty() || start >= end {
        return None;
    }
    let mut line_starts = vec![0];
    for (index, &character) in characters.iter().enumerate() {
        if character == '\n' {
            line_starts.push(index + 1);
        }
    }
    let first = line_starts
        .iter()
        .rev()
        .find(|&&line| line <= start)
        .copied()?;
    let last = line_starts
        .iter()
        .rev()
        .find(|&&line| line < end)
        .copied()?;
    let mut lines = Vec::new();
    let mut last_line_end = first;
    let mut all_prefixed = true;
    for &line_start in line_starts
        .iter()
        .filter(|&&line| line >= first && line <= last)
    {
        let line_end = characters[line_start..]
            .iter()
            .position(|&character| character == '\n')
            .map_or(characters.len(), |offset| line_start + offset);
        last_line_end = line_end;
        if characters[line_start..line_end]
            .iter()
            .all(|character| character.is_whitespace())
        {
            continue;
        }
        let has_prefix = line_start + prefix.len() <= characters.len()
            && characters[line_start..line_start + prefix.len()] == prefix[..];
        all_prefixed &= has_prefix;
        lines.push((line_start, has_prefix));
    }
    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for (line_start, has_prefix) in lines {
        if all_prefixed {
            edits.push((line_start, prefix.len(), Vec::new()));
        } else if !has_prefix {
            edits.push((line_start, 0, prefix.to_vec()));
        }
    }
    if edits.is_empty() {
        return None;
    }
    for (position, remove, insert) in edits.iter().rev() {
        characters.drain(*position..*position + *remove);
        characters.splice(*position..*position, insert.iter().copied());
    }
    let mut new_start = first as isize;
    let mut new_end = last_line_end as isize;
    for (position, remove, insert) in &edits {
        let delta = insert.len() as isize - *remove as isize;
        if *position <= first {
            new_start += delta;
        }
        if *position <= last_line_end {
            new_end += delta;
        }
    }
    Some(new_start.max(0) as usize..new_end.max(0) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::TestContextExt;

    #[test]
    fn composer_row_keeps_resizable_panel_width_stable_with_scaled_font() {
        let ctx = egui::Context::default();
        let mut style = (*ctx.global_style()).clone();
        for font_id in style.text_styles.values_mut() {
            font_id.size *= 1.5;
        }
        ctx.set_global_style(style);

        let mut draft = String::new();
        let mut widths = Vec::new();
        for i in 0..40 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events: vec![egui::Event::PointerMoved(egui::pos2(
                    100.0 + (i % 2) as f32 * 50.0,
                    300.0,
                ))],
                ..Default::default()
            };
            let mut width = 0.0;
            ctx.run_test_ui(input, |ui| {
                let panel = egui::Panel::right("thread-panel-test")
                    .resizable(true)
                    .default_size(380.0)
                    .min_size(280.0)
                    .show(ui, |ui| {
                        egui::Panel::bottom("thread-composer-test")
                            .default_size(composer_panel_height(ui.ctx()))
                            .show(ui, |ui| {
                                let _ = composer_row(
                                    ui,
                                    &mut draft,
                                    "Reply in thread…",
                                    "Reply",
                                    true,
                                    SendShortcut::CtrlEnter,
                                );
                            });
                    });
                width = panel.response.rect.width();
                egui::CentralPanel::default().show(ui, |_ui| {});
            });
            widths.push(width);
        }

        assert!(
            widths.iter().all(|width| (width - widths[0]).abs() < 1.0),
            "panel width changed between frames: {widths:?}"
        );
    }

    #[test]
    fn the_composer_panel_tracks_the_input_height_and_shrinks_again() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));

        let draw = |ctx: &egui::Context, draft: &mut String| -> (f32, f32) {
            let input = || egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut panel_height = 0.0;
            let mut input_height = 0.0;
            for _ in 0..2 {
                let _ = ctx.run_test_ui(input(), |ui| {
                    let response = egui::Panel::bottom(COMPOSER_PANEL_ID)
                        .default_size(composer_panel_height(ui.ctx()))
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    let mut mention_state = MentionInputState::default();
                                    let outcome = composer_row_with_mentions(
                                        ui,
                                        ComposerRow {
                                            draft,
                                            mention_state: &mut mention_state,
                                            hint: "Write…",
                                            send_label: "Send",
                                            send_enabled: true,
                                            attach_enabled: false,
                                            enabled: true,
                                            show_attach: true,
                                            editor_id: None,
                                            send_shortcut: SendShortcut::CtrlEnter,
                                            users: &[],
                                            loading: false,
                                            error: None,
                                            request_focus: false,
                                            secondary_click: None,
                                            spellcheck_ranges: &[],
                                        },
                                    );
                                    input_height = outcome.input_height;
                                });
                        });
                    panel_height = response.response.rect.height();
                });
            }
            (panel_height, input_height)
        };

        let mut short = "one".to_owned();
        let (default_panel, default_input) = draw(&ctx, &mut short);
        assert!((default_panel - composer_panel_height(&ctx)).abs() < 1.0);

        let mut tall = "line\n".repeat(10);
        let (tall_panel, tall_input) = draw(&ctx, &mut tall);
        assert!(tall_input > default_input);
        assert!(
            (tall_panel - default_panel - (tall_input - default_input)).abs() < 1.0,
            "panel grew {:.1} while the input grew {:.1}",
            tall_panel - default_panel,
            tall_input - default_input
        );

        tall.clear();
        let (cleared_panel, cleared_input) = draw(&ctx, &mut tall);
        assert!((cleared_input - default_input).abs() < 1.0);
        assert!(
            (cleared_panel - default_panel).abs() < 1.0,
            "the panel stayed at {cleared_panel} after the input shrank to {cleared_input}"
        );
    }

    #[test]
    fn channel_and_thread_composers_share_the_same_panel_state() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));
        let mut draft = String::new();

        let draw = |ctx: &egui::Context, hint: &str, draft: &mut String| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut panel_height = 0.0;
            ctx.run_test_ui(input, |ui| {
                let panel = egui::Panel::bottom(COMPOSER_PANEL_ID)
                    .default_size(composer_panel_height(ui.ctx()))
                    .show(ui, |ui| {
                        let _ =
                            composer_row(ui, draft, hint, "Send", true, SendShortcut::CtrlEnter);
                    });
                panel_height = panel.response.rect.height();
            });
            panel_height
        };

        let channel_height = draw(&ctx, "Write…", &mut draft);
        let thread_height = draw(&ctx, "Reply…", &mut draft);

        assert_eq!(channel_height, thread_height);
    }

    #[test]
    fn composer_focus_request_targets_the_rendered_input() {
        let ctx = egui::Context::default();
        let mut draft = String::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut mention_state = MentionInputState::default();
                let _ = composer_row_with_mentions(
                    ui,
                    ComposerRow {
                        draft: &mut draft,
                        mention_state: &mut mention_state,
                        hint: "Write…",
                        send_label: "Send",
                        send_enabled: false,
                        attach_enabled: false,
                        enabled: true,
                        show_attach: true,
                        editor_id: None,
                        send_shortcut: SendShortcut::CtrlEnter,
                        users: &[],
                        loading: false,
                        error: None,
                        request_focus: true,
                        secondary_click: None,
                        spellcheck_ranges: &[],
                    },
                );
            });
        });
        assert!(composer_input_has_focus(&ctx));
    }

    fn enter_event(modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn draw_composer_with_enter(
        ctx: &egui::Context,
        shortcut: SendShortcut,
        modifiers: egui::Modifiers,
        draft: &mut String,
    ) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![enter_event(modifiers)],
            ..Default::default()
        };
        let editor_id = egui::Id::unique(COMPOSER_INPUT_ID);
        let mut sent = false;
        let _ = ctx.run_test_ui(input, |ctx| {
            ctx.memory_mut(|memory| memory.request_focus(editor_id));
            egui::CentralPanel::default().show(ctx, |ui| {
                sent = composer_row(ui, draft, "Write…", "Send", true, shortcut);
            });
        });
        sent
    }

    fn send_shortcut_modifiers(shortcut: SendShortcut) -> egui::Modifiers {
        match shortcut {
            SendShortcut::Enter => egui::Modifiers::NONE,
            SendShortcut::CtrlEnter => egui::Modifiers::COMMAND,
            SendShortcut::ShiftEnter => egui::Modifiers::SHIFT,
        }
    }

    #[test]
    fn each_send_shortcut_sends_without_inserting_a_newline() {
        let ctx = egui::Context::default();
        for (shortcut, modifiers) in [
            (SendShortcut::Enter, egui::Modifiers::NONE),
            (
                SendShortcut::CtrlEnter,
                send_shortcut_modifiers(SendShortcut::CtrlEnter),
            ),
            (SendShortcut::ShiftEnter, egui::Modifiers::SHIFT),
        ] {
            let mut draft = "hello".to_owned();
            assert!(draw_composer_with_enter(
                &ctx, shortcut, modifiers, &mut draft
            ));
            assert_eq!(draft, "hello");
        }
    }

    #[test]
    fn a_disabled_composer_keeps_the_draft_and_ignores_the_send_key() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut draft = "hello".to_owned();
        let mut mention_state = MentionInputState::default();
        let mut sent = false;
        for events in [
            vec![enter_event(egui::Modifiers::NONE)],
            vec![
                egui::Event::Text(" world".to_owned()),
                key_event(egui::Key::Backspace),
            ],
        ] {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    sent |= composer_row_with_mentions(
                        ui,
                        ComposerRow {
                            draft: &mut draft,
                            mention_state: &mut mention_state,
                            hint: "Write…",
                            send_label: "Send",
                            send_enabled: true,
                            attach_enabled: false,
                            enabled: false,
                            show_attach: true,
                            editor_id: None,
                            send_shortcut: SendShortcut::Enter,
                            users: &[],
                            loading: false,
                            error: None,
                            request_focus: true,
                            secondary_click: None,
                            spellcheck_ranges: &[],
                        },
                    )
                    .send;
                });
            });
        }
        assert_eq!(draft, "hello");
        assert!(!sent, "a disabled composer must not send");
    }

    #[test]
    fn other_enter_combinations_insert_a_newline() {
        let ctx = egui::Context::default();
        for (shortcut, modifiers) in [
            (SendShortcut::Enter, egui::Modifiers::SHIFT),
            (SendShortcut::CtrlEnter, egui::Modifiers::NONE),
            (SendShortcut::ShiftEnter, egui::Modifiers::NONE),
        ] {
            let mut draft = "hello".to_owned();
            assert!(!draw_composer_with_enter(
                &ctx, shortcut, modifiers, &mut draft
            ));
            assert!(draft.contains('\n'), "draft was {draft:?}");
        }
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn composer_word_boundaries_treat_cyrillic_as_letters() {
        let text = "тест, мир";
        assert_eq!(previous_word_boundary(text, 9), 6);
        assert_eq!(previous_word_boundary(text, 6), 0);
        assert_eq!(next_word_boundary(text, 0), 4);
        assert_eq!(next_word_boundary(text, 4), 9);
    }

    #[test]
    fn ctrl_backspace_deletes_only_the_previous_cyrillic_word() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let editor_id = egui::Id::unique("message-composer-input");
        let mut draft = "Привет, мир".to_owned();
        let draw = |events: Vec<egui::Event>, draft: &mut String| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run_test_ui(input, |ctx| {
                ctx.memory_mut(|memory| memory.request_focus(editor_id));
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ =
                        composer_row(ui, draft, "Write…", "Send", true, SendShortcut::CtrlEnter);
                });
            });
        };

        draw(Vec::new(), &mut draft);
        let mut state = egui::TextEdit::load_state(&ctx, editor_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(draft.chars().count()),
            )));
        state.store(&ctx, editor_id);
        draw(
            vec![egui::Event::Key {
                key: egui::Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: word_shortcut_pattern(),
            }],
            &mut draft,
        );
        assert_eq!(draft, "Привет, ");
    }

    #[test]
    fn ctrl_arrows_navigate_cyrillic_words_without_deleting_text() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let editor_id = egui::Id::unique("message-composer-input");
        let mut draft = "Привет, мир".to_owned();
        let draw = |events: Vec<egui::Event>, draft: &mut String| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run_test_ui(input, |ctx| {
                ctx.memory_mut(|memory| memory.request_focus(editor_id));
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ =
                        composer_row(ui, draft, "Write…", "Send", true, SendShortcut::CtrlEnter);
                });
            });
        };

        draw(Vec::new(), &mut draft);
        let mut state = egui::TextEdit::load_state(&ctx, editor_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(draft.chars().count()),
            )));
        state.store(&ctx, editor_id);

        draw(
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: word_shortcut_pattern(),
            }],
            &mut draft,
        );
        let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
        let range = state.cursor.char_range().unwrap();
        assert_eq!(range.primary.index.0, 8);

        draw(
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: word_shortcut_pattern(),
            }],
            &mut draft,
        );
        let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
        let range = state.cursor.char_range().unwrap();
        assert_eq!(range.primary.index.0, 11);
        assert_eq!(draft, "Привет, мир");
    }

    #[test]
    fn page_and_arrow_keys_scroll_the_hovered_area() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let run = |events: Vec<egui::Event>, pointer: egui::Pos2| -> f32 {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pointer));
            input.events.extend(events);
            let mut offset = 0.0;
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let area = ui.available_rect_before_wrap();
                    let scrolled = keyboard_scroll_in(ui, area, area.height());
                    let output = egui::ScrollArea::vertical()
                        .id_salt("keyboard-scroll-test")
                        .auto_shrink([false, false])
                        .animated(!scrolled)
                        .show(ui, |ui| {
                            for index in 0..200 {
                                ui.label(format!("line {index}"));
                            }
                        });
                    offset = output.state.clamped_offset().y;
                });
            });
            offset
        };

        assert_eq!(run(Vec::new(), screen.center()), 0.0);

        let after_page_down = run(vec![key_event(egui::Key::PageDown)], screen.center());
        assert!(after_page_down > 0.0, "PageDown did not scroll");

        let after_arrow = run(vec![key_event(egui::Key::ArrowDown)], screen.center());
        assert!(after_arrow > after_page_down, "ArrowDown did not scroll");

        run(vec![key_event(egui::Key::ArrowUp)], screen.center());
        assert_eq!(
            run(vec![key_event(egui::Key::PageUp)], screen.center()),
            0.0,
            "PageUp did not return to the top"
        );
    }

    #[test]
    fn keys_do_not_scroll_an_area_the_pointer_is_not_over() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let run = |events: Vec<egui::Event>| -> f32 {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };

            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(100.0, 300.0)));
            input.events.extend(events);
            let mut offset = 0.0;
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::Panel::left("keyboard-nav-test")
                    .default_size(200.0)
                    .show(ctx, |_ui| {});
                egui::CentralPanel::default().show(ctx, |ui| {
                    let area = ui.available_rect_before_wrap();
                    let scrolled = keyboard_scroll_in(ui, area, area.height());
                    let output = egui::ScrollArea::vertical()
                        .id_salt("keyboard-hidden-test")
                        .auto_shrink([false, false])
                        .animated(!scrolled)
                        .show(ui, |ui| {
                            for index in 0..200 {
                                ui.label(format!("line {index}"));
                            }
                        });
                    offset = output.state.clamped_offset().y;
                });
            });
            offset
        };

        assert_eq!(
            run(vec![key_event(egui::Key::PageDown)]),
            0.0,
            "PageDown scrolled a non-hovered area"
        );
    }

    #[test]
    fn arrows_are_left_to_the_focused_text_editor_but_page_keys_still_scroll() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let editor_id = egui::Id::unique("keyboard-editor-test");
        let mut draft = String::new();
        let mut run = |events: Vec<egui::Event>| -> f32 {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(400.0, 500.0)));
            input.events.extend(events);
            let mut offset = 0.0;
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let editor = ui.add(egui::TextEdit::multiline(&mut draft).id(editor_id));
                    editor.request_focus();
                    let area = ui.available_rect_before_wrap();
                    let scrolled = keyboard_scroll_in(ui, area, area.height());
                    let output = egui::ScrollArea::vertical()
                        .id_salt("keyboard-editor-scroll")
                        .auto_shrink([false, false])
                        .animated(!scrolled)
                        .show(ui, |ui| {
                            for index in 0..200 {
                                ui.label(format!("line {index}"));
                            }
                        });
                    offset = output.state.clamped_offset().y;
                });
            });
            offset
        };

        assert_eq!(
            run(vec![key_event(egui::Key::ArrowDown)]),
            0.0,
            "ArrowDown stole focus from the text editor"
        );
        assert!(
            run(vec![key_event(egui::Key::PageDown)]) > 0.0,
            "PageDown should still scroll while editing"
        );
    }

    #[test]
    fn the_click_that_opens_a_modal_does_not_close_it() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut open = false;
        let button_rect = std::cell::Cell::new(egui::Rect::NOTHING);
        let run = |events: Vec<egui::Event>, open: &mut bool| -> bool {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.extend(events);
            let mut backdrop_clicked = false;
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui.button("open");
                    button_rect.set(response.rect);
                    if response.clicked() {
                        *open = true;
                    }
                });
                if *open {
                    let response =
                        egui::Modal::new(egui::Id::unique("opening-click-test")).show(ctx, |ui| {
                            ui.label("modal");
                        });
                    backdrop_clicked = response.backdrop_response.clicked();
                }
            });
            backdrop_clicked
        };
        let pointer = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };

        run(Vec::new(), &mut open);
        let pos = button_rect.get().center();
        run(vec![egui::Event::PointerMoved(pos)], &mut open);
        run(vec![pointer(pos, true)], &mut open);
        let closed = run(vec![pointer(pos, false)], &mut open);
        assert!(open, "the button click did not open the modal");
        assert!(!closed, "the opening click also closed the modal");
    }

    #[test]
    fn a_modal_blocks_keyboard_scrolling_of_the_screen_behind_it() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let run = |events: Vec<egui::Event>, modal: bool| -> (f32, bool) {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input
                .events
                .push(egui::Event::PointerMoved(screen.center()));
            input.events.extend(events);
            let mut offset = 0.0;
            let mut available = false;
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    available = keyboard_available(ui);
                    let area = ui.available_rect_before_wrap();
                    let scrolled = keyboard_scroll(ui, area.height());
                    let output = egui::ScrollArea::vertical()
                        .id_salt("keyboard-modal-test")
                        .auto_shrink([false, false])
                        .animated(!scrolled)
                        .show(ui, |ui| {
                            for index in 0..200 {
                                ui.label(format!("line {index}"));
                            }
                        });
                    offset = output.state.clamped_offset().y;
                });
                if modal {
                    egui::Modal::new(egui::Id::unique("keyboard-modal-test")).show(ctx, |ui| {
                        ui.label("modal");
                    });
                }
            });
            (offset, available)
        };

        run(Vec::new(), true);
        let (offset, available) = run(vec![key_event(egui::Key::PageDown)], true);
        assert!(!available, "the background layer was not blocked");
        assert_eq!(offset, 0.0, "PageDown scrolled the screen behind a modal");

        run(Vec::new(), false);
        let (offset, available) = run(vec![key_event(egui::Key::PageDown)], false);
        assert!(available, "the background layer stayed blocked");
        assert!(offset > 0.0, "keys did not work after the modal closed");
    }

    #[test]
    fn the_attach_button_uses_the_bundled_paperclip_image() {
        let ctx = egui::Context::default();
        let texture = attach_icon_texture(&ctx).expect("paperclip asset must be available");
        let [width, height] = texture.size();
        assert!(width > 0 && height > 0);
        assert!(
            ctx.data(
                |data| data.get_temp::<egui::TextureHandle>(egui::Id::unique("mmzero-attach-icon"))
            )
            .is_some(),
            "the decoded icon must be cached in the context"
        );
    }

    fn draw_composer_with_click(
        ctx: &egui::Context,
        draft: &mut String,
        click: Option<egui::Pos2>,
    ) -> ComposerOutcome {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut outcome = None;
        ctx.run_test_ui(input, |ctx| {
            ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique(COMPOSER_INPUT_ID)));
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut mention_state = MentionInputState::default();
                outcome = Some(composer_row_with_mentions(
                    ui,
                    ComposerRow {
                        draft: &mut *draft,
                        mention_state: &mut mention_state,
                        hint: "Write…",
                        send_label: "Send",
                        send_enabled: true,
                        attach_enabled: false,
                        enabled: true,
                        show_attach: true,
                        editor_id: None,
                        send_shortcut: SendShortcut::CtrlEnter,
                        users: &[],
                        loading: false,
                        error: None,
                        request_focus: false,
                        secondary_click: click,
                        spellcheck_ranges: &[],
                    },
                ));
            });
        });
        outcome.expect("the composer row draws")
    }

    #[test]
    fn right_click_moves_the_composer_caret_to_the_clicked_spot() {
        let ctx = egui::Context::default();
        let editor_id = egui::Id::unique(COMPOSER_INPUT_ID);
        let mut draft = "hello".to_owned();
        let first = draw_composer_with_click(&ctx, &mut draft, None);
        set_text_selection(&ctx, editor_id, 5..5);

        let click = first.editor_rect.left_top() + egui::vec2(2.0, 2.0);
        let outcome = draw_composer_with_click(&ctx, &mut draft, Some(click));

        assert_eq!(outcome.secondary_click, Some(click));
        let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
        let range = state.cursor.char_range().unwrap();
        assert_eq!(range.primary.index.0, 0);
    }

    #[test]
    fn right_click_inside_a_selection_keeps_it() {
        let ctx = egui::Context::default();
        let editor_id = egui::Id::unique(COMPOSER_INPUT_ID);
        let mut draft = "hello".to_owned();
        let first = draw_composer_with_click(&ctx, &mut draft, None);
        set_text_selection(&ctx, editor_id, 0..5);

        let click = first.editor_rect.center();
        draw_composer_with_click(&ctx, &mut draft, Some(click));

        let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
        let [start, end] = state.cursor.char_range().unwrap().sorted_cursors();
        assert!(start.index.0 < end.index.0, "the selection was cleared");
    }

    fn formatted(
        text: &str,
        range: std::ops::Range<usize>,
        format: ComposerFormat,
    ) -> Option<(String, std::ops::Range<usize>)> {
        let mut text = text.to_owned();
        let selection = apply_composer_format(&mut text, range, format)?;
        Some((text, selection))
    }

    #[test]
    fn inline_formats_wrap_and_unwrap_the_selection() {
        for (format, wrapped) in [
            (ComposerFormat::Bold, "**world**"),
            (ComposerFormat::Italic, "*world*"),
            (ComposerFormat::Strikethrough, "~~world~~"),
        ] {
            let (text, selection) = formatted("hello world", 6..11, format).unwrap();
            assert_eq!(text, format!("hello {wrapped}"));
            let (text, selection) = formatted(&text, selection, format).unwrap();
            assert_eq!(text, "hello world");
            assert_eq!(selection, 6..11);
        }
    }

    #[test]
    fn italic_nests_with_bold_instead_of_removing_it() {
        let (text, selection) = formatted("**world**", 0..9, ComposerFormat::Italic).unwrap();
        assert_eq!(text, "***world***");
        let (text, selection) = formatted(&text, selection, ComposerFormat::Italic).unwrap();
        assert_eq!(text, "**world**");
        assert_eq!(selection, 0..9);

        let (text, selection) = formatted("***world***", 0..11, ComposerFormat::Bold).unwrap();
        assert_eq!(text, "*world*");
        assert_eq!(selection, 0..7);
    }

    #[test]
    fn formatting_inside_existing_markers_nests_instead_of_duplicating() {
        let (text, _) = formatted("**world**", 2..7, ComposerFormat::Italic).unwrap();
        assert_eq!(text, "***world***");

        let (text, _) = formatted("**world**", 2..7, ComposerFormat::Bold).unwrap();
        assert_eq!(text, "world");

        let (text, _) = formatted("***world***", 3..8, ComposerFormat::Italic).unwrap();
        assert_eq!(text, "**world**");
    }

    #[test]
    fn marker_only_selections_never_panic() {
        for (text, range, format) in [
            ("*", 0..1, ComposerFormat::Italic),
            ("**", 0..2, ComposerFormat::Bold),
            ("~~", 0..2, ComposerFormat::Strikethrough),
            ("**", 0..2, ComposerFormat::Italic),
            ("***", 0..3, ComposerFormat::Bold),
        ] {
            let mut value = text.to_owned();
            let result = apply_composer_format(&mut value, range, format);
            assert!(result.is_some() || value == text);
        }
    }

    #[test]
    fn formatting_normalizes_a_mixed_selection() {
        let (text, _) = formatted("**one**\ntwo", 0..11, ComposerFormat::Bold).unwrap();
        assert_eq!(text, "**one**\n**two**");

        let (text, _) = formatted("### one\ntwo", 0..11, ComposerFormat::Heading).unwrap();
        assert_eq!(text, "### one\n### two");
    }

    #[test]
    fn inline_formats_wrap_each_non_empty_line_and_keep_outer_spaces() {
        let text = "one\n  two three  \n\nfour";
        let count = text.chars().count();
        let (wrapped, selection) =
            formatted(text, 0..count, ComposerFormat::Strikethrough).unwrap();
        assert_eq!(wrapped, "~~one~~\n  ~~two three~~  \n\n~~four~~");
        let (unwrapped, _) = formatted(&wrapped, selection, ComposerFormat::Strikethrough).unwrap();
        assert_eq!(unwrapped, text);
    }

    #[test]
    fn inline_formats_handle_cyrillic() {
        let (text, selection) = formatted("привет мир", 7..10, ComposerFormat::Bold).unwrap();
        assert_eq!(text, "привет **мир**");
        assert_eq!(text_in_char_range(&text, selection), "**мир**");
    }

    #[test]
    fn heading_prefixes_the_selected_lines_and_toggles_back() {
        let (text, selection) =
            formatted("one\ntwo\nthree", 0..7, ComposerFormat::Heading).unwrap();
        assert_eq!(text, "### one\n### two\nthree");
        let (text, selection) = formatted(&text, selection, ComposerFormat::Heading).unwrap();
        assert_eq!(text, "one\ntwo\nthree");
        assert_eq!(selection, 0..7);
    }

    #[test]
    fn quote_prefixes_the_selected_lines_and_toggles_back() {
        let (text, selection) = formatted("one\ntwo\nthree", 0..7, ComposerFormat::Quote).unwrap();
        assert_eq!(text, "> one\n> two\nthree");
        let (text, _) = formatted(&text, selection, ComposerFormat::Quote).unwrap();
        assert_eq!(text, "one\ntwo\nthree");
    }

    #[test]
    fn code_uses_inline_markup_for_one_line_and_a_block_for_several() {
        let (text, selection) = formatted("hello", 0..5, ComposerFormat::Code).unwrap();
        assert_eq!(text, "`hello`");
        let (text, _) = formatted(&text, selection, ComposerFormat::Code).unwrap();
        assert_eq!(text, "hello");

        let (text, selection) = formatted("one\ntwo", 0..7, ComposerFormat::Code).unwrap();
        assert_eq!(text, "```\none\ntwo\n```");
        assert_eq!(text_in_char_range(&text, selection.clone()), "one\ntwo");
        let (text, _) = formatted(&text, selection, ComposerFormat::Code).unwrap();
        assert_eq!(text, "one\ntwo");
    }

    #[test]
    fn formatting_ignores_empty_and_whitespace_only_selections() {
        for format in [
            ComposerFormat::Bold,
            ComposerFormat::Italic,
            ComposerFormat::Strikethrough,
            ComposerFormat::Heading,
            ComposerFormat::Code,
            ComposerFormat::Quote,
        ] {
            let mut text = "hello".to_owned();
            assert!(apply_composer_format(&mut text, 2..2, format).is_none());
            assert_eq!(text, "hello");

            let mut spaces = "hello   ".to_owned();
            assert!(apply_composer_format(&mut spaces, 5..8, format).is_none());
            assert_eq!(spaces, "hello   ");
        }
    }

    #[test]
    fn formatting_is_available_only_for_a_non_empty_selection() {
        let text = "hello   world";
        assert!(!selection_has_formattable_text(text, None));
        assert!(!selection_has_formattable_text(text, Some(2..2)));
        assert!(!selection_has_formattable_text(text, Some(5..8)));
        assert!(selection_has_formattable_text(text, Some(8..13)));
        assert!(selection_has_formattable_text(text, Some(0..8)));
    }

    #[test]
    fn deleting_a_char_range_handles_unicode() {
        let mut text = "é@фи".to_owned();
        assert_eq!(delete_char_range(&mut text, 1..3), 1);
        assert_eq!(text, "éи");
    }

    #[test]
    fn spellcheck_ranges_paint_red_wavy_underlines() {
        let ctx = egui::Context::default();
        let mut draft = "heloo wrld".to_owned();
        let mut mention_state = MentionInputState::default();
        let range = 0..5;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = composer_row_with_mentions(
                    ui,
                    ComposerRow {
                        draft: &mut draft,
                        mention_state: &mut mention_state,
                        hint: "Write…",
                        send_label: "Send",
                        send_enabled: true,
                        attach_enabled: false,
                        enabled: true,
                        show_attach: true,
                        editor_id: None,
                        send_shortcut: SendShortcut::CtrlEnter,
                        users: &[],
                        loading: false,
                        error: None,
                        request_focus: false,
                        secondary_click: None,
                        spellcheck_ranges: std::slice::from_ref(&range),
                    },
                );
            });
        });
        let color = ctx.global_style().visuals.error_fg_color;
        fn contains_underline(shape: &egui::Shape, color: egui::Color32) -> bool {
            match shape {
                egui::Shape::Path(path) => {
                    path.points.len() >= 3
                        && path.stroke.color == egui::epaint::ColorMode::Solid(color)
                        && path
                            .points
                            .windows(2)
                            .any(|pair| (pair[0].y - pair[1].y).abs() > 0.5)
                }
                egui::Shape::Vec(shapes) => {
                    shapes.iter().any(|shape| contains_underline(shape, color))
                }
                _ => false,
            }
        }
        assert!(
            output
                .shapes
                .iter()
                .any(|clipped| contains_underline(&clipped.shape, color)),
            "the composer should paint a wavy underline for the flagged range"
        );
        let points = wavy_underline_points(egui::pos2(0.0, 10.0), 12.0, 1.2);
        assert!(points.len() >= 4);
        assert!(points.windows(2).all(|pair| pair[1].x > pair[0].x));
        assert!(points.iter().any(|point| point.y < 10.0));
        assert!(points.iter().any(|point| point.y > 10.0));
    }
}
