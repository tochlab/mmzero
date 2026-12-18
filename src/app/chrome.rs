use crate::custom_status::{is_active, status_text};
use crate::mattermost::PresenceStatus;
use crate::settings::{
    DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE, SendShortcut, Theme, WindowGeometry,
};
use crate::state::NotificationPrefs;
use crate::status::{DND_DURATION_MINUTES, StatusChoice, duration_label, format_until};
use crate::ui;

use super::App;

const UI_ICON_FONT: &[u8] = include_bytes!("../../assets/icons/ui-icons.ttf");
const UI_ICON_FONT_NAME: &str = "mmzero-ui-icons";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuAction {
    SetStatus(StatusChoice),
    OpenCustomStatus,
    Settings,
    About,
    SignOut,
    Quit,
}

pub(super) struct MenuOutcome {
    pub action: Option<MenuAction>,
    pub refresh_status: bool,
}

impl App {
    pub(super) fn show_menu_button(&self, ui: &mut egui::Ui) -> MenuOutcome {
        let mut action = None;
        let mut refresh_status = false;
        let signed_in = self.state.api.is_some();
        let own = &self.state.own_status;
        let updating = own.updating;
        let menu = ui.menu_button("☰", |ui| {
            if signed_in {
                let status_menu = ui.menu_button("Status", |ui| {
                    if ui
                        .add_enabled(
                            !updating,
                            egui::Button::new(menu_check_label(
                                own.presence == PresenceStatus::Online,
                                "Online",
                            )),
                        )
                        .clicked()
                    {
                        action = Some(MenuAction::SetStatus(StatusChoice::Online));
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            !updating,
                            egui::Button::new(menu_check_label(
                                own.presence == PresenceStatus::Away,
                                "Away",
                            )),
                        )
                        .clicked()
                    {
                        action = Some(MenuAction::SetStatus(StatusChoice::Away));
                        ui.close();
                    }
                    let dnd_menu =
                        ui.menu_button(menu_check_label(own.is_dnd(), "Do Not Disturb"), |ui| {
                            if let Some(until) = own.dnd_until() {
                                ui.weak(format_until(until));
                                ui.separator();
                            }
                            if ui
                                .add_enabled(
                                    !updating,
                                    egui::Button::new(menu_check_label(
                                        own.is_dnd() && own.dnd_end_time == 0,
                                        "Don't clear",
                                    )),
                                )
                                .clicked()
                            {
                                action = Some(MenuAction::SetStatus(StatusChoice::Dnd(None)));
                                ui.close();
                            }
                            ui.separator();
                            for minutes in DND_DURATION_MINUTES {
                                if ui
                                    .add_enabled(
                                        !updating,
                                        egui::Button::new(duration_label(minutes)),
                                    )
                                    .clicked()
                                {
                                    action = Some(MenuAction::SetStatus(StatusChoice::Dnd(Some(
                                        minutes,
                                    ))));
                                    ui.close();
                                }
                            }
                        });
                    if dnd_menu.response.clicked() {
                        refresh_status = true;
                    }
                    if let Some(custom) = own
                        .custom_status
                        .as_ref()
                        .filter(|custom| is_active(custom))
                    {
                        let text = status_text(custom);
                        if !text.is_empty() {
                            ui.weak(format!("Custom: {text}"));
                        }
                    }
                    if ui
                        .add_enabled(!updating, egui::Button::new("Set custom status"))
                        .clicked()
                    {
                        action = Some(MenuAction::OpenCustomStatus);
                        ui.close();
                    }
                });
                if status_menu.response.clicked() {
                    refresh_status = true;
                }
                ui.separator();
            }
            if ui.button("Settings").clicked() {
                action = Some(MenuAction::Settings);
                ui.close();
            }
            if ui.button("About").clicked() {
                action = Some(MenuAction::About);
                ui.close();
            }
            if signed_in {
                ui.separator();
                if ui.button("Sign out").clicked() {
                    action = Some(MenuAction::SignOut);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Quit").clicked() {
                action = Some(MenuAction::Quit);
                ui.close();
            }
        });
        if menu.response.clicked() {
            refresh_status = true;
        }
        menu.response.on_hover_text("Menu");
        MenuOutcome {
            action,
            refresh_status,
        }
    }

    pub(super) fn show_login_menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("login-menu-bar")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let outcome = self.show_menu_button(ui);
                    if let Some(action) = outcome.action {
                        self.pending_menu_action = Some(action);
                    }
                    if outcome.refresh_status {
                        self.pending_status_refresh = true;
                    }
                });
            });
    }

    pub(super) fn handle_menu_action(&mut self, ctx: &egui::Context, action: MenuAction) {
        match action {
            MenuAction::SetStatus(choice) => self.apply_status_choice(choice),
            MenuAction::OpenCustomStatus => self.open_custom_status(),
            MenuAction::Settings => self.open_settings(),
            MenuAction::About => self.open_about(),
            MenuAction::SignOut => self.logout(),
            MenuAction::Quit => self.request_quit(ctx),
        }
    }

    pub(super) fn show_status_bar(&mut self, ui: &mut egui::Ui) {
        let (text, color, dismiss) = self.status_notice(ui);
        let text_color = status_bar_text_color(ui.visuals().dark_mode);
        let body_size = ui
            .style()
            .text_styles
            .get(&egui::TextStyle::Body)
            .map(|font| font.size)
            .unwrap_or(DEFAULT_FONT_SIZE);
        let status_size = (body_size * 0.85).max(1.0);
        let line_height = ui.text_style_height(&egui::TextStyle::Body);
        egui::Panel::bottom("status-bar")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ui, |ui| {
                ui.set_height(line_height);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dismiss {
                        let response = ui.add(
                            egui::Label::new(
                                egui::RichText::new("×").size(status_size).color(text_color),
                            )
                            .sense(egui::Sense::click()),
                        );
                        if response.clicked() {
                            self.state.notices.dismiss_error();
                        }
                        response.on_hover_text("Dismiss");
                    }
                    if self.state.is_busy() {
                        ui.add(egui::Spinner::new().size(line_height));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if let Some(text) = text {
                            let rich = if let Some(color) = color {
                                egui::RichText::new(&text).color(color)
                            } else {
                                egui::RichText::new(&text).color(text_color)
                            };
                            let response =
                                ui.add(egui::Label::new(rich.size(status_size)).truncate());
                            if response.hovered() {
                                response.on_hover_text(self.status_hover_text());
                            }
                        }
                    });
                });
            });
    }

    pub(super) fn close_transient_menus(&mut self) {
        self.overlays.profile_card = None;
        self.overlays.thread_menu = None;
        self.overlays.composer_menu = None;
        self.overlays.conversation_menu = None;
        self.overlays.navigation_menu = None;
        self.close_create_chat();
        self.close_add_members();
        self.overlays.emoji_picker = None;
        self.overlays.custom_status = None;
        self.close_image_viewer();
        self.attachment_picker = None;
        self.close_delete_post();
    }

    pub(super) fn open_settings(&mut self) {
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.is_pending())
        {
            return;
        }
        self.close_transient_menus();
        self.overlays.about_open = false;
        self.overlays.settings_open = true;
    }

    pub(super) fn open_about(&mut self) {
        if self
            .overlays
            .delete_post
            .as_ref()
            .is_some_and(|delete| delete.is_pending())
        {
            return;
        }
        self.close_transient_menus();
        self.overlays.settings_open = false;
        self.overlays.about_open = true;
    }

    fn status_notice(&self, ui: &egui::Ui) -> (Option<String>, Option<egui::Color32>, bool) {
        if self.state.notices.is_error() {
            let text = self
                .state
                .notices
                .display()
                .map(|notice| notice.text.clone());
            return (text, Some(ui.visuals().error_fg_color), true);
        }
        if let Some(error) = &self.settings_save_error {
            return (
                Some(error.clone()),
                Some(ui.visuals().error_fg_color),
                false,
            );
        }
        if let Some(notice) = self.state.notices.display() {
            return (Some(notice.text.clone()), None, false);
        }
        if let Some(warning) = &self.settings_warning {
            return (
                Some(warning.clone()),
                Some(ui.visuals().warn_fg_color),
                false,
            );
        }
        (None, None, false)
    }

    fn status_hover_text(&self) -> String {
        let mut parts = Vec::new();
        if let Some(warning) = &self.settings_warning {
            parts.push(warning.clone());
        }
        if let Some(error) = &self.settings_save_error {
            parts.push(error.clone());
        }
        if let Some(history) = self.state.notices.hover_text() {
            parts.push(history);
        }
        parts.join("\n")
    }

    pub(super) fn show_login(&mut self, ui: &mut egui::Ui) {
        let mut login = false;
        let editing = !self.state.is_busy() && self.overlays.untrusted_certificate.is_none();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.heading("Connect to Mattermost");
                ui.add_space(16.0);
                ui.set_max_width(460.0);
                let unsupported_scheme = has_unsupported_scheme(&self.state.server_url);
                if unsupported_scheme {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Only https:// servers are supported.",
                    );
                    ui.add_space(8.0);
                }
                ui.label("Server address");
                let url_response = ui.add_enabled(
                    editing,
                    egui::TextEdit::singleline(&mut self.state.server_url)
                        .hint_text("https://chat.example.org"),
                );
                ui.label("Username");
                let username_response = ui.add_enabled(
                    editing,
                    egui::TextEdit::singleline(&mut self.state.username),
                );
                ui.label("Password");
                let password = ui.add_enabled(
                    editing,
                    egui::TextEdit::singleline(&mut *self.state.password)
                        .id(egui::Id::unique(crate::ui::LOGIN_PASSWORD_ID))
                        .password(true)
                        .hint_text("The password is not saved"),
                );
                if self.focus_login_password {
                    password.request_focus();
                    self.focus_login_password = false;
                }
                ui.add_space(12.0);
                let can_login = login_form_valid(
                    editing,
                    unsupported_scheme,
                    &self.state.server_url,
                    &self.state.username,
                    &self.state.password,
                );
                if ui
                    .add_enabled(can_login, egui::Button::new("Sign in"))
                    .clicked()
                {
                    login = true;
                }
                let enter_pressed = ui.input(|input| input.key_pressed(egui::Key::Enter));
                if enter_pressed {
                    if password.lost_focus() && can_login {
                        login = true;
                    } else if url_response.lost_focus() {
                        if can_login {
                            login = true;
                        } else {
                            username_response.request_focus();
                        }
                    } else if username_response.lost_focus() {
                        if can_login {
                            login = true;
                        } else {
                            password.request_focus();
                        }
                    }
                }
                ui.add_space(8.0);
                ui.small("The password and token are kept in process memory only.");
            });
        });
        if login {
            self.login();
        }
    }

    pub(super) fn persist_settings(&mut self) {
        self.settings.url = self.state.server_url.trim().to_owned();
        self.settings.username = self.state.username.trim().to_owned();
        match self.settings_store.save(&self.settings) {
            Ok(_) => {
                self.settings_save_error = None;

                self.settings_warning = None;
            }
            Err(error) => self.settings_save_error = Some(error),
        }
    }

    pub(super) fn set_font_size(&mut self, ctx: &egui::Context, size: f32) {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        if (self.settings.font_size - size).abs() < f32::EPSILON {
            return;
        }
        self.settings.font_size = size;
        apply_font_size(ctx, size);
        ui::reset_composer_panel_height(ctx);
        ui::reset_status_bar_height(ctx);
        self.persist_settings();
    }

    pub(super) fn set_theme(&mut self, ctx: &egui::Context, theme: Theme) {
        if self.settings.theme == theme {
            return;
        }
        self.settings.theme = theme;
        apply_theme(ctx, theme);
        self.persist_settings();
    }

    pub(super) fn set_send_shortcut(&mut self, shortcut: SendShortcut) {
        if self.settings.send_shortcut == shortcut {
            return;
        }
        self.settings.send_shortcut = shortcut;
        self.persist_settings();
    }

    pub(super) fn set_unread_on_top(&mut self, unread_on_top: bool) {
        if self.settings.unread_on_top == unread_on_top {
            return;
        }
        self.settings.unread_on_top = unread_on_top;
        self.persist_settings();
    }

    pub(super) fn set_hide_join_leave(&mut self, hide: bool) {
        if self.settings.hide_join_leave == hide {
            return;
        }
        self.settings.hide_join_leave = hide;
        self.persist_settings();
    }

    pub(super) fn set_spell_check(&mut self, enabled: bool) {
        if self.settings.spell_check == enabled {
            return;
        }
        self.settings.spell_check = enabled;
        if enabled {
            self.spellcheck.probe();
        } else {
            self.spellcheck.clear();
        }
        self.persist_settings();
    }

    pub(super) fn set_spell_check_language(&mut self, language: String) {
        let language = language.trim().to_owned();
        if self.settings.spell_check_language == language {
            return;
        }
        self.settings.spell_check_language = language;
        let override_language = (!self.settings.spell_check_language.is_empty())
            .then(|| self.settings.spell_check_language.clone());
        self.spellcheck.set_language_override(override_language);
        self.persist_settings();
    }

    pub(super) fn apply_notification_settings(&mut self) {
        self.state.set_notification_prefs(NotificationPrefs {
            enabled: self.settings.notifications_enabled,
            show_preview: self.settings.notifications_show_preview,
            sound: self.settings.notifications_sound,
            attention: self.settings.notifications_attention,
        });
    }

    pub(super) fn set_notifications_enabled(&mut self, enabled: bool) {
        if self.settings.notifications_enabled == enabled {
            return;
        }
        self.settings.notifications_enabled = enabled;
        if !enabled {
            if let Some(worker) = self.notifications.as_ref() {
                worker.clear();
            }
            self.state.clear_pending_notifications();
        }
        self.apply_notification_settings();
        self.persist_settings();
    }

    pub(super) fn set_notifications_show_preview(&mut self, show: bool) {
        if self.settings.notifications_show_preview == show {
            return;
        }
        self.settings.notifications_show_preview = show;
        self.apply_notification_settings();
        self.persist_settings();
    }

    pub(super) fn set_notifications_sound(&mut self, sound: bool) {
        if self.settings.notifications_sound == sound {
            return;
        }
        self.settings.notifications_sound = sound;
        self.apply_notification_settings();
        self.persist_settings();
    }

    pub(super) fn set_notifications_attention(&mut self, attention: bool) {
        if self.settings.notifications_attention == attention {
            return;
        }
        self.settings.notifications_attention = attention;
        self.apply_notification_settings();
        self.persist_settings();
    }

    pub(super) fn set_show_tray_icon(&mut self, show: bool) {
        if self.settings.show_tray_icon == show {
            return;
        }
        self.settings.show_tray_icon = show;
        self.persist_settings();
    }

    pub(super) fn set_close_to_tray(&mut self, close: bool) {
        if self.settings.close_to_tray == close {
            return;
        }
        self.settings.close_to_tray = close;
        self.persist_settings();
    }

    pub(super) fn set_launch_minimized(&mut self, launch: bool) {
        if self.settings.launch_minimized == launch {
            return;
        }
        self.settings.launch_minimized = launch;
        self.persist_settings();
    }

    pub(super) fn set_tray_icon_theme(&mut self, theme: crate::settings::TrayIconTheme) {
        if self.settings.tray_icon_theme == theme {
            return;
        }
        self.settings.tray_icon_theme = theme;
        self.persist_settings();
    }

    pub(super) fn update_window_geometry(&mut self, ctx: &egui::Context) {
        let previous = self.settings.window;
        let geometry = ctx.input(|input| {
            let viewport = input.viewport();
            let inner = viewport.inner_rect?;
            let outer = viewport.outer_rect.unwrap_or(inner);
            let current = WindowGeometry {
                width: inner.width(),
                height: inner.height(),
                x: Some(outer.min.x),
                y: Some(outer.min.y),
                maximized: viewport.maximized.unwrap_or(false),
            };
            crate::settings::next_geometry(previous, current, viewport.minimized == Some(true))
        });
        if let Some(geometry) = geometry {
            self.settings.window = Some(geometry);
        }
    }
}

