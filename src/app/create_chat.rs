use crate::display;
use crate::images::ImageCache;
use crate::mattermost::{ApiError, Channel, MentionUser};
use crate::state::{Action, AppState};
use crate::ui;

use super::App;
use super::events::TaskKind;
use super::navigation::NavigationFilter;
use super::user_directory::{apply_directory_result, poll_directory_search};
use super::user_picker::{
    UserPicker, UserPickerAction, UserPickerConfig, UserPickerKeys, UserPickerRender,
    show_user_picker,
};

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
    picker: UserPicker,
    pending_request: Option<u64>,
    error: Option<String>,
}

impl DirectPicker {
    fn new() -> Self {
        Self {
            picker: UserPicker::new(),
            pending_request: None,
            error: None,
        }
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
        let direct_modal = matches!(&self.overlays.create_chat, Some(CreateChat::Direct(_)));
        self.overlays.create_chat = None;
        self.cancel_task(TaskKind::CreateChannel);
        self.cancel_task(TaskKind::UserDirectory);
        self.requests.create_chat = self.requests.create_chat.wrapping_add(1);
        if direct_modal {
            self.cancel_task(TaskKind::DirectChat);
            self.requests.direct_chat = self.requests.direct_chat.wrapping_add(1);
        }
    }

    pub(super) fn recover_create_chat_after_event_overflow(&mut self) {
        let mut cancel_create_channel = false;
        let mut cancel_direct_chat = false;
        match self.overlays.create_chat.as_mut() {
            Some(CreateChat::Channel(draft)) if draft.submitting => {
                draft.submitting = false;
                draft.request_id = None;
                draft.error = Some(
                    "The channel creation result was lost; check whether the channel exists before trying again"
                        .to_owned(),
                );
                cancel_create_channel = true;
            }
            Some(CreateChat::Direct(picker)) => {
                if picker.picker.search.loading {
                    picker.picker.search.loading = false;
                    picker.picker.search.pending_search = None;
                    picker.picker.search.error =
                        Some("The people search result was lost; try again".to_owned());
                }
                if picker.pending_request.is_some() {
                    picker.pending_request = None;
                    picker.error = Some("The direct chat result was lost; try again".to_owned());
                    cancel_direct_chat = true;
                }
            }
            _ => {}
        }
        if cancel_create_channel {
            self.cancel_task(TaskKind::CreateChannel);
            self.requests.create_chat = self.requests.create_chat.wrapping_add(1);
        }
        if cancel_direct_chat {
            self.cancel_task(TaskKind::DirectChat);
            self.requests.direct_chat = self.requests.direct_chat.wrapping_add(1);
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
                && picker.picker.selected_id() == Some(user_id.as_str())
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
        let selected_team = self.state.selected_team.clone();
        let request = {
            let Some(CreateChat::Direct(picker)) = self.overlays.create_chat.as_mut() else {
                return;
            };
            poll_directory_search(ctx, &mut picker.picker.search, selected_team)
        };
        if let Some((team_id, term)) = request {
            self.start_user_directory_request(team_id, term);
        }
    }

    fn start_user_directory_request(&mut self, team_id: String, term: String) {
        self.requests.directory = self.requests.directory.wrapping_add(1);
        let request_id = self.requests.directory;
        if let Some(CreateChat::Direct(picker)) = &mut self.overlays.create_chat {
            picker.picker.search.generation = request_id;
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
        if request_id != self.requests.create_chat {
            return;
        }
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
                    self.open_channel(channel.id);
                } else {
                    self.state.set_status("Channel created");
                    self.handle_action(Action::RefreshNavigation);
                }
            }
            Err(error) if error.is_unauthorized() => {
                self.end_session(super::SessionEnd::Expired);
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
        let unauthorized = if let Some(CreateChat::Direct(picker)) = &mut self.overlays.create_chat
        {
            if picker.picker.search.generation != request_id {
                return;
            }
            picker.picker.search.loading = false;
            let unauthorized = apply_directory_result(
                &mut picker.picker.search,
                &term,
                result,
                current_user_id.as_deref(),
            );
            if let Some(selected) = picker.picker.selected_id().map(str::to_owned) {
                if let Some(user) = picker
                    .picker
                    .search
                    .users
                    .iter()
                    .find(|user| user.id == selected)
                    .cloned()
                {
                    picker.picker.set_only(user);
                } else {
                    picker.picker.clear_selection();
                }
            }
            unauthorized
        } else if let Some(modal) = &mut self.overlays.add_members {
            if modal.picker.search.generation != request_id {
                return;
            }
            modal.picker.search.loading = false;
            apply_directory_result(
                &mut modal.picker.search,
                &term,
                result,
                current_user_id.as_deref(),
            )
        } else {
            return;
        };
        if unauthorized {
            self.end_session(super::SessionEnd::Expired);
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
    let width = ui::modal_width(ctx, 240.0, 460.0);
    let modal = ui::show_modal(
        ctx,
        "create-channel-modal",
        "Create a channel",
        width,
        |ui| {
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
        },
    );

    if action.is_none() && modal.header_closed && !draft.submitting {
        action = Some(CreateChatAction::Close);
    }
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
    let config = UserPickerConfig {
        modal_id: "create-direct-modal",
        list_id: "direct-people",
        title: "Start a direct message",
        description: "Search for a teammate by name or username.",
        search_hint: "Search people",
        min_width: 240.0,
        max_width: 520.0,
        submit_label: "Start",
        pending_label: "Starting…",
        multi: false,
        pending: picker.pending_request.is_some(),
        close_on_backdrop: false,
        disabled_label: None,
    };
    match show_user_picker(
        ctx,
        &mut picker.picker,
        UserPickerRender {
            images,
            presence,
            load_images: false,
        },
        None,
        &mut picker.error,
        UserPickerKeys { escape, enter },
        &config,
    ) {
        Some(UserPickerAction::Submit) => {
            let user = picker.picker.selected.first()?.clone();
            let name = user.full_name();
            Some(CreateChatAction::StartDirect {
                user_id: user.id,
                name,
            })
        }
        Some(UserPickerAction::Close) => Some(CreateChatAction::Close),
        None => None,
    }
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

#[cfg(test)]
#[path = "../tests/app/create_chat.rs"]
mod tests;
