//! Conversation list: rows, filters, keyboard cursor and panel geometry.
//!
//! The panel width math lives here too, because every panel bound must be
//! derived from the window width to avoid the "dark stripe" between the panel
//! and the chat area when the window is narrow.

use eframe::egui;

use crate::display;
use crate::mattermost::{ChannelUnread, UserThread};
use crate::preview;
use crate::settings::{
    DEFAULT_FONT_SIZE, DEFAULT_NAV_WIDTH_PERCENT, MAX_PANEL_PERCENT, MIN_PANEL_PERCENT,
};
use crate::state::Action;
use crate::ui;

use super::App;

/// Bounds for the navigation panel width. The minimum is deliberately small so
/// it never exceeds a narrow window (see [`navigation_panel_width`]).
const MIN_NAV_WIDTH: f32 = 120.0;
const MAX_NAV_WIDTH: f32 = 220.0;
/// Conversation list row metrics: avatar size, avatar corner radius, avatar
/// font size and vertical padding inside the row.
const ROW_AVATAR_SIZE: f32 = 32.0;
const ROW_AVATAR_RADIUS: u8 = 16;
const ROW_AVATAR_FONT_SIZE: f32 = 13.0;
const ROW_VERTICAL_PADDING: i8 = 3;

/// Conversation titles are the primary label of a row, but the dark theme paints
/// normal text with a fairly dim grey (gray 140). Lift the title a little so it
/// reads above the preview and timestamp, while unread titles stay white.
const DARK_TITLE_COLOR: egui::Color32 = egui::Color32::from_gray(200);

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(super) enum NavigationFilter {
    #[default]
    All,
    Channels,
    Direct,
    Threads,
}

#[derive(Clone)]
struct ConversationRow {
    id: String,
    title: String,
    avatar: String,
    subtitle: ConversationSubtitle,
    timestamp: i64,
    badge: Option<String>,
    selected: bool,
    target: ConversationTarget,
}

/// The second line of a conversation row: the author of the last message and
/// the message itself. Keeping it structured lets the author be painted in its
/// own colour without parsing a formatted string back apart.
#[derive(Clone, Default)]
struct ConversationSubtitle {
    author: String,
    text: String,
}

impl ConversationSubtitle {
    fn is_empty(&self) -> bool {
        self.author.is_empty() && self.text.is_empty()
    }

    /// Plain text, so the search filter keeps matching previews and authors.
    fn plain(&self) -> String {
        match (self.author.is_empty(), self.text.is_empty()) {
            (true, _) => self.text.clone(),
            (false, true) => self.author.clone(),
            (false, false) => format!("{}: {}", self.author, self.text),
        }
    }

    /// One truncated label whose author is highlighted. The surrounding text
    /// stays weak like every other piece of secondary information.
    fn layout_job(&self, style: &egui::Style, visuals: &egui::Visuals) -> egui::text::LayoutJob {
        let font_id = egui::TextStyle::Body.resolve(style);
        let weak = visuals.weak_text_color();
        let mut job = egui::text::LayoutJob::default();
        append_section(&mut job, &self.author, visuals.hyperlink_color, &font_id);
        if !self.author.is_empty() && !self.text.is_empty() {
            append_section(&mut job, ": ", weak, &font_id);
        }
        append_section(&mut job, &self.text, weak, &font_id);
        job
    }
}

fn append_section(
    job: &mut egui::text::LayoutJob,
    text: &str,
    color: egui::Color32,
    font_id: &egui::FontId,
) {
    if text.is_empty() {
        return;
    }
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: font_id.clone(),
            color,
            ..Default::default()
        },
    );
}

/// Row title: unread rows stay white and strong, read rows are lifted in the
/// dark theme where the default text colour is too dim for a primary label.
fn conversation_title(title: &str, unread: bool, visuals: &egui::Visuals) -> egui::RichText {
    let text = if unread {
        egui::RichText::new(title).strong()
    } else {
        egui::RichText::new(title)
    };
    if visuals.dark_mode && !unread {
        text.color(DARK_TITLE_COLOR)
    } else {
        text
    }
}

#[derive(Clone)]
enum ConversationTarget {
    Channel { direct: bool },
    Thread(Box<UserThread>),
}

/// One frame of keyboard navigation over the conversation list.
#[derive(Debug, Default)]
struct ListKeys {
    /// Index of the row to open because Enter was pressed on the cursor row.
    open: Option<usize>,
    /// True when the cursor moved this frame, so the row must be scrolled into view.
    moved: bool,
}

/// Stable id of the conversation list area. It doubles as the keyboard focus
/// target, so it must not change between frames.
fn conversation_list_id() -> egui::Id {
    egui::Id::unique("conversation-list-area")
}

/// Persisted [`egui::containers::panel::PanelState`] id of the navigation panel.
///
/// egui 0.37 salts the root [`egui::Ui`] id with the panel's `&str` source;
/// a pre-hashed [`egui::Id`] would produce a different key and silently miss
/// the panel's state and resize handle. The composer uses the same calculation
/// in `ui::composer_panel_id`.
fn navigation_panel_id(ctx: &egui::Context) -> egui::Id {
    ctx.viewport_id()
        .root_ui_id()
        .with_salt(egui::IdSalt::new("navigation"))
}

/// True when a text input (search, draft, thread reply) holds keyboard focus.
///
/// The conversation list is focusable as well, but it must not count as text
/// input: arrows have to move the list cursor and shortcuts such as `Ctrl+F`,
/// `/` and `Esc` have to keep working while the list is focused.
pub(super) fn text_input_has_focus(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| {
        memory
            .focused()
            .is_some_and(|id| id != conversation_list_id())
    })
}