fn menu_check_label(selected: bool, label: &str) -> String {
    if selected {
        format!("✔ {label}")
    } else {
        label.to_owned()
    }
}

fn status_bar_text_color(dark_mode: bool) -> egui::Color32 {
    if dark_mode {
        egui::Color32::WHITE
    } else {
        egui::Color32::BLACK
    }
}

pub(super) fn apply_theme(ctx: &egui::Context, theme: Theme) {
    let (egui_theme, mut visuals) = match theme {
        Theme::Dark => (egui::Theme::Dark, egui::Visuals::dark()),
        Theme::Light => (egui::Theme::Light, egui::Visuals::light()),
    };
    visuals.window_corner_radius = egui::CornerRadius::same(10);
    visuals.menu_corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(8);
    visuals.selection.bg_fill = if visuals.dark_mode {
        egui::Color32::from_rgb(46, 110, 155)
    } else {
        egui::Color32::from_rgb(218, 238, 250)
    };
    visuals.selection.stroke.color = if visuals.dark_mode {
        egui::Color32::from_rgb(112, 183, 225)
    } else {
        egui::Color32::from_rgb(38, 130, 190)
    };
    visuals.hyperlink_color = egui::Color32::from_rgb(38, 130, 190);

    ctx.set_theme(egui_theme);
    ctx.set_visuals_of(egui_theme, visuals);
    ctx.all_styles_mut(|style| style.url_in_tooltip = true);
}

