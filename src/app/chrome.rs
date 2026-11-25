use eframe::egui;

use crate::settings::{DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE, Theme, WindowGeometry};

use super::App;
use super::chat::connection_dot;

impl App {
    pub(super) fn show_header(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut toggle_theme = false;
        let mut increase_font = false;
        let mut decrease_font = false;
        let mut logout = false;
        let mut show_about = false;
        egui::Panel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.state.api.is_some() {
                        ui.strong("mmzero");
                        ui.label(env!("CARGO_PKG_VERSION"));
                    }
                    if self.state.api.is_some() {
                        let (symbol, color, tooltip) = connection_dot(
                            ui,
                            self.state.ws_connected,
                            self.state.unread.unread_initialized,
                        );
                        ui.label(egui::RichText::new(symbol).color(color))
                            .on_hover_text(tooltip);
                    }
                    if self.state.is_busy() {
                        ui.spinner();
                    }
                    if let Some(notice) = self.state.notices.display() {
                        let text = notice.text.clone();
                        let is_error = self.state.notices.is_error();
                        let hover = self.state.notices.hover_text().unwrap_or_default();
                        let rich = if is_error {
                            egui::RichText::new(&text).color(ui.visuals().error_fg_color)
                        } else {
                            egui::RichText::new(&text).weak()
                        };
                        ui.add(egui::Label::new(rich).truncate())
                            .on_hover_text(hover);
                        if is_error && ui.small_button("×").on_hover_text("Dismiss").clicked() {
                            self.state.notices.dismiss_error();
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.state.api.is_some() && ui.small_button("Sign out").clicked() {
                            logout = true;
                        }
                        if ui.small_button("A+").clicked()
                            && self.settings.font_size < MAX_FONT_SIZE
                        {
                            increase_font = true;
                        }
                        ui.label(
                            egui::RichText::new(format!("{:.0}", self.settings.font_size)).weak(),
                        );
                        if ui.small_button("A−").clicked()
                            && self.settings.font_size > MIN_FONT_SIZE
                        {
                            decrease_font = true;
                        }
                        let theme_label = match self.settings.theme {
                            Theme::Dark => "☼",
                            Theme::Light => "☾",
                        };
                        if ui.small_button(theme_label).clicked() {
                            toggle_theme = true;
                        }
                        if ui.small_button("About").clicked() {
                            show_about = true;
                        }
                    });
                });
                for warning in [self.settings_warning.as_deref()].into_iter().flatten() {
                    ui.add(
                        egui::Label::new(egui::RichText::new(warning).color(egui::Color32::YELLOW))
                            .truncate(),
                    )
                    .on_hover_text(warning);
                }
                if let Some(error) = self.settings_save_error.as_deref() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(error).color(ui.visuals().error_fg_color),
                        )
                        .truncate(),
                    )
                    .on_hover_text(error);
                }
            });

        if show_about {
            self.profile_card = None;
            self.thread_menu = None;
            self.conversation_menu = None;
            self.navigation_menu = None;
            self.about_open = true;
        }
        if toggle_theme {
            self.toggle_theme(&ctx);
        }
        if decrease_font {
            self.set_font_size(&ctx, self.settings.font_size - 1.0);
        }
        if increase_font {
            self.set_font_size(&ctx, self.settings.font_size + 1.0);
        }
        if logout {
            self.logout();
        }
    }

    pub(super) fn show_login(&mut self, ui: &mut egui::Ui) {
        let mut login = false;
        let editing = !self.state.is_busy();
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
                ui.add_enabled(
                    editing,
                    egui::TextEdit::singleline(&mut self.state.server_url)
                        .hint_text("https://chat.example.org"),
                );
                ui.label("Username");
                ui.add_enabled(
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
                if password.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    && can_login
                {
                    login = true;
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

    fn set_font_size(&mut self, ctx: &egui::Context, size: f32) {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        if (self.settings.font_size - size).abs() < f32::EPSILON {
            return;
        }
        self.settings.font_size = size;
        apply_font_size(ctx, size);
        self.persist_settings();
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.settings.theme = self.settings.theme.toggle();
        apply_theme(ctx, self.settings.theme);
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
    visuals.hyperlink_color = if visuals.dark_mode {
        egui::Color32::from_rgb(112, 183, 225)
    } else {
        egui::Color32::from_rgb(38, 130, 190)
    };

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
    fn apply_theme_overrides_system_theme_preference() {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::Theme::Light);

        apply_theme(&ctx, Theme::Dark);

        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(ctx.global_style().visuals.dark_mode);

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