impl App {
    pub(super) fn show_navigation(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut rows = self.conversation_rows();
        let mut team_to_load = None;
        let mut channel_to_load = None;
        let mut thread_to_open = None;
        let mut load_more_threads = false;
        let window_width = ctx.content_rect().width();
        self.rescale_panels_on_window_resize(&ctx, window_width);
        let panel_width = navigation_panel_width(window_width, self.settings.nav_width_percent);
        let default_width = panel_width.default;
        let selected_team = self.state.selected_team.clone();
        let teams = self.state.teams.clone();
        let filter = self.navigation_filter;

        let panel = egui::Panel::left("navigation")
            .resizable(true)
            .default_size(default_width)
            .min_size(panel_width.minimum)
            .max_size(panel_width.maximum)
            .show(ui, |ui| {
                // Long channel and team names must be cut off instead of
                // widening the panel frame beyond its allocated rectangle.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);

                if teams.len() > 1 {
                    let selected_label = selected_team
                        .as_deref()
                        .and_then(|id| teams.iter().find(|team| team.id == id))
                        .map(display::team_label)
                        .unwrap_or("Select a team");
                    egui::ComboBox::from_id_salt("team-picker")
                        .selected_text(selected_label)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for team in &teams {
                                let selected = selected_team.as_deref() == Some(team.id.as_str());
                                if ui
                                    .selectable_label(selected, display::team_label(team))
                                    .clicked()
                                    && !selected
                                {
                                    team_to_load = Some(team.id.clone());
                                }
                            }
                        });
                } else if let Some(team) = teams.first() {
                    ui.label(egui::RichText::new(display::team_label(team)).weak());
                }

                ui.add_space(6.0);
                if self.profile_card.is_none()
                    && ui::keyboard_available(ui)
                    && search_shortcut_pressed(ui.ctx())
                {
                    self.focus_search = true;
                    // The message menu is not an egui popup, so close it here.
                    self.thread_menu = None;
                    self.profile_card = None;
                }
                let search_response = ui.add(
                    egui::TextEdit::singleline(&mut self.navigation_search)
                        .id(egui::Id::unique("conversation-search"))
                        .hint_text("Search conversations")
                        .desired_width(f32::INFINITY),
                );
                if search_response.changed() {
                    self.highlighted_conversation = None;
                }
                if self.focus_search {
                    self.focus_search = false;
                    search_response.request_focus();
                }
                ui.add_space(5.0);
                let (channels_unread, direct_unread, threads_unread) = self.state.unread_counts();
                ui.horizontal_wrapped(|ui| {
                    for (label, candidate, count) in [
                        (
                            "All",
                            NavigationFilter::All,
                            channels_unread + direct_unread,
                        ),
                        ("Channels", NavigationFilter::Channels, channels_unread),
                        ("Direct", NavigationFilter::Direct, direct_unread),
                        ("Threads", NavigationFilter::Threads, threads_unread),
                    ] {
                        let selected = filter == candidate;
                        let text = if count > 0 {
                            format!("{label} ({count})")
                        } else {
                            label.to_owned()
                        };
                        if ui
                            .selectable_label(selected, egui::RichText::new(text))
                            .clicked()
                        {
                            self.navigation_filter = candidate;
                            self.highlighted_conversation = None;
                        }
                    }
                });
                ui.separator();

                rows.retain(|row| navigation_filter_matches(&row.target, filter));
                let needle = self.navigation_search.trim().to_lowercase();
                if !needle.is_empty() {
                    rows.retain(|row| {
                        row.title.to_lowercase().contains(&needle)
                            || row.subtitle.plain().to_lowercase().contains(&needle)
                    });
                }

                let area = ui.available_rect_before_wrap();
                // Clicking the empty space of the list gives it keyboard focus,
                // so the arrow keys keep driving the list after the pointer has
                // moved away. Rows win over this area because they are created later.
                let list_area = ui.interact(area, conversation_list_id(), egui::Sense::click());
                if list_area.clicked() {
                    list_area.request_focus();
                }
                let list_focused = ui
                    .ctx()
                    .memory(|memory| memory.has_focus(conversation_list_id()));
                let profile_card_open = self.profile_card.is_some();
                let list_keys_active = !profile_card_open
                    && ui::keyboard_available(ui)
                    && (list_focused
                        || (ui.rect_contains_pointer(area) && !text_input_has_focus(ui.ctx())));
                let keys = self.navigate_conversations(ui, &rows, list_keys_active);
                let key_scrolled =
                    !profile_card_open && ui::keyboard_scroll_in(ui, area, area.height());
                let mut clicked_row = None;
                egui::ScrollArea::vertical()
                    .id_salt(("conversation-list", filter))
                    .auto_shrink([false, false])
                    .animated(!key_scrolled)
                    .show(ui, |ui| {
                        if rows.is_empty() {
                            ui.add_space(16.0);
                            ui.centered_and_justified(|ui| {
                                ui.label(navigation_empty_label(
                                    filter,
                                    self.state.threads.threads_loaded,
                                    self.state.busy,
                                    !self.navigation_search.trim().is_empty(),
                                ));
                            });
                        }
                        for (index, row) in rows.iter().enumerate() {
                            let cursor = self
                                .highlighted_conversation
                                .as_deref()
                                .is_some_and(|id| id == row.id);
                            let response = conversation_button(ui, row, cursor);
                            if cursor && keys.moved {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() && !row.selected {
                                clicked_row = Some(index);
                            }
                        }
                        let row_to_open = clicked_row.or(keys.open);
                        if let Some(index) = row_to_open.filter(|index| !rows[*index].selected) {
                            let row = &rows[index];
                            self.highlighted_conversation = Some(row.id.clone());
                            match &row.target {
                                ConversationTarget::Channel { .. } => {
                                    channel_to_load = Some(row.id.clone());
                                }
                                ConversationTarget::Thread(thread) => {
                                    thread_to_open = Some((**thread).clone());
                                }
                            }
                        }
                        if filter == NavigationFilter::Threads
                            && self.state.threads.threads_has_more
                        {
                            ui.add_space(4.0);
                            if ui.button("Show more threads").clicked() {
                                load_more_threads = true;
                            }
                        }
                    });
            });
        let resizing = ctx
            .read_response(navigation_panel_id(&ctx).with("__resize"))
            .is_some_and(|response| response.dragged());
        self.record_navigation_width(panel.response.rect.width(), window_width, resizing);