pub(super) fn install_navigation_fonts(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 5.0);
        style.spacing.button_padding = egui::vec2(8.0, 5.0);
        style.spacing.interact_size.y = style.spacing.interact_size.y.max(30.0);
    });
}

pub(super) fn install_ui_icon_font(ctx: &egui::Context) {
    ctx.set_fonts(ui_icon_font_definitions());
}

fn ui_icon_font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        UI_ICON_FONT_NAME.to_owned(),
        std::sync::Arc::new(
            egui::FontData::from_static(UI_ICON_FONT).tweak(egui::FontTweak {
                scale: 0.9,
                ..Default::default()
            }),
        ),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push(UI_ICON_FONT_NAME.to_owned());
    }
    fonts
}

pub(super) fn apply_font_size(ctx: &egui::Context, size: f32) {
    if !size.is_finite() {
        return;
    }
    let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    ctx.all_styles_mut(|style| {
        let base_size = style
            .text_styles
            .get(&egui::TextStyle::Body)
            .map(|font_id| font_id.size)
            .unwrap_or(DEFAULT_FONT_SIZE);
        if !base_size.is_finite() || base_size <= 0.0 {
            return;
        }
        let scale = size / base_size;
        for font_id in style.text_styles.values_mut() {
            font_id.size *= scale;
        }
    });
}

