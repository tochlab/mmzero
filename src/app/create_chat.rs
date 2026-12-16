use std::time::{Duration, Instant};

use crate::display;
use crate::images::ImageCache;
use crate::mattermost::{ApiError, Channel, MentionUser};
use crate::state::{Action, AppState};

use super::App;
use super::events::TaskKind;
use super::navigation::NavigationFilter;

pub(super) const DIRECTORY_PAGE_SIZE: usize = 100;
pub(super) const SEARCH_LIMIT: usize = 100;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
const MAX_CHANNEL_NAME_CHARS: usize = 64;

pub(super) enum CreateChat {
    Channel(ChannelDraft),
    Direct(DirectPicker),
}

pub(super) struct ChannelDraft {
    display_name: String,
    url_name: String,
    url_edited: bool,
    visibility: ChannelVisibility,
    error: Option<String>,
    submitting: bool,
    request_id: Option<u64>,
    focus_display: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ChannelVisibility {
    #[default]
    Public,
    Private,
}

impl ChannelVisibility {
    fn channel_type(self) -> &'static str {
        match self {
            Self::Public => "O",
            Self::Private => "P",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Public => "Anyone in the team can join.",
            Self::Private => "Only invited members can access this channel.",
        }
    }
}

impl ChannelDraft {
    fn new() -> Self {
        Self {
            display_name: String::new(),
            url_name: String::new(),
            url_edited: false,
            visibility: ChannelVisibility::default(),
            error: None,
            submitting: false,
            request_id: None,
            focus_display: true,
        }
    }
}

pub(super) struct DirectPicker {
    filter: String,
    users: Vec<MentionUser>,
    loading: bool,
    error: Option<String>,
    selected: Option<String>,
    pending_request: Option<u64>,
    generation: u64,
    pending_search: Option<PendingSearch>,
    truncated: bool,
    focus_filter: bool,
}

struct PendingSearch {
    term: String,
    due: Instant,
}

impl DirectPicker {
    fn new() -> Self {
        Self {
            filter: String::new(),
            users: Vec::new(),
            loading: true,
            error: None,
            selected: None,
            pending_request: None,
            generation: 0,
            pending_search: None,
            truncated: false,
            focus_filter: true,
        }
    }

    fn begin_search(&mut self, ctx: &egui::Context) {
        self.generation = 0;
        self.pending_search = Some(PendingSearch {
            term: self.filter.clone(),
            due: Instant::now() + SEARCH_DEBOUNCE,
        });
        self.loading = true;
        self.error = None;
        self.selected = None;
        self.truncated = false;
        ctx.request_repaint_after(SEARCH_DEBOUNCE);
    }
}

enum CreateChatAction {
    Close,
    SubmitChannel,
    StartDirect { user_id: String, name: String },
}

impl App {
    pub(super) fn open_create_channel(&mut self) {
        if self.state.selected_team.is_none() {
            self.state
                .set_error_status("Select a team before creating a channel");
            return;
        }
        self.overlays.create_chat = Some(CreateChat::Channel(ChannelDraft::new()));
    }

    pub(super) fn open_direct_picker(&mut self) {
        let Some(team_id) = self.state.selected_team.clone() else {
            self.state
                .set_error_status("Select a team before starting a direct message");
            return;
        };
        self.overlays.create_chat = Some(CreateChat::Direct(DirectPicker::new()));
        self.start_user_directory_request(team_id, String::new());
    }

    pub(super) fn close_create_chat(&mut self) {
        self.overlays.create_chat = None;
        self.cancel_task(TaskKind::CreateChannel);
        self.cancel_task(TaskKind::UserDirectory);
        self.cancel_task(TaskKind::DirectChat);
        self.requests.direct_chat = self.requests.direct_chat.wrapping_add(1);
    }

    pub(super) fn recover_create_chat_after_event_overflow(&mut self) {
        let mut cancel_direct_chat = false;
        match self.overlays.create_chat.as_mut() {
            Some(CreateChat::Channel(draft)) if draft.submitting => {
                draft.submitting = false;
                draft.request_id = None;
                draft.error = Some(
                    "The channel creation result was lost; check whether the channel exists before trying again"
                        .to_owned(),
                );
            }
            Some(CreateChat::Direct(picker)) => {
                if picker.loading {
                    picker.loading = false;
                    picker.pending_search = None;
                    picker.error = Some("The people search result was lost; try again".to_owned());
                }
                if picker.pending_request.is_some() {
                    picker.pending_request = None;
                    picker.error = Some("The direct chat result was lost; try again".to_owned());
                    cancel_direct_chat = true;
                }
            }
            _ => {}
        }
        if cancel_direct_chat {
            self.cancel_task(TaskKind::DirectChat);
        }
    }