        if let Some(team_id) = team_to_load {
            self.handle_action(Action::LoadChannels(team_id));
        }
        if load_more_threads {
            self.handle_action(Action::LoadMoreThreads);
        }
        if let Some(channel_id) = channel_to_load {
            self.profile_card = None;
            self.focus_composer = true;
            self.handle_action(Action::LoadPosts(channel_id));
        }
        if let Some(thread) = thread_to_open {
            self.profile_card = None;
            self.focus_composer = true;
            self.open_thread(thread);
        }
    }

    /// Moves the list cursor with ↑/↓ inside the conversation list and reports
    /// the cursor row when Enter is pressed. Keys are `consume_key`-ed so they
    /// are not picked up by the scroll handling. The cursor is a separate piece
    /// of state from the open conversation: moving it does not open anything, so
    /// the caller keeps deciding what to do with a click or with Enter.
    fn navigate_conversations(
        &mut self,
        ui: &egui::Ui,
        rows: &[ConversationRow],
        active: bool,
    ) -> ListKeys {
        let mut keys = ListKeys::default();
        if !active {
            return keys;
        }
        ui.ctx().input_mut(|input| {
            let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            if up || down {
                keys.moved = true;
                self.highlighted_conversation = next_selection_index(
                    cursor_index(&self.highlighted_conversation, rows),
                    rows.len(),
                    up,
                )
                .map(|index| rows[index].id.clone());
            }
            // Enter is only taken while a cursor row exists, so it stays
            // available to the rest of the UI otherwise.
            let cursor = cursor_index(&self.highlighted_conversation, rows);
            if cursor.is_some() && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                keys.open = cursor;
            }
        });
        keys
    }

    fn conversation_rows(&self) -> Vec<ConversationRow> {
        let mut rows = self
            .state
            .channels
            .iter()
            .map(|channel| (channel, false))
            .chain(
                self.state
                    .direct_channels
                    .iter()
                    .map(|channel| (channel, true)),
            )
            .map(|(channel, direct)| {
                let title = self.state.channel_label(&channel.id).to_owned();
                let preview = self.previews.get(&channel.id);
                let subtitle = preview
                    .map(|preview| {
                        let author =
                            if preview.user_id == self.state.current_user_id().unwrap_or("") {
                                "You".to_owned()
                            } else {
                                preview.username.clone()
                            };
                        ConversationSubtitle {
                            author,
                            text: message_preview(&preview.message),
                        }
                    })
                    .filter(|subtitle| !subtitle.is_empty())
                    .unwrap_or_else(|| ConversationSubtitle {
                        text: match channel.channel_type.as_str() {
                            "D" => "Direct message".to_owned(),
                            "G" => "Group chat".to_owned(),
                            _ => "Channel".to_owned(),
                        },
                        ..ConversationSubtitle::default()
                    });
                ConversationRow {
                    id: channel.id.clone(),
                    avatar: avatar_text(&title),
                    title,
                    subtitle,
                    // "All" follows the server's last_post_at exactly;
                    // channel and DM tabs follow Mattermost's recent-activity
                    // comparison with locally loaded posts.
                    timestamp: if self.navigation_filter == NavigationFilter::All {
                        channel.sort_timestamp()
                    } else {
                        channel.recent_activity_timestamp()
                    },
                    badge: self.state.unread_for(&channel.id).and_then(unread_badge),
                    selected: self.state.thread.selected_thread.is_none()
                        && self.state.selected_channel.as_deref() == Some(channel.id.as_str()),
                    target: ConversationTarget::Channel { direct },
                }
            })
            .collect::<Vec<_>>();

        rows.extend(self.state.threads.threads.iter().cloned().map(|thread| {
            let channel = self.state.channel_label(&thread.post.channel_id);
            // The row title starts with the preview of the thread's first
            // message; without one (an empty post) fall back to the channel.
            let prompt = message_preview(preview::summary(&thread.post));
            let title = if prompt.is_empty() {
                if channel.is_empty() {
                    "Untitled".to_owned()
                } else {
                    channel.to_owned()
                }
            } else {
                prompt
            };
            let subtitle = ConversationSubtitle {
                author: thread.post.username.to_string(),
                text: String::new(),
            };
            ConversationRow {
                id: thread.id.clone(),
                avatar: avatar_text(&thread.post.username),
                title,
                subtitle,
                timestamp: thread.last_reply_at.max(thread.post.create_at),
                badge: thread_badge(&thread),
                selected: self.state.thread.selected_thread.as_deref() == Some(thread.id.as_str()),
                target: ConversationTarget::Thread(Box::new(thread)),
            }
        }));
        rows.sort_by_key(|row| std::cmp::Reverse(row.timestamp));
        rows
    }

    fn record_navigation_width(&mut self, width: f32, window_width: f32, user_resized: bool) {
        self.settings.nav_width_percent = navigation_percent_after_drag(
            self.settings.nav_width_percent,
            width,
            window_width,
            user_resized,
        );
    }

    /// Keeps the panel widths proportional when the window is resized during
    /// the session. Dropping egui's stored panel state makes `default_width`
    /// (derived from the saved percentage) apply again.
    fn rescale_panels_on_window_resize(&mut self, ctx: &egui::Context, window_width: f32) {
        if !window_width.is_finite() || window_width <= 0.0 {
            return;
        }
        if self.last_window_width > 0.0 && (window_width - self.last_window_width).abs() > 0.5 {
            let id = navigation_panel_id(ctx);
            ctx.data_mut(|data| {
                data.remove::<egui::containers::panel::PanelState>(id);
            });
        }
        self.last_window_width = window_width;
    }
}

