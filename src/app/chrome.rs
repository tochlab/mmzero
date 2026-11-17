//! Application chrome: header, login form, theme, fonts and window geometry.
//!
//! These are the parts that exist regardless of which conversation is open, and
//! they are the only places that touch `egui` style/visuals globally.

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
                    if self.state.busy {
                        ui.spinner();
                    }
                    if !self.state.status.is_empty() {
                        let status = if self.state.status_is_error {
                            egui::RichText::new(&self.state.status)
                                .color(ui.visuals().error_fg_color)
                        } else {
                            egui::RichText::new(&self.state.status).weak()
                        };
                        ui.add(egui::Label::new(status).truncate())
                            .on_hover_text(&self.state.status);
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
                    });
                });
                for warning in [
                    self.settings_warning.as_deref(),
                    self.font_warning.as_deref(),
                ]
                .into_iter()
                .flatten()
                {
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
        let editing = !self.state.busy;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.heading("Connect to Mattermost");
                ui.add_space(16.0);
                ui.set_max_width(460.0);
                if has_unsupported_scheme(&self.state.server_url) {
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
                    egui::TextEdit::singleline(&mut self.state.password)
                        .id(egui::Id::unique(crate::ui::LOGIN_PASSWORD_ID))
                        .password(true)
                        .hint_text("The password is not saved"),
                );
                ui.add_space(12.0);
                let can_login = !self.state.busy
                    && !self.state.server_url.trim().is_empty()
                    && !has_unsupported_scheme(&self.state.server_url)
                    && !self.state.username.trim().is_empty()
                    && !self.state.password.is_empty();
                if ui
                    .add_enabled(can_login, egui::Button::new("Sign in"))
                    .clicked()
                {
                    login = true;
                }
                if password.has_focus()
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
                // A malformed-file warning is resolved by a successful save.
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
    let mut visuals = match theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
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
    ctx.set_visuals(visuals);
}

pub(super) fn install_navigation_fonts(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 5.0);
    style.spacing.interact_size.y = style.spacing.interact_size.y.max(30.0);
    ctx.set_global_style(style);
}

pub(super) fn apply_font_size(ctx: &egui::Context, size: f32) {
    if !size.is_finite() {
        return;
    }
    let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    let mut style = (*ctx.global_style()).clone();
    let base_size = style
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|font_id| font_id.size)
        .unwrap_or(DEFAULT_FONT_SIZE);
    if base_size <= 0.0 {
        return;
    }
    for font_id in style.text_styles.values_mut() {
        font_id.size = font_id.size * size / base_size;
    }
    ctx.set_global_style(style);
}

pub(super) fn install_custom_font(ctx: &egui::Context, path: &str) -> Result<(), String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("Failed to read font {path}: {error}"))?;
    use read_fonts::TableProvider as _;
    let is_valid_font = read_fonts::FontRef::new(&bytes)
        .map(|font| font.head().is_ok() && font.maxp().is_ok())
        .unwrap_or(false);
    if !is_valid_font {
        return Err(format!(
            "Font file {path} is not a valid TTF/OTF; using the built-in font"
        ));
    }
    let mut fonts = egui::FontDefinitions::default();
    let name = "mmzero-custom".to_owned();
    fonts
        .font_data
        .insert(name.clone(), egui::FontData::from_owned(bytes).into());
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.clone());
    }
    // epaint panics while building the font atlas if a font cannot be parsed.
    // Probe the definition first so a bad FontPath falls back to the bundled
    // fonts instead of crashing the application.
    let probe = fonts.clone();
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut fonts =
            egui::epaint::text::Fonts::new(egui::epaint::text::TextOptions::default(), probe);
        let _ = fonts.with_pixels_per_point(1.0).layout_no_wrap(
            "font validity probe".to_owned(),
            egui::FontId::default(),
            egui::Color32::WHITE,
        );
    }));
    if parsed.is_err() {
        return Err(format!(
            "Font file {path} is not a valid TTF/OTF; using the built-in font"
        ));
    }
    ctx.set_fonts(fonts);
    Ok(())
}

pub(super) fn append_warning(slot: &mut Option<String>, message: String) {
    match slot {
        Some(existing) => {
            existing.push_str("; ");
            existing.push_str(&message);
        }
        None => *slot = Some(message),
    }
}

fn has_unsupported_scheme(url: &str) -> bool {
    let normalized = crate::mattermost::normalize_server_url(url).to_ascii_lowercase();
    // An empty input has no scheme yet: do not nag before the user has typed.
    let Some(scheme) = normalized.split_once("://").map(|(scheme, _)| scheme) else {
        return false;
    };
    scheme != "https"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::TestContextExt;

    #[test]
    fn invalid_custom_font_is_rejected_without_crashing() {
        let path = std::env::temp_dir().join(format!(
            "mmzero-invalid-font-{}-{:?}.ttf",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, b"this is not a font").unwrap();
        let ctx = egui::Context::default();
        ctx.run_test_ui(egui::RawInput::default(), |_| {});
        let result = install_custom_font(&ctx, path.to_str().unwrap());
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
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
}