    pub(super) fn show_create_chat(&mut self, ctx: &egui::Context) {
        if self.overlays.create_chat.is_none() {
            return;
        }
        self.poll_create_chat_search(ctx);
        let escape =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let enter =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let Some(mut create) = self.overlays.create_chat.take() else {
            return;
        };
        let url_prefix = channel_url_prefix(&self.state);
        let mut images = std::mem::take(&mut self.images);
        let mut presence = std::mem::take(&mut self.state.presence);
        let action = match &mut create {
            CreateChat::Channel(draft) => channel_modal(ctx, draft, &url_prefix, escape, enter),
            CreateChat::Direct(picker) => {
                direct_modal(ctx, picker, &mut images, &mut presence, escape, enter)
            }
        };
        self.images = images;
        self.state.presence = presence;

        match action {
            None => self.overlays.create_chat = Some(create),
            Some(CreateChatAction::Close) => {
                if matches!(&create, CreateChat::Channel(draft) if draft.submitting) {
                    self.overlays.create_chat = Some(create);
                } else {
                    self.close_create_chat();
                }
            }
            Some(CreateChatAction::SubmitChannel) => {
                if let CreateChat::Channel(draft) = create {
                    self.submit_channel(draft);
                }
            }
            Some(CreateChatAction::StartDirect { user_id, name }) => {
                self.overlays.create_chat = Some(create);
                self.start_direct(user_id, name);
            }
        }
    }

    fn submit_channel(&mut self, mut draft: ChannelDraft) {
        if draft.submitting {
            self.overlays.create_chat = Some(CreateChat::Channel(draft));
            return;
        }
        let Some(team_id) = self.state.selected_team.clone() else {
            draft.error = Some("Select a team first".to_owned());
            self.overlays.create_chat = Some(CreateChat::Channel(draft));
            return;
        };
        self.requests.create_chat = self.requests.create_chat.wrapping_add(1);
        let request_id = self.requests.create_chat;
        let name = draft.url_name.clone();
        let display_name = draft.display_name.trim().to_owned();
        let channel_type = draft.visibility.channel_type().to_owned();
        draft.submitting = true;
        draft.error = None;
        draft.request_id = Some(request_id);
        self.overlays.create_chat = Some(CreateChat::Channel(draft));
        self.handle_action(Action::CreateChannel {
            request_id,
            team_id,
            name,
            display_name,
            channel_type,
        });
    }

    fn start_direct(&mut self, user_id: String, name: String) {
        let Some(CreateChat::Direct(picker)) = &self.overlays.create_chat else {
            return;
        };
        if picker.pending_request.is_some() {
            return;
        }
        let requested = self.open_direct_chat(user_id.clone(), name);
        if let Some(request_id) = requested {
            if let Some(CreateChat::Direct(picker)) = &mut self.overlays.create_chat
                && picker.selected.as_deref() == Some(user_id.as_str())
            {
                picker.pending_request = Some(request_id);
            }
        } else {
            self.finish_direct_picker();
        }
    }

    fn finish_direct_picker(&mut self) {
        self.overlays.create_chat = None;
        self.cancel_task(TaskKind::UserDirectory);
        self.navigation_filter = NavigationFilter::Direct;
        self.overlays.profile_card = None;
        self.overlays.thread_menu = None;
    }

    fn poll_create_chat_search(&mut self, ctx: &egui::Context) {
        let request = {
            let Some(CreateChat::Direct(picker)) = self.overlays.create_chat.as_mut() else {
                return;
            };
            let Some(pending) = picker.pending_search.as_ref() else {
                return;
            };
            let now = Instant::now();
            if now < pending.due {
                ctx.request_repaint_after(pending.due - now);
                return;
            }
            let term = pending.term.clone();
            picker.pending_search = None;
            picker.loading = true;
            picker.error = None;
            let Some(team_id) = self.state.selected_team.clone() else {
                picker.loading = false;
                picker.error = Some("Select a team first".to_owned());
                return;
            };
            Some((team_id, term))
        };
        if let Some((team_id, term)) = request {
            self.start_user_directory_request(team_id, term);
        }
    }

