use eframe::egui;

/// Height of the multiline draft field inside [`composer_row`].
const COMPOSER_INPUT_HEIGHT: f32 = 54.0;
/// Padding needed by the panel frame and the send button row.
const COMPOSER_PANEL_EXTRA: f32 = 12.0;
/// Height reserved for the realtime status row drawn above [`composer_row`].
const COMPOSER_STATUS_ROW_HEIGHT: f32 = 18.0;
/// Shared egui state ID for channel and thread composers.
pub const COMPOSER_PANEL_ID: &str = "message-composer";
/// Egui state ID of the composer's text field. Only one composer is visible at
/// a time, so the channel and thread composers share it.
pub const COMPOSER_INPUT_ID: &str = "message-composer-input";

fn composer_input_id() -> egui::Id {
    egui::Id::unique(COMPOSER_INPUT_ID)
}

/// Egui state ID of the login password field. Its state is reset after a
/// successful login so the text editor's undo history does not keep copies of
/// the password.
pub const LOGIN_PASSWORD_ID: &str = "login-password";

/// True when the composer text field holds keyboard focus.
pub fn composer_input_has_focus(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| memory.has_focus(composer_input_id()))
}

/// Removes and returns the first image paste (Ctrl+V with an image on the
/// clipboard) from this frame's input, if any. Text pastes arrive as
/// [`egui::Event::Paste`] and are not returned here.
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
        // Unit tests inspect shape/platform output, but there is no renderer to
        // consume texture uploads. Discard only those deltas before returning.
        output.textures_delta.clear();
        output
    }
}

/// Resets a text editor's undo state (cursor and undoer) so a secret typed
/// into it is not retained in egui's temporary memory.
pub fn clear_text_edit_state(ctx: &egui::Context, id: egui::Id) {
    egui::TextEdit::store_state(ctx, id, egui::widgets::text_edit::TextEditState::default());
}

/// Initial height for a bottom panel that holds [`composer_row`].
///
/// Panels remember their measured height, but the very first frame uses this
/// value. Making it large enough prevents the draft field from being clipped
/// until the next repaint.
pub fn composer_panel_height(ctx: &egui::Context) -> f32 {
    let style = ctx.global_style();
    let text_height =
        ctx.fonts_mut(|fonts| fonts.row_height(&egui::TextStyle::Body.resolve(&style)));
    let button_height = text_height + 2.0 * style.spacing.button_padding.y;
    button_height.max(COMPOSER_INPUT_HEIGHT) + COMPOSER_PANEL_EXTRA + COMPOSER_STATUS_ROW_HEIGHT
}

/// Forget the measured height of the composer panel so it returns to its
/// [`composer_panel_height`] after the draft is cleared.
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

/// The persisted [`egui::containers::panel::PanelState`] id of the composer
/// panel. It must match the id `egui::Panel::bottom(COMPOSER_PANEL_ID)` stores
/// under: the root Ui scope id salted with the panel's `&str` source (not with
/// a pre-hashed [`egui::Id`], which would salt a different value).
fn composer_panel_id(ctx: &egui::Context) -> egui::Id {
    ctx.viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new(COMPOSER_PANEL_ID))
}

/// True when keyboard shortcuts on this layer are not blocked by a modal.
///
/// egui blocks pointer input behind a [`egui::Modal`], but key presses are
/// shared global state: a background panel that calls `consume_key` would
/// still react to arrows or Enter through the backdrop. Widgets on the modal
/// layer itself (and layers above it) stay interactive.
pub fn keyboard_available(ui: &egui::Ui) -> bool {
    ui.ctx()
        .memory(|memory| memory.is_above_modal_layer(ui.layer_id()))
}