fn conversation_button(ui: &mut egui::Ui, row: &ConversationRow, cursor: bool) -> egui::Response {
    let body_size = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|font_id| font_id.size)
        .unwrap_or(DEFAULT_FONT_SIZE);
    let line_height = ui.text_style_height(&egui::TextStyle::Body);
    let avatar_size = ROW_AVATAR_SIZE.max(line_height * 2.0);
    let avatar_scale = avatar_size / ROW_AVATAR_SIZE;
    let avatar_radius = (f32::from(ROW_AVATAR_RADIUS) * avatar_scale)
        .round()
        .min(f32::from(u8::MAX)) as u8;
    let avatar_font_size = ROW_AVATAR_FONT_SIZE * avatar_scale;
    let meta_font_size = body_size * 11.0 / DEFAULT_FONT_SIZE;
    let response = ui.push_id(("conversation-row", &row.id), |ui| {
        // Reserve the row background before the content is added: the content
        // paints on top of it, while the final fill depends on the response that
        // only exists after the row has been laid out. Doing it in one pass keeps
        // hover feedback immediate instead of one frame late.
        let background = ui.painter().add(egui::Shape::Noop);
        let response = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(8, ROW_VERTICAL_PADDING))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let accent = avatar_color(&row.id);
                    egui::Frame::new()
                        .fill(accent)
                        .corner_radius(egui::CornerRadius::same(avatar_radius))
                        .inner_margin(egui::Margin::same(0))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(avatar_size, avatar_size),
                                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(&row.avatar)
                                            .color(egui::Color32::WHITE)
                                            .strong()
                                            .size(avatar_font_size),
                                    );
                                },
                            );
                        });
                    let details_width = ui.available_width().max(0.0);
                    let details_height = avatar_size;
                    ui.allocate_ui_with_layout(
                        egui::vec2(details_width, details_height),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(details_width);
                            ui.allocate_ui_with_layout(
                                egui::vec2(details_width, line_height),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(display::format_timestamp_local(
                                            row.timestamp,
                                        ))
                                        .weak()
                                        .size(meta_font_size),
                                    );
                                    if let Some(badge) = row.badge.as_deref() {
                                        ui.label(
                                            egui::RichText::new(badge)
                                                .strong()
                                                .color(ui.visuals().selection.stroke.color),
                                        );
                                    }
                                    // The right-to-left parent places the meta first;
                                    // lay the title out left-to-right in the remaining
                                    // space so it starts at the left edge like Telegram
                                    // instead of hugging the right side.
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let title = conversation_title(
                                                &row.title,
                                                row.badge.is_some(),
                                                ui.visuals(),
                                            );
                                            ui.add(egui::Label::new(title).truncate());
                                        },
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(details_width, line_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let job = row.subtitle.layout_job(ui.style(), ui.visuals());
                                    ui.add(egui::Label::new(job).truncate());
                                },
                            );
                        },
                    );
                });
            })
            .response
            .interact(egui::Sense::click());
        // The open conversation, the keyboard cursor and a plain hover must look
        // different, so moving the cursor never implies that a conversation is
        // open while the history still shows another one.
        let (fill, stroke) = if row.selected {
            (ui.visuals().selection.bg_fill, egui::Stroke::NONE)
        } else if cursor {
            (
                ui.visuals().selection.bg_fill.gamma_multiply(0.45),
                ui.visuals().selection.stroke,
            )
        } else if response.hovered() {
            (
                ui.visuals().widgets.hovered.weak_bg_fill,
                egui::Stroke::NONE,
            )
        } else {
            (egui::Color32::TRANSPARENT, egui::Stroke::NONE)
        };
        ui.painter().set(
            background,
            egui::epaint::RectShape::new(
                response.rect,
                egui::CornerRadius::same(8),
                fill,
                stroke,
                egui::epaint::StrokeKind::Inside,
            ),
        );
        response
    });
    response.inner
}

fn navigation_filter_matches(target: &ConversationTarget, filter: NavigationFilter) -> bool {
    match filter {
        NavigationFilter::All => matches!(target, ConversationTarget::Channel { .. }),
        NavigationFilter::Channels => {
            matches!(target, ConversationTarget::Channel { direct: false })
        }
        NavigationFilter::Direct => matches!(target, ConversationTarget::Channel { direct: true }),
        NavigationFilter::Threads => matches!(target, ConversationTarget::Thread(_)),
    }
}

/// Position of the cursor row among the currently visible rows, if the
/// highlighted conversation survived filtering.
fn cursor_index(highlighted: &Option<String>, rows: &[ConversationRow]) -> Option<usize> {
    highlighted
        .as_deref()
        .and_then(|id| rows.iter().position(|row| row.id == id))
}