    fn start_user_directory_request(&mut self, team_id: String, term: String) {
        self.requests.directory = self.requests.directory.wrapping_add(1);
        let request_id = self.requests.directory;
        if let Some(CreateChat::Direct(picker)) = &mut self.overlays.create_chat {
            picker.generation = request_id;
        }
        self.handle_action(Action::LoadUserDirectory {
            team_id,
            term,
            request_id,
        });
    }

    pub(super) fn handle_channel_created(
        &mut self,
        request_id: u64,
        team_id: String,
        result: Result<Channel, ApiError>,
    ) {
        let pending = matches!(
            &self.overlays.create_chat,
            Some(CreateChat::Channel(draft)) if draft.request_id == Some(request_id)
        );
        match result {
            Ok(channel) => {
                if self.state.selected_team.as_deref() != Some(team_id.as_str()) {
                    return;
                }
                self.state.add_channel(channel.clone());
                if pending {
                    self.overlays.create_chat = None;
                    self.navigation_filter = NavigationFilter::Channels;
                    self.overlays.profile_card = None;
                    self.overlays.thread_menu = None;
                    self.focus_composer = true;
                    self.highlighted_conversation = Some(channel.id.clone());
                    self.load_posts(channel.id);
                } else {
                    self.state.set_status("Channel created");
                    self.handle_action(Action::RefreshNavigation);
                }
            }
            Err(error) if error.is_unauthorized() => {
                let actions = self.state.expire_session();
                for action in actions {
                    self.handle_action(action);
                }
            }
            Err(error) => {
                if let Some(CreateChat::Channel(draft)) = &mut self.overlays.create_chat
                    && draft.request_id == Some(request_id)
                {
                    draft.submitting = false;
                    draft.error = Some(error.to_string());
                } else {
                    self.state
                        .set_error_status(format!("Could not create the channel: {error}"));
                }
            }
        }
    }

    pub(super) fn handle_user_directory_loaded(
        &mut self,
        request_id: u64,
        term: String,
        result: Result<Vec<MentionUser>, ApiError>,
    ) {
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        let unauthorized = match &mut self.overlays.create_chat {
            Some(CreateChat::Direct(picker)) if picker.generation == request_id => {
                picker.loading = false;
                match result {
                    Ok(users) => {
                        let (users, truncated) =
                            directory_results(users, &term, current_user_id.as_deref());
                        if let Some(selected) = picker.selected.as_deref()
                            && !users.iter().any(|user| user.id == selected)
                        {
                            picker.selected = None;
                        }
                        picker.truncated = truncated;
                        picker.users = users;
                        picker.error = None;
                        false
                    }
                    Err(error) => {
                        if error.is_unauthorized() {
                            true
                        } else {
                            picker.users.clear();
                            picker.selected = None;
                            picker.truncated = false;
                            picker.error = Some(format!("Could not load people: {error}"));
                            false
                        }
                    }
                }
            }
            _ => false,
        };
        if unauthorized {
            let actions = self.state.expire_session();
            for action in actions {
                self.handle_action(action);
            }
        }
    }

    pub(super) fn is_waiting_for_direct_chat(&self, request_id: u64) -> bool {
        matches!(
            &self.overlays.create_chat,
            Some(CreateChat::Direct(picker)) if picker.pending_request == Some(request_id)
        )
    }

    pub(super) fn complete_direct_chat(&mut self) {
        self.finish_direct_picker();
    }

    pub(super) fn fail_direct_chat(&mut self, request_id: u64, message: String) {
        if let Some(CreateChat::Direct(picker)) = &mut self.overlays.create_chat
            && picker.pending_request == Some(request_id)
        {
            picker.pending_request = None;
            picker.error = Some(message);
        }
    }
}