fn has_unsupported_scheme(url: &str) -> bool {
    let normalized = crate::mattermost::normalize_server_url(url).to_ascii_lowercase();

    let Some(scheme) = normalized.split_once("://").map(|(scheme, _)| scheme) else {
        return false;
    };
    scheme != "https"
}

pub(super) fn should_focus_login_password(url: &str, username: &str) -> bool {
    !url.trim().is_empty() && !username.trim().is_empty()
}

fn login_form_valid(
    editable: bool,
    unsupported_scheme: bool,
    server_url: &str,
    username: &str,
    password: &str,
) -> bool {
    editable
        && !unsupported_scheme
        && !server_url.trim().is_empty()
        && !username.trim().is_empty()
        && !password.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_bar_text_color_contrasts_with_the_theme() {
        assert_eq!(status_bar_text_color(true), egui::Color32::WHITE);
        assert_eq!(status_bar_text_color(false), egui::Color32::BLACK);
    }

    #[test]
    fn apply_theme_overrides_system_theme_preference() {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::Theme::Light);

        apply_theme(&ctx, Theme::Dark);

        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(ctx.global_style().visuals.dark_mode);
        assert_eq!(
            ctx.global_style().visuals.hyperlink_color,
            egui::Color32::from_rgb(38, 130, 190)
        );

        apply_theme(&ctx, Theme::Light);

        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.global_style().visuals.dark_mode);
    }

    #[test]
    fn font_size_is_applied_to_both_theme_styles() {
        let ctx = egui::Context::default();

        apply_font_size(&ctx, 18.0);
        apply_theme(&ctx, Theme::Light);
        apply_font_size(&ctx, 20.0);

        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            assert_eq!(style.text_styles[&egui::TextStyle::Body].size, 20.0);
        }
    }

    #[test]
    fn unsupported_schemes_are_flagged() {
        assert!(has_unsupported_scheme("http://chat.example.org"));
        assert!(has_unsupported_scheme("http://chat.example.org:8065"));
        assert!(has_unsupported_scheme("ftp://chat.example.org"));
        assert!(!has_unsupported_scheme("https://chat.example.org"));
        assert!(!has_unsupported_scheme("chat.example.org"));
        assert!(!has_unsupported_scheme(""));
    }

    #[test]
    fn bundled_ui_icon_font_covers_the_menu_and_code_copy_glyphs() {
        let font_id = egui::FontId::proportional(14.0);
        let options = egui::epaint::text::TextOptions::default();
        let mut fonts = egui::epaint::text::Fonts::new(options, ui_icon_font_definitions());
        assert!(fonts.has_glyphs(&font_id, "☰🗐✔"));

        let mut default_fonts =
            egui::epaint::text::Fonts::new(options, egui::FontDefinitions::default());
        assert!(!default_fonts.has_glyph(&font_id, '🗐'));
    }

    #[test]
    fn password_focus_requires_saved_server_and_username() {
        assert!(should_focus_login_password(
            "https://chat.example.org",
            "alice"
        ));
        assert!(!should_focus_login_password("", "alice"));
        assert!(!should_focus_login_password(
            "https://chat.example.org",
            "  "
        ));
    }

    #[test]
    fn login_form_valid_requires_editable_state_and_all_fields() {
        assert!(login_form_valid(
            true,
            false,
            "https://chat.example.org",
            "alice",
            "secret"
        ));
        assert!(!login_form_valid(
            false,
            false,
            "https://chat.example.org",
            "alice",
            "secret"
        ));
        assert!(!login_form_valid(
            true,
            true,
            "https://chat.example.org",
            "alice",
            "secret"
        ));
        assert!(!login_form_valid(true, false, "  ", "alice", "secret"));
        assert!(!login_form_valid(
            true,
            false,
            "https://chat.example.org",
            "  ",
            "secret"
        ));
        assert!(!login_form_valid(
            true,
            false,
            "https://chat.example.org",
            "alice",
            ""
        ));
    }
}