/// Next row index after moving up/down, clamping to the visible list. With no
/// current cursor, ↓ starts at the top of the list and ↑ at its end.
fn next_selection_index(current: Option<usize>, count: usize, up: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match current {
        None if up => Some(count - 1),
        None => Some(0),
        Some(index) => {
            if up {
                Some(index.saturating_sub(1))
            } else {
                Some((index + 1).min(count - 1))
            }
        }
    }
}

/// True when the user asks to focus the conversation search: `Ctrl+F` or `/`
/// pressed while no text field is focused and no popup or menu is open. The
/// keys are consumed so they are not passed on to the rest of the UI.
///
/// The focusable conversation list must not block these shortcuts (see
/// [`text_input_has_focus`]), which is why this checks popups instead of
/// [`egui::Context::egui_wants_keyboard_input`].
fn search_shortcut_pressed(ctx: &egui::Context) -> bool {
    if text_input_has_focus(ctx) || ctx.any_popup_open() {
        return false;
    }
    ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::COMMAND, egui::Key::F) {
            return true;
        }
        input.consume_key(egui::Modifiers::NONE, egui::Key::Slash)
    })
}

/// Message shown when the conversation list is empty: while loading, when a
/// filter has no members, or when a search has no matches. Loading wins over
/// "nothing found", because the rows may still arrive.
fn navigation_empty_label(
    filter: NavigationFilter,
    threads_loaded: bool,
    busy: bool,
    has_search: bool,
) -> &'static str {
    if busy {
        return match filter {
            NavigationFilter::Threads if !threads_loaded => "Loading threads…",
            _ => "Loading…",
        };
    }
    if has_search {
        return "Nothing found";
    }
    match filter {
        NavigationFilter::Threads if !threads_loaded => "Loading threads…",
        NavigationFilter::Threads => "No threads yet",
        NavigationFilter::Direct => "No direct conversations yet",
        NavigationFilter::Channels => "No channels yet",
        NavigationFilter::All => "Nothing here yet",
    }
}