fn channel_modal(
    ctx: &egui::Context,
    draft: &mut ChannelDraft,
    url_prefix: &str,
    escape: bool,
    enter: bool,
) -> Option<CreateChatAction> {
    let mut action = None;
    let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 460.0);
    egui::Modal::new(egui::Id::unique("create-channel-modal")).show(ctx, |ui| {
        ui.set_min_width(width);
        ui.heading("Create a channel");
        ui.label("Channels keep your team's conversations organized.");
        ui.add_space(8.0);

        ui.label("Channel name");
        let display_response = ui.add(
            egui::TextEdit::singleline(&mut draft.display_name)
                .hint_text("e.g. Project Alpha")
                .desired_width(f32::INFINITY),
        );
        if draft.focus_display {
            draft.focus_display = false;
            display_response.request_focus();
        }
        if display_response.changed() {
            draft.error = None;
            if !draft.url_edited {
                draft.url_name = channel_name_from_display_name(&draft.display_name);
            }
        }
        if display_response.lost_focus()
            && draft.url_name.trim().is_empty()
            && !draft.display_name.trim().is_empty()
        {
            draft.url_name = random_channel_slug();
        }

        ui.add_space(8.0);
        ui.label("URL name");
        let url_response = ui.add(
            egui::TextEdit::singleline(&mut draft.url_name)
                .hint_text("project-alpha")
                .desired_width(f32::INFINITY),
        );
        if url_response.changed() {
            draft.url_edited = true;
            draft.error = None;
            let normalized = normalize_channel_url_input(&draft.url_name);
            if normalized != draft.url_name {
                draft.url_name = normalized;
            }
        }
        if url_response.lost_focus()
            && draft.url_name.trim().is_empty()
            && !draft.display_name.trim().is_empty()
        {
            draft.url_name = random_channel_slug();
        }
        if enter && draft.url_name.trim().is_empty() && !draft.display_name.trim().is_empty() {
            draft.url_name = random_channel_slug();
        }
        ui.weak(format!("{url_prefix}{}", draft.url_name));

        ui.add_space(8.0);
        ui.label("Visibility");
        ui.horizontal(|ui| {
            ui.radio_value(&mut draft.visibility, ChannelVisibility::Public, "Public");
            ui.radio_value(&mut draft.visibility, ChannelVisibility::Private, "Private");
        });
        ui.weak(draft.visibility.description());

        let display_valid = valid_display_name(&draft.display_name);
        let url_valid = valid_channel_name(&draft.url_name);
        if let Some(error) = &draft.error {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if let Some(hint) = channel_hint(draft, display_valid, url_valid) {
            ui.add_space(6.0);
            ui.weak(hint);
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        display_valid && url_valid && !draft.submitting,
                        egui::Button::new("Create"),
                    )
                    .clicked()
                {
                    action = Some(CreateChatAction::SubmitChannel);
                }
                if ui
                    .add_enabled(!draft.submitting, egui::Button::new("Cancel"))
                    .clicked()
                {
                    action = Some(CreateChatAction::Close);
                }
                if draft.submitting {
                    ui.spinner();
                    ui.weak("Creating…");
                }
            });
        });
    });

    if action.is_none()
        && enter
        && !draft.submitting
        && valid_display_name(&draft.display_name)
        && valid_channel_name(&draft.url_name)
    {
        action = Some(CreateChatAction::SubmitChannel);
    }
    if action.is_none() && escape && !draft.submitting {
        action = Some(CreateChatAction::Close);
    }
    action
}