/// Consumes arrow/PageUp/PageDown presses and queues a scroll delta for the
/// next [`egui::ScrollArea`] shown after this call.
///
/// Returns `true` when keys were handled, so the caller can disable smooth
/// scrolling for this frame and apply the step immediately.
pub fn keyboard_scroll(ui: &egui::Ui, page_height: f32) -> bool {
    if !keyboard_available(ui) {
        return false;
    }
    let line = ui.text_style_height(&egui::TextStyle::Body) * 3.0;
    let page = (page_height * 0.85).max(line);
    let typing = ui.ctx().egui_wants_keyboard_input();
    let mut delta = 0.0;
    ui.ctx().input_mut(|input| {
        // Arrow keys belong to the focused text field while the user edits.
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

/// Like [`keyboard_scroll`], but only when the pointer is over `area`.
pub fn keyboard_scroll_in(ui: &egui::Ui, area: egui::Rect, page_height: f32) -> bool {
    if !ui.rect_contains_pointer(area) {
        return false;
    }
    keyboard_scroll(ui, page_height)
}

/// Message composer with the send button pinned to the right and the text
/// field filling the remaining width.
///
/// Measuring the field from the button's real width (instead of subtracting a
/// hard-coded button width from `available_width`) keeps a resizable panel from
/// growing a little on every repaint when the UI font is scaled up.
#[cfg(test)]
pub fn composer_row(
    ui: &mut egui::Ui,
    draft: &mut String,
    hint: &str,
    send_label: &str,
    send_enabled: bool,
    ctrl_enter: bool,
) -> bool {
    composer_row_with_attach(ui, draft, hint, send_label, send_enabled, false, ctrl_enter).0
}

/// Composer row with a file-picker button immediately beside the send button.
#[cfg(test)]
pub fn composer_row_with_attach(
    ui: &mut egui::Ui,
    draft: &mut String,
    hint: &str,
    send_label: &str,
    send_enabled: bool,
    attach_enabled: bool,
    ctrl_enter: bool,
) -> (bool, bool) {
    composer_row_with_mentions(
        ui,
        draft,
        hint,
        send_label,
        send_enabled,
        attach_enabled,
        ctrl_enter,
        &[],
        false,
        None,
        &mut MentionInputState::default(),
        false,
    )
    .0
}

#[derive(Default)]
pub struct MentionInputState {
    selected: usize,
    dismissed: Option<String>,
}

/// Returns whether the composer requested mention data, plus the ordinary
/// send/attach result. Data loading remains owned by the application layer.
#[allow(clippy::too_many_arguments)] // The options are the composer controls and mention data/state.
pub fn composer_row_with_mentions(
    ui: &mut egui::Ui,
    draft: &mut String,
    hint: &str,
    send_label: &str,
    send_enabled: bool,
    attach_enabled: bool,
    ctrl_enter: bool,
    users: &[crate::mattermost::MentionUser],
    loading: bool,
    error: Option<&str>,
    mention_state: &mut MentionInputState,
    request_focus: bool,
) -> ((bool, bool), bool) {
    let mut send_pressed = false;
    let mut attach_pressed = false;
    let mut mention_active = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let send = ui.add_enabled(send_enabled, egui::Button::new(send_label));
        attach_pressed = ui
            .add_enabled(attach_enabled, egui::Button::new("+"))
            .on_hover_text("Attach files")
            .clicked();
        let editor_id = composer_input_id();
        handle_composer_word_shortcuts(ui.ctx(), editor_id, draft);
        let focused =
            ui.ctx().memory(|memory| memory.has_focus(editor_id)) && keyboard_available(ui);
        // The query is read twice per frame. This first read (before the editor
        // is laid out) uses the previous frame's cursor so Arrow/Enter can be
        // intercepted here, before the TextEdit below consumes them. The popup
        // re-reads the query after the editor to draw against the fresh cursor.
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
                let enter = !matching.is_empty()
                    && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                let escape = input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                (up, down, enter, escape)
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
        let response = ui.add_sized(
            [ui.available_width(), COMPOSER_INPUT_HEIGHT],
            egui::TextEdit::multiline(draft)
                .id(editor_id)
                .desired_rows(2)
                .hint_text(hint),
        );
        if request_focus {
            response.request_focus();
        }
        if let Some(active) = mention_query(ui.ctx(), editor_id, draft)
            .filter(|_| response.has_focus() && keyboard_available(ui))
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
        send_pressed = send.clicked() || (response.has_focus() && ctrl_enter && send_enabled);
    });
    ((send_pressed, attach_pressed), mention_active)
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

/// egui 0.31 treats only ASCII letters and digits as word characters. Handle
/// word shortcuts for the message editors here so Unicode letters (including
/// Cyrillic) have the same behavior as ASCII text.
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
            if !modifiers.ctrl {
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
    let char_count = text.chars().count();
    let mut range = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(char_count)));

    for shortcut in shortcuts {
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

/// Move to the start of the previous word, skipping separators before it.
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

/// Move to the end of this word, or (when on a separator) the next word.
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
                                    false,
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
    fn clearing_a_multiline_composer_resets_its_panel_height() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));
        let mut draft = "line\n".repeat(10);

        let draw = |ctx: &egui::Context, draft: &mut String| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut panel_height = 0.0;
            let _ = ctx.run_test_ui(input, |ui| {
                // Uses the same `&str` source as the production composer, so the
                // reset below targets the exact id egui persists under.
                let response = egui::Panel::bottom(COMPOSER_PANEL_ID)
                    .default_size(composer_panel_height(ui.ctx()))
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                let _ = composer_row(ui, draft, "Write…", "Send", true, false);
                            });
                    });
                panel_height = response.response.rect.height();
            });
            panel_height
        };

        let expanded_height = draw(&ctx, &mut draft);
        draft.clear();
        let stale_height = draw(&ctx, &mut draft);
        assert!(expanded_height > composer_panel_height(&ctx));
        assert!(stale_height > composer_panel_height(&ctx));

        reset_composer_panel_height(&ctx);
        let reset_height = draw(&ctx, &mut draft);
        assert!(
            (reset_height - composer_panel_height(&ctx)).abs() < 1.0,
            "panel did not return to its default height: expanded={expanded_height}, stale={stale_height}, reset={reset_height}, default={}",
            composer_panel_height(&ctx)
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
                        let _ = composer_row(ui, draft, hint, "Send", true, false);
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
                let _ = composer_row_with_mentions(
                    ui,
                    &mut draft,
                    "Write…",
                    "Send",
                    false,
                    false,
                    false,
                    &[],
                    false,
                    None,
                    &mut MentionInputState::default(),
                    true,
                );
            });
        });
        assert!(composer_input_has_focus(&ctx));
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
                    let _ = composer_row(ui, draft, "Write…", "Send", true, false);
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
                modifiers: egui::Modifiers::CTRL,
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
                    let _ = composer_row(ui, draft, "Write…", "Send", true, false);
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
        // Ctrl+Left moves from the end of "мир" to its start.
        draw(
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
            &mut draft,
        );
        let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
        let range = state.cursor.char_range().unwrap();
        assert_eq!(range.primary.index.0, 8);

        // Ctrl+Right returns to the end of the next word.
        draw(
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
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
            // Pointer stays over the navigation panel on the left.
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

    /// The image viewer is opened by the same click that the backdrop sees.
    /// egui must not count that release as a backdrop click, otherwise every
    /// image would close immediately after opening.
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

    /// The image viewer is an [`egui::Modal`]. Its backdrop blocks the mouse,
    /// but key presses are global: without an explicit check the history
    /// behind the viewer would still scroll, and the conversation list would
    /// still react to Enter and to the search shortcut.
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

        // The modal layer is published at the end of the pass, so the first
        // frame only opens it; the key arrives on the next one.
        run(Vec::new(), true);
        let (offset, available) = run(vec![key_event(egui::Key::PageDown)], true);
        assert!(!available, "the background layer was not blocked");
        assert_eq!(offset, 0.0, "PageDown scrolled the screen behind a modal");

        // One frame without the modal lets egui clear the published layer.
        run(Vec::new(), false);
        let (offset, available) = run(vec![key_event(egui::Key::PageDown)], false);
        assert!(available, "the background layer stayed blocked");
        assert!(offset > 0.0, "keys did not work after the modal closed");
    }
}