fn avatar_text(value: &str) -> String {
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

fn avatar_color(value: &str) -> egui::Color32 {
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

fn thread_badge(thread: &UserThread) -> Option<String> {
    if !thread.is_unread() {
        return None;
    }
    if thread.unread_mentions > 0 {
        Some(format!("@{}", thread.unread_mentions))
    } else {
        Some("●".to_owned())
    }
}

fn message_preview(message: &str) -> String {
    let first_line = message.lines().next().unwrap_or("").trim();
    let mut preview = first_line.chars().take(160).collect::<String>();
    if first_line.chars().count() > 160 {
        preview.push('…');
    }
    preview
}

fn unread_badge(unread: ChannelUnread) -> Option<String> {
    if !unread.is_unread() {
        return None;
    }
    if unread.mention_count > 0 {
        Some(format!("@{}", unread.mention_count))
    } else {
        Some("●".to_owned())
    }
}

/// Converts a panel width into a percentage of the window width, clamped to a
/// usable range and rounded to one decimal for the settings file.
fn panel_percent(width: f32, window_width: f32) -> Option<f32> {
    if !width.is_finite() || !window_width.is_finite() || window_width <= 0.0 {
        return None;
    }
    let percent = ((width / window_width) * 100.0).clamp(MIN_PANEL_PERCENT, MAX_PANEL_PERCENT);
    Some((percent * 10.0).round() / 10.0)
}

/// The saved panel percentage only tracks an explicit resize by the user.
/// Window resizes change the pixel width of the panel too, but must not
/// rewrite the preference: otherwise a temporarily narrow window would
/// permanently shrink the panel.
fn navigation_percent_after_drag(
    current: f32,
    width: f32,
    window_width: f32,
    user_resized: bool,
) -> f32 {
    if user_resized {
        panel_percent(width, window_width).unwrap_or(current)
    } else {
        current
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct NavigationPanelWidth {
    default: f32,
    minimum: f32,
    maximum: f32,
}

fn navigation_panel_width(window_width: f32, preferred_percent: f32) -> NavigationPanelWidth {
    let window_width = if window_width.is_finite() && window_width > 0.0 {
        window_width
    } else {
        1180.0
    };
    let preferred_percent = if preferred_percent.is_finite() {
        preferred_percent.clamp(MIN_PANEL_PERCENT, MAX_PANEL_PERCENT)
    } else {
        DEFAULT_NAV_WIDTH_PERCENT
    };
    // Every bound must stay within the width actually available to the panel.
    // `egui` lays the panel frame out at `min_width` even when the window is
    // narrower, which pushes the chat area to the right and leaves an unpainted
    // gap between the panel and the messages (seen as a dark stripe).
    let minimum = (window_width * 0.28)
        .clamp(MIN_NAV_WIDTH, MAX_NAV_WIDTH)
        .min(window_width);
    let maximum = (window_width * 0.48).max(minimum).min(window_width);
    let default = (window_width * preferred_percent / 100.0).clamp(minimum, maximum);
    NavigationPanelWidth {
        default,
        minimum,
        maximum,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::TestContextExt;

    #[test]
    fn conversation_filters_keep_channels_directs_and_threads_separate() {
        let channel = ConversationTarget::Channel { direct: false };
        assert!(navigation_filter_matches(&channel, NavigationFilter::All));
        assert!(navigation_filter_matches(
            &channel,
            NavigationFilter::Channels
        ));
        assert!(!navigation_filter_matches(
            &channel,
            NavigationFilter::Direct
        ));
        assert!(!navigation_filter_matches(
            &channel,
            NavigationFilter::Threads
        ));

        let thread = ConversationTarget::Thread(Box::new(crate::mattermost::UserThread {
            id: "thread".to_owned(),
            reply_count: 0,
            last_reply_at: 0,
            last_viewed_at: 0,
            unread_replies: 0,
            unread_mentions: 0,
            post: crate::mattermost::Post {
                id: "post".to_owned().into(),
                user_id: String::new().into(),
                channel_id: "channel".to_owned().into(),
                message: String::new().into(),
                create_at: 0,
                root_id: String::new().into(),
                reply_count: 0,
                file_ids: Vec::new(),
                metadata: Default::default(),
                post_type: String::new(),
                username: String::new().into(),
            },
        }));
        assert!(
            !navigation_filter_matches(&thread, NavigationFilter::All),
            "threads must NOT appear in the \"All\" (All) tab"
        );
        assert!(navigation_filter_matches(
            &thread,
            NavigationFilter::Threads
        ));
        assert!(!navigation_filter_matches(
            &thread,
            NavigationFilter::Channels
        ));
        assert!(!navigation_filter_matches(
            &thread,
            NavigationFilter::Direct
        ));
    }

    #[test]
    fn channel_filter_does_not_hide_direct_message_from_all_list() {
        let direct_channel = ConversationTarget::Channel { direct: true };
        assert!(navigation_filter_matches(
            &direct_channel,
            NavigationFilter::All
        ));
        assert!(navigation_filter_matches(
            &direct_channel,
            NavigationFilter::Direct
        ));
        assert!(!navigation_filter_matches(
            &direct_channel,
            NavigationFilter::Channels
        ));
    }

    #[test]
    fn all_tab_uses_server_timestamp_while_channel_and_direct_tabs_use_recent_activity() {
        let channel = crate::mattermost::Channel {
            id: "channel".to_owned(),
            display_name: "channel".to_owned(),
            name: "channel".to_owned(),
            channel_type: "O".to_owned(),
            last_post_at: 10,
            latest_post_at: 20,
            total_msg_count: 0,
            total_msg_count_root: None,
            peer_name: None,
            member_names: Vec::new(),
        };
        assert_eq!(channel.sort_timestamp(), 10);
        assert_eq!(channel.recent_activity_timestamp(), 20);
    }

    #[test]
    fn conversation_avatar_uses_up_to_two_unicode_initials() {
        assert_eq!(avatar_text("Alice Example"), "AE");
        assert_eq!(avatar_text("Сергей Петров"), "СП");
        assert_eq!(avatar_text(""), "?");
    }

    #[test]
    fn navigation_panel_bounds_never_exceed_the_window() {
        for window in [1180.0_f32, 800.0, 600.0, 400.0, 240.0, 140.0, 90.0, 40.0] {
            let width = navigation_panel_width(window, 21.0);
            assert!(width.minimum.is_finite() && width.minimum > 0.0);
            assert!(
                width.minimum <= window,
                "min width {} exceeds window {window}",
                width.minimum
            );
            assert!(width.minimum <= width.default);
            assert!(width.default <= width.maximum);
            assert!(
                width.maximum <= window,
                "max width {} exceeds window {window}",
                width.maximum
            );
        }
    }

    #[test]
    fn navigation_panel_respects_saved_width_when_window_is_wide() {
        let width = navigation_panel_width(1200.0, 30.0);
        assert_eq!(width.default, 360.0);
        assert!(width.default >= width.minimum);
        assert!(width.default <= width.maximum);
    }

    /// Regression test for the dark stripe between the conversation list and
    /// the chat area: a panel whose minimum width exceeds the window, or whose
    /// content is wider than its rectangle, makes `egui` push the central panel
    /// to the right and leaves the gap unpainted.
    #[test]
    fn navigation_panel_keeps_content_inside_its_rectangle_when_narrow() {
        for window in [1180.0_f32, 600.0, 400.0, 240.0, 140.0, 90.0] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(window, 480.0));
            let bounds = navigation_panel_width(window, 21.0);
            let mut panel_frame_width = 0.0;
            let mut central_width = 0.0;
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run_test_ui(input, |ctx| {
                    let _ = egui::Panel::top("nav-test-header").show(ctx, |ui| ui.label("mmzero"));
                    let panel = egui::Panel::left("nav-test-panel")
                        .resizable(true)
                        .default_size(bounds.default)
                        .min_size(bounds.minimum)
                        .max_size(bounds.maximum)
                        .show(ctx, |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            ui.add(
                                egui::Label::new(egui::RichText::new(
                                    "Очень длинное название канала, которое не помещается в панель",
                                ))
                                .truncate(),
                            );
                        });
                    panel_frame_width = panel.response.rect.width();
                    egui::CentralPanel::default().show(ctx, |ui| {
                        central_width = ui.available_width();
                    });
                });
            }
            assert!(
                panel_frame_width <= bounds.default + 1.0,
                "content expanded the panel frame to {panel_frame_width} \
                 (requested {}) at window {window}",
                bounds.default
            );
            assert!(
                panel_frame_width <= window + 1.0,
                "panel frame {panel_frame_width} exceeded window {window}"
            );
            if window > panel_frame_width + 1.0 {
                assert!(
                    central_width > 0.0,
                    "central area collapsed at window {window}"
                );
            }
        }
    }

    #[test]
    fn selection_index_wraps_within_the_visible_list() {
        assert_eq!(next_selection_index(None, 0, false), None);
        assert_eq!(next_selection_index(None, 0, true), None);
        assert_eq!(next_selection_index(None, 3, false), Some(0));
        assert_eq!(next_selection_index(None, 3, true), Some(2));
        assert_eq!(next_selection_index(Some(0), 3, false), Some(1));
        assert_eq!(next_selection_index(Some(2), 3, false), Some(2));
        assert_eq!(next_selection_index(Some(2), 3, true), Some(1));
        assert_eq!(next_selection_index(Some(0), 3, true), Some(0));
    }

    #[test]
    fn empty_list_labels_distinguish_loading_search_and_per_filter_states() {
        use NavigationFilter as F;
        assert_eq!(
            navigation_empty_label(F::Threads, false, false, false),
            "Loading threads…"
        );
        assert_eq!(
            navigation_empty_label(F::Threads, true, false, false),
            "No threads yet"
        );
        assert_eq!(
            navigation_empty_label(F::Direct, true, false, false),
            "No direct conversations yet"
        );
        assert_eq!(
            navigation_empty_label(F::Channels, true, false, false),
            "No channels yet"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, false, false),
            "Nothing here yet"
        );
        assert_eq!(
            navigation_empty_label(F::All, true, true, false),
            "Loading…"
        );
        assert_eq!(
            navigation_empty_label(F::Threads, false, true, true),
            "Loading threads…"
        );
        assert_eq!(navigation_empty_label(F::All, true, true, true), "Loading…");
        assert_eq!(
            navigation_empty_label(F::All, true, false, true),
            "Nothing found"
        );
    }

    #[test]
    fn search_shortcut_fires_only_without_focus_and_consumes_the_keys() {
        fn key(value: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
            egui::Event::Key {
                key: value,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let run = |events: Vec<egui::Event>, focus: bool| -> bool {
            let ctx = egui::Context::default();
            let mut edit = String::new();
            let mut pressed = false;
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.extend(events);
            let _ = ctx.run_test_ui(input, |ctx| {
                if focus {
                    let response = egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut edit).id(egui::Id::unique("foc")))
                    });
                    response.inner.request_focus();
                }
                pressed = search_shortcut_pressed(ctx);
            });
            pressed
        };
        assert!(run(
            vec![key(egui::Key::Slash, egui::Modifiers::NONE)],
            false
        ));
        assert!(run(
            vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
            false
        ));
        assert!(!run(
            vec![key(egui::Key::Slash, egui::Modifiers::NONE)],
            true
        ));
    }

    /// The conversation list is focusable for keyboard navigation, but it must
    /// not count as text input: otherwise arrows and `Ctrl+F` would stop working
    /// as soon as the list gets focus.
    #[test]
    fn the_focused_conversation_list_is_not_text_input() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let input = || egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };

        let ctx = egui::Context::default();
        let mut list_focused_typing = None;
        let _ = ctx.run_test_ui(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let list = ui.interact(area, conversation_list_id(), egui::Sense::click());
                list.request_focus();
                list_focused_typing = Some(text_input_has_focus(ui.ctx()));
            });
        });
        assert_eq!(list_focused_typing, Some(false));

        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut text_focused_typing = None;
        let _ = ctx.run_test_ui(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut text))
                    .request_focus();
                text_focused_typing = Some(text_input_has_focus(ui.ctx()));
            });
        });
        assert_eq!(text_focused_typing, Some(true));

        // The list may hold keyboard focus and still let `Ctrl+F` / `/` through.
        let ctx = egui::Context::default();
        let mut focused_list_shortcut = None;
        let mut event_input = input();
        event_input.events.push(egui::Event::Key {
            key: egui::Key::Slash,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run_test_ui(event_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let list = ui.interact(area, conversation_list_id(), egui::Sense::click());
                list.request_focus();
                focused_list_shortcut = Some(search_shortcut_pressed(ui.ctx()));
            });
        });
        assert_eq!(focused_list_shortcut, Some(true));
    }

    /// Regression test for the egui 0.37 panel id change: the persisted state
    /// and the resize handle live under the root `Ui` id salted with the panel
    /// name, not under a pre-hashed `Id::unique` key.
    #[test]
    fn navigation_panel_state_and_resize_handle_use_the_salted_id() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            ctx.run_test_ui(input, |ui| {
                let _ = egui::Panel::left("navigation")
                    .resizable(true)
                    .default_size(200.0)
                    .show(ui, |ui| ui.label("list"));
            });
        }

        let panel_id = navigation_panel_id(&ctx);
        assert!(
            egui::containers::panel::PanelState::load(&ctx, panel_id).is_some(),
            "panel state must be stored under the salted id"
        );
        assert!(
            ctx.read_response(panel_id.with("__resize")).is_some(),
            "the resize handle must be readable under the salted id"
        );
        assert!(
            egui::containers::panel::PanelState::load(&ctx, egui::Id::unique("navigation"))
                .is_none(),
            "a pre-hashed id must not be used for panel state"
        );
    }

    /// Keyboard-only users have to reach the list somehow: without `Tab` the
    /// arrow navigation would only be available to the mouse.
    #[test]
    fn the_conversation_list_is_reachable_with_tab() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let run = |event: Option<egui::Event>| {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.extend(event);
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let area = ui.available_rect_before_wrap();
                    let _ = ui.interact(area, conversation_list_id(), egui::Sense::click());
                });
            });
        };
        run(None);
        run(Some(egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }));
        assert!(
            ctx.memory(|memory| memory.has_focus(conversation_list_id())),
            "Tab did not reach the conversation list"
        );
    }

    fn sample_row() -> ConversationRow {
        ConversationRow {
            id: "channel".to_owned(),
            title: "Общий канал".to_owned(),
            avatar: "ОК".to_owned(),
            subtitle: ConversationSubtitle {
                author: "alice".to_owned(),
                text: "последнее сообщение".to_owned(),
            },
            timestamp: 3_600_000,
            badge: Some("●".to_owned()),
            selected: false,
            target: ConversationTarget::Channel { direct: false },
        }
    }

    /// Regression test: the hover background used to read the response of the
    /// wrong id and therefore was never painted at all.
    #[test]
    fn hovering_a_row_paints_its_background() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let row = sample_row();
        let mut fills = Vec::new();
        for _ in 0..2 {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(60.0, 25.0)));
            let output = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = conversation_button(ui, &row, false);
                });
            });
            fills.extend(
                output
                    .shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        egui::epaint::Shape::Rect(rect) => Some(rect.fill),
                        _ => None,
                    }),
            );
        }
        let hover_fill = ctx.global_style().visuals.widgets.hovered.weak_bg_fill;
        assert!(
            fills.contains(&hover_fill),
            "hover background was not painted: {fills:?}"
        );
    }

    /// Regression test: a row that is highlighted by the keyboard but is not the
    /// open conversation must still react to a click.
    #[test]
    fn a_cursor_row_still_reports_a_click() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let row = sample_row();
        let pos = egui::pos2(60.0, 25.0);
        let events = [
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let mut clicked = false;
        for (index, event) in events.into_iter().enumerate() {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(event);
            let _ = ctx.run_test_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = conversation_button(ui, &row, true);
                    if index == 2 {
                        clicked = response.clicked();
                    }
                });
            });
        }
        assert!(clicked, "a cursor row must stay clickable");
    }

    #[test]
    fn panel_percent_is_relative_to_the_window_width() {
        assert_eq!(panel_percent(250.0, 1000.0), Some(25.0));
        assert_eq!(panel_percent(380.0, 1180.0), Some(32.2));
        assert_eq!(panel_percent(1.0, 1000.0), Some(MIN_PANEL_PERCENT));
        assert_eq!(panel_percent(900.0, 1000.0), Some(MAX_PANEL_PERCENT));
        assert_eq!(panel_percent(250.0, 0.0), None);
        assert_eq!(panel_percent(f32::NAN, 1000.0), None);
    }

    #[test]
    fn window_resize_does_not_rewrite_the_saved_panel_percent() {
        assert_eq!(
            navigation_percent_after_drag(21.0, 300.0, 1000.0, false),
            21.0
        );
        assert_eq!(
            navigation_percent_after_drag(21.0, 400.0, 1000.0, true),
            40.0
        );
        assert_eq!(navigation_percent_after_drag(21.0, 400.0, 0.0, true), 21.0);
    }

    /// Regression test: the conversation title must start at the left edge of
    /// the row (like Telegram) while the timestamp stays on the right.
    #[test]
    fn conversation_title_starts_at_the_left_edge() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let row = sample_row();
        let mut panel_left = 0.0;
        let mut title_x = None;
        let mut subtitle_x = None;
        let mut timestamp_x = None;
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                panel_left = ui.min_rect().min.x;
                let _ = conversation_button(ui, &row, false);
            });
        });
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                match text.galley.text() {
                    "Общий канал" => title_x = Some(text.pos.x),
                    "alice: последнее сообщение" => subtitle_x = Some(text.pos.x),
                    "●" => timestamp_x = Some(text.pos.x),
                    _ => {}
                }
            }
        }
        let title_x = title_x.expect("title was not rendered");
        let subtitle_x = subtitle_x.expect("subtitle was not rendered");
        let timestamp_x = timestamp_x.expect("badge was not rendered");
        assert!(
            title_x < panel_left + 150.0,
            "title looks right-aligned: x={title_x}, panel left={panel_left}"
        );
        assert!(
            timestamp_x > title_x + 100.0,
            "meta should stay on the right: badge x={timestamp_x}, title x={title_x}"
        );
        assert!(
            (subtitle_x - title_x).abs() < 1.0,
            "subtitle must start at the same left edge as the title: subtitle x={subtitle_x}, title x={title_x}"
        );
    }

    /// Regression test: the preview author must stand out in the row, and a read
    /// conversation title must be lighter than egui's dim default dark text.
    #[test]
    fn preview_author_is_blue_and_the_dark_title_is_brighter() {
        let ctx = egui::Context::default();
        crate::app::chrome::apply_theme(&ctx, crate::settings::Theme::Dark);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 140.0));
        let mut row = sample_row();
        row.badge = None;
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = conversation_button(ui, &row, false);
            });
        });
        let mut title = None;
        let mut subtitle = None;
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                match text.galley.text() {
                    "Общий канал" => title = Some(text.galley.clone()),
                    "alice: последнее сообщение" => {
                        subtitle = Some(text.galley.clone())
                    }
                    _ => {}
                }
            }
        }

        let title = title.expect("title was not rendered");
        assert_eq!(
            title.job.sections[0].format.color, DARK_TITLE_COLOR,
            "a read title must be lighter than the default dark text"
        );

        let subtitle = subtitle.expect("subtitle was not rendered");
        let visuals = &ctx.global_style().visuals;
        let colors = subtitle
            .job
            .sections
            .iter()
            .map(|section| section.format.color)
            .collect::<Vec<_>>();
        assert_eq!(colors.len(), 2, "author and preview text: {colors:?}");
        assert_eq!(colors[0], visuals.hyperlink_color);
        assert_eq!(colors[1], visuals.weak_text_color());
    }

    #[test]
    fn unread_badges_prefer_mentions_over_generic_marker() {
        assert_eq!(
            unread_badge(ChannelUnread {
                msg_count: 3,
                mention_count: 2,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            })
            .as_deref(),
            Some("@2")
        );
        assert_eq!(
            unread_badge(ChannelUnread {
                msg_count: 1,
                mention_count: 0,
                last_viewed_at: 0,
                ..ChannelUnread::default()
            })
            .as_deref(),
            Some("●")
        );
        assert!(unread_badge(ChannelUnread::default()).is_none());
    }
}