fn direct_modal(
    ctx: &egui::Context,
    picker: &mut DirectPicker,
    images: &mut ImageCache,
    presence: &mut crate::state::PresenceState,
    escape: bool,
    enter: bool,
) -> Option<CreateChatAction> {
    let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 520.0);
    let (up, down) = ctx.input_mut(|input| {
        if picker.users.is_empty() {
            (false, false)
        } else {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            )
        }
    });
    let moved = up || down;
    if moved {
        let current = picker
            .selected
            .as_deref()
            .and_then(|id| picker.users.iter().position(|user| user.id == id));
        if let Some(index) =
            super::navigation::next_selection_index(current, picker.users.len(), up)
        {
            picker.selected = Some(picker.users[index].id.clone());
        }
    }

    let mut action = None;
    egui::Modal::new(egui::Id::unique("create-direct-modal")).show(ctx, |ui| {
        ui.set_min_width(width);
        ui.heading("Start a direct message");
        ui.label("Search for a teammate by name or username.");
        ui.add_space(8.0);
        let filter_response = ui.add(
            egui::TextEdit::singleline(&mut picker.filter)
                .hint_text("Search people")
                .desired_width(f32::INFINITY),
        );
        if picker.focus_filter {
            picker.focus_filter = false;
            filter_response.request_focus();
        }
        if filter_response.changed() {
            picker.begin_search(ui.ctx());
        }

        if let Some(error) = &picker.error {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Retry").clicked() {
                picker.begin_search(ui.ctx());
            }
        }

        ui.add_space(6.0);
        let mut clicked = None;
        let mut started = None;
        egui::ScrollArea::vertical()
            .id_salt("direct-people")
            .max_height(300.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if picker.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Searching…");
                    });
                }
                if picker.users.is_empty() {
                    if !picker.loading && picker.error.is_none() {
                        ui.weak(if picker.filter.trim().is_empty() {
                            "No teammates found"
                        } else {
                            "No matches"
                        });
                    }
                    return;
                }
                for user in &picker.users {
                    let selected = picker.selected.as_deref() == Some(user.id.as_str());
                    let response =
                        direct_user_row(ui, user, selected, images, presence, moved && selected);
                    if response.clicked() {
                        clicked = Some(user.id.clone());
                    }
                    if response.double_clicked() {
                        started = Some((user.id.clone(), user.full_name()));
                    }
                }
            });
        if let Some(id) = clicked {
            picker.selected = Some(id);
        }
        if let Some((id, name)) = started {
            picker.selected = Some(id.clone());
            action = Some(CreateChatAction::StartDirect { user_id: id, name });
        }
        if picker.truncated {
            if picker.filter.trim().is_empty() {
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
        let pending = picker.pending_request.is_some();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let start_enabled = picker.selected.is_some() && !pending && !picker.loading;
                if ui
                    .add_enabled(start_enabled, egui::Button::new("Start"))
                    .clicked()
                    && let Some(id) = picker.selected.clone()
                    && let Some(user) = picker.users.iter().find(|user| user.id == id)
                {
                    action = Some(CreateChatAction::StartDirect {
                        user_id: id,
                        name: user.full_name(),
                    });
                }
                if ui
                    .add_enabled(!pending, egui::Button::new("Cancel"))
                    .clicked()
                {
                    action = Some(CreateChatAction::Close);
                }
                if pending {
                    ui.spinner();
                    ui.weak("Starting…");
                }
            });
        });
    });

    if action.is_none() && enter && !picker.loading && picker.pending_request.is_none() {
        if picker.selected.is_none() {
            picker.selected = picker.users.first().map(|user| user.id.clone());
        }
        if let Some(id) = picker.selected.clone()
            && let Some(user) = picker.users.iter().find(|user| user.id == id)
        {
            action = Some(CreateChatAction::StartDirect {
                user_id: id,
                name: user.full_name(),
            });
        }
    }
    if action.is_none() && escape && picker.pending_request.is_none() {
        action = Some(CreateChatAction::Close);
    }
    action
}

fn direct_user_row(
    ui: &mut egui::Ui,
    user: &MentionUser,
    selected: bool,
    images: &mut ImageCache,
    presence: &mut crate::state::PresenceState,
    scroll_to: bool,
) -> egui::Response {
    let name = user.full_name();
    let response = ui.push_id(("direct-user", &user.id), |ui| {
        let background = ui.painter().add(egui::Shape::Noop);
        let response = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    crate::avatar::user_avatar(ui, &user.id, &name, 24.0, images, presence, false);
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
                });
            })
            .response
            .interact(egui::Sense::click());
        let fill = if selected {
            ui.visuals().selection.bg_fill
        } else if response.hovered() {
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
        response
    });
    response.inner
}

fn channel_hint(
    draft: &ChannelDraft,
    display_valid: bool,
    url_valid: bool,
) -> Option<&'static str> {
    if draft.display_name.trim().is_empty() {
        return Some("Enter a channel name.");
    }
    if !display_valid {
        return Some("Channel names must be 1-64 characters.");
    }
    if draft.url_name.trim().is_empty() {
        return Some("Enter a URL name using Latin letters, digits, hyphens, or underscores.");
    }
    if !url_valid {
        return Some("URL names use lowercase Latin letters, digits, hyphens, or underscores.");
    }
    None
}

fn channel_url_prefix(state: &AppState) -> String {
    let team = state
        .selected_team
        .as_deref()
        .and_then(|id| state.teams.iter().find(|team| team.id == id))
        .map(|team| {
            if team.name.trim().is_empty() {
                display::team_label(team).to_owned()
            } else {
                team.name.trim().to_owned()
            }
        })
        .unwrap_or_else(|| "team".to_owned());
    format!("/{team}/channels/")
}

pub(super) fn channel_name_from_display_name(input: &str) -> String {
    let mut name = String::new();
    for character in input.trim().chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character.to_ascii_lowercase());
        } else if character == '_' {
            name.push('_');
        } else if character.is_whitespace() || character == '-' {
            name.push('-');
        } else if let Some(folded) = fold_latin(character) {
            name.push_str(folded);
        }
    }
    while name.starts_with('-') || name.starts_with('_') {
        name.remove(0);
    }
    while name.ends_with('-') || name.ends_with('_') {
        name.pop();
    }
    if name.chars().count() > MAX_CHANNEL_NAME_CHARS {
        name = name.chars().take(MAX_CHANNEL_NAME_CHARS).collect();
        while name.ends_with('-') || name.ends_with('_') {
            name.pop();
        }
    }
    name
}

fn normalize_channel_url_input(input: &str) -> String {
    input
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                '-'
            } else {
                character
            }
        })
        .collect::<String>()
        .to_lowercase()
}

fn fold_latin(character: char) -> Option<&'static str> {
    let character = character.to_lowercase().next().unwrap_or(character);
    match character {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => Some("a"),
        'æ' => Some("ae"),
        'ç' | 'ć' | 'č' => Some("c"),
        'ď' | 'đ' => Some("d"),
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => Some("e"),
        'ğ' | 'ģ' => Some("g"),
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ı' => Some("i"),
        'ł' | 'ĺ' | 'ľ' | 'ļ' => Some("l"),
        'ñ' | 'ń' | 'ň' | 'ņ' => Some("n"),
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => Some("o"),
        'œ' => Some("oe"),
        'ř' | 'ŕ' => Some("r"),
        'ś' | 'š' | 'ş' | 'ș' => Some("s"),
        'ß' => Some("ss"),
        'ť' | 'ţ' | 'ț' => Some("t"),
        'þ' => Some("th"),
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => Some("u"),
        'ý' | 'ÿ' => Some("y"),
        'ź' | 'ž' | 'ż' => Some("z"),
        _ => None,
    }
}

pub(super) fn valid_channel_name(name: &str) -> bool {
    let length = name.chars().count();
    if !(1..=MAX_CHANNEL_NAME_CHARS).contains(&length) {
        return false;
    }
    let Some(first) = name.chars().next() else {
        return false;
    };
    let Some(last) = name.chars().last() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() {
        return false;
    }
    if !name.chars().all(|character| {
        character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || matches!(character, '-' | '_')
    }) {
        return false;
    }
    if length == 54 {
        let (first, rest) = name.split_at(26);
        if !first.is_empty() && rest.starts_with("__") && rest.len() == 28 {
            return false;
        }
    }
    true
}

fn valid_display_name(name: &str) -> bool {
    let length = name.trim().chars().count();
    (1..=MAX_CHANNEL_NAME_CHARS).contains(&length)
}

pub(super) fn random_channel_slug() -> String {
    format!(
        "{:016x}{:016x}",
        getrandom::u64().expect("system random source is unavailable"),
        getrandom::u64().expect("system random source is unavailable")
    )
}

pub(super) fn directory_results(
    users: Vec<MentionUser>,
    term: &str,
    current_user_id: Option<&str>,
) -> (Vec<MentionUser>, bool) {
    let limit = if term.trim().is_empty() {
        DIRECTORY_PAGE_SIZE
    } else {
        SEARCH_LIMIT
    };
    let truncated = users.len() > limit;
    let mut users = prepare_directory_users(users, current_user_id);
    if !term.trim().is_empty() {
        users.retain(|user| user_matches(user, term));
    }
    users.truncate(limit);
    (users, truncated)
}

pub(super) fn prepare_directory_users(
    mut users: Vec<MentionUser>,
    current_user_id: Option<&str>,
) -> Vec<MentionUser> {
    users.retain(|user| {
        !user.username.trim().is_empty() && current_user_id != Some(user.id.as_str())
    });
    users.sort_by(|first, second| first.id.cmp(&second.id));
    users.dedup_by(|first, second| first.id == second.id);
    users.sort_by_cached_key(|user| {
        (
            user.full_name().to_lowercase(),
            user.username.to_lowercase(),
        )
    });
    users
}

pub(super) fn user_matches(user: &MentionUser, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let haystack =
        format!("{} {} {}", user.full_name(), user.username, user.nickname).to_lowercase();
    query.split_whitespace().all(|token| {
        let token = token.trim_start_matches('@');
        token.is_empty() || haystack.contains(token)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::navigation::next_selection_index;
    use crate::ui::TestContextExt;

    fn user(id: &str, username: &str, first: &str, last: &str, nickname: &str) -> MentionUser {
        MentionUser {
            id: id.to_owned(),
            username: username.to_owned(),
            display_name: nickname.to_owned(),
            first_name: first.to_owned(),
            last_name: last.to_owned(),
            nickname: nickname.to_owned(),
        }
    }

    #[test]
    fn slugs_are_generated_from_latin_names_and_drop_cyrillic() {
        assert_eq!(
            channel_name_from_display_name("Project Alpha"),
            "project-alpha"
        );
        assert_eq!(channel_name_from_display_name("  Café  "), "cafe");
        assert_eq!(channel_name_from_display_name("A--B"), "a--b");
        assert_eq!(channel_name_from_display_name("Проект Альфа"), "");
        assert_eq!(channel_name_from_display_name("Проект Alpha"), "alpha");
        assert_eq!(channel_name_from_display_name("a_b"), "a_b");
        assert_eq!(channel_name_from_display_name("_Team"), "team");
        assert_eq!(channel_name_from_display_name("Project_"), "project");
        let long = format!("{}_", "a".repeat(63));
        assert!(valid_channel_name(&channel_name_from_display_name(&long)));
    }

    #[test]
    fn generated_slugs_are_truncated_without_a_trailing_separator() {
        let name = channel_name_from_display_name(&"a".repeat(63));
        assert_eq!(name.len(), 63);
        let name = channel_name_from_display_name(&format!("{} b", "a".repeat(63)));
        assert!(name.len() <= MAX_CHANNEL_NAME_CHARS);
        assert!(!name.ends_with('-'));
    }

    #[test]
    fn channel_names_follow_mattermost_rules() {
        assert!(valid_channel_name("a"));
        assert!(valid_channel_name("project-alpha"));
        assert!(valid_channel_name("project_alpha"));
        assert!(!valid_channel_name(""));
        assert!(!valid_channel_name("-project"));
        assert!(!valid_channel_name("project-"));
        assert!(!valid_channel_name("Project"));
        assert!(!valid_channel_name("project alpha"));
        assert!(!valid_channel_name("проект"));
        assert!(!valid_channel_name(&"a".repeat(65)));
        assert!(!valid_channel_name(&format!(
            "{}__{}",
            "a".repeat(26),
            "b".repeat(26)
        )));
    }

    #[test]
    fn random_slugs_are_valid_channel_names() {
        let slug = random_channel_slug();
        assert_eq!(slug.len(), 32);
        assert!(slug.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(valid_channel_name(&slug));
    }

    #[test]
    fn manual_url_input_is_lowercased_and_spaces_become_hyphens() {
        assert_eq!(
            normalize_channel_url_input("Project Alpha"),
            "project-alpha"
        );
        assert_eq!(normalize_channel_url_input("A B"), "a-b");
        assert_eq!(normalize_channel_url_input("already-good"), "already-good");
    }

    #[test]
    fn directory_users_exclude_the_current_user_and_sort_by_full_name() {
        let users = vec![
            user("me", "me", "Current", "User", ""),
            user("b", "zulu", "Anna", "Zulu", ""),
            user("a", "alpha", "Bob", "Alpha", ""),
            user("a", "alpha", "Bob", "Alpha", "Bob"),
        ];
        let users = prepare_directory_users(users, Some("me"));
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].id, "b");
        assert_eq!(users[1].id, "a");
        assert_eq!(users[0].full_name(), "Anna Zulu");
        assert_eq!(users[1].full_name(), "Bob Alpha");
    }

    #[test]
    fn directory_results_flag_truncation_from_the_raw_page() {
        let users = (0..=DIRECTORY_PAGE_SIZE)
            .map(|index| {
                user(
                    &format!("u{index}"),
                    &format!("user{index}"),
                    "User",
                    &index.to_string(),
                    "",
                )
            })
            .collect::<Vec<_>>();
        let (prepared, truncated) = directory_results(users, "", None);
        assert!(truncated);
        assert_eq!(prepared.len(), DIRECTORY_PAGE_SIZE);

        let users = (0..DIRECTORY_PAGE_SIZE)
            .map(|index| {
                user(
                    &format!("u{index}"),
                    &format!("user{index}"),
                    "User",
                    &index.to_string(),
                    "",
                )
            })
            .collect::<Vec<_>>();
        let (prepared, truncated) = directory_results(users, "", None);
        assert!(!truncated);
        assert_eq!(prepared.len(), DIRECTORY_PAGE_SIZE);
    }

    #[test]
    fn user_matching_uses_full_name_username_and_nickname() {
        let user = user("u1", "alice", "Alice", "Example", "Ali");
        assert!(user_matches(&user, "alice example"));
        assert!(user_matches(&user, "example alice"));
        assert!(user_matches(&user, "ali"));
        assert!(user_matches(&user, "@alice"));
        assert!(!user_matches(&user, "bob"));
        assert!(user_matches(&user, ""));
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
    fn channel_modal_validates_and_submits_with_enter() {
        let ctx = egui::Context::default();
        let mut draft = ChannelDraft::new();
        draft.display_name = "Project Alpha".to_owned();
        draft.url_name = "project-alpha".to_owned();
        let mut action = None;
        let _ = ctx.run_test_ui(modal_input(), |ctx| {
            action = channel_modal(ctx, &mut draft, "/team/channels/", false, true);
        });
        assert!(matches!(action, Some(CreateChatAction::SubmitChannel)));
    }

    #[test]
    fn channel_modal_generates_a_slug_before_submitting_with_enter() {
        let ctx = egui::Context::default();
        let mut draft = ChannelDraft::new();
        draft.display_name = "Проект Альфа".to_owned();
        let mut action = None;
        let _ = ctx.run_test_ui(modal_input(), |ctx| {
            action = channel_modal(ctx, &mut draft, "/team/channels/", false, true);
        });
        assert!(matches!(action, Some(CreateChatAction::SubmitChannel)));
        assert_eq!(draft.url_name.len(), 32);
        assert!(valid_channel_name(&draft.url_name));
    }

    #[test]
    fn channel_modal_renders_its_fields() {
        let ctx = egui::Context::default();
        let mut draft = ChannelDraft::new();
        let _ = ctx.run_test_ui(modal_input(), |ctx| {
            let _ = channel_modal(ctx, &mut draft, "/team/channels/", false, false);
        });
        let output = ctx.run_test_ui(modal_input(), |ctx| {
            let _ = channel_modal(ctx, &mut draft, "/team/channels/", false, false);
        });
        let mut labels = Vec::new();
        for clipped in &output.shapes {
            collect_labels(&clipped.shape, &mut labels);
        }
        for expected in [
            "Create a channel",
            "Channel name",
            "URL name",
            "Visibility",
            "Public",
            "Private",
            "Create",
            "Cancel",
        ] {
            assert!(
                labels.iter().any(|label| label == expected),
                "missing {expected}: {labels:?}"
            );
        }
    }

    #[test]
    fn direct_modal_starts_the_first_user_with_enter() {
        let ctx = egui::Context::default();
        let mut picker = DirectPicker::new();
        picker.loading = false;
        picker.users = vec![user("u1", "alice", "Alice", "Example", "")];
        let mut images = ImageCache::default();
        let mut presence = crate::state::PresenceState::default();
        let mut action = None;
        let _ = ctx.run_test_ui(modal_input(), |ctx| {
            action = direct_modal(ctx, &mut picker, &mut images, &mut presence, false, true);
        });
        assert!(matches!(
            action,
            Some(CreateChatAction::StartDirect { ref user_id, ref name })
                if user_id == "u1" && name == "Alice Example"
        ));
    }

    #[test]
    fn direct_modal_renders_the_filter_and_people() {
        let ctx = egui::Context::default();
        let mut picker = DirectPicker::new();
        picker.loading = false;
        picker.users = vec![user("u1", "alice", "Alice", "Example", "Ali")];
        let mut images = ImageCache::default();
        let mut presence = crate::state::PresenceState::default();
        let _ = ctx.run_test_ui(modal_input(), |ctx| {
            let _ = direct_modal(ctx, &mut picker, &mut images, &mut presence, false, false);
        });
        let output = ctx.run_test_ui(modal_input(), |ctx| {
            let _ = direct_modal(ctx, &mut picker, &mut images, &mut presence, false, false);
        });
        let mut labels = Vec::new();
        for clipped in &output.shapes {
            collect_labels(&clipped.shape, &mut labels);
        }
        for expected in ["Start a direct message", "Start", "Cancel"] {
            assert!(
                labels.iter().any(|label| label == expected),
                "missing {expected}: {labels:?}"
            );
        }
        assert!(
            labels
                .iter()
                .any(|label| label.contains("Alice Example") && label.contains("@alice")),
            "the person row is missing: {labels:?}"
        );
    }

    #[test]
    fn selection_moves_and_clamps_at_the_edges() {
        assert_eq!(next_selection_index(None, 3, false), Some(0));
        assert_eq!(next_selection_index(None, 3, true), Some(2));
        assert_eq!(next_selection_index(Some(0), 3, false), Some(1));
        assert_eq!(next_selection_index(Some(2), 3, false), Some(2));
        assert_eq!(next_selection_index(Some(0), 3, true), Some(0));
        assert_eq!(next_selection_index(None, 0, false), None);
    }
}
