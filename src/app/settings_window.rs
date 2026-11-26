use eframe::egui;

use crate::settings::{MAX_FONT_SIZE, MIN_FONT_SIZE, Theme};
use crate::ui;

use super::App;

impl App {
    pub(super) fn show_settings(&mut self, ctx: &egui::Context) {
        if !self.overlays.settings_open {
            return;
        }
        let mut open = true;
        let mut theme = self.settings.theme;
        let mut font_size = self.settings.font_size;
        let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 420.0);
        let modal = egui::Modal::new(egui::Id::unique("settings-modal")).show(ctx, |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            if ui::modal_header(ui, "Settings") {
                open = false;
            }
            ui.label("Theme");
            ui.horizontal(|ui| {
                ui.radio_value(&mut theme, Theme::Dark, "Dark");
                ui.radio_value(&mut theme, Theme::Light, "Light");
            });
            ui.add_space(10.0);
            ui.label("Font size");
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(font_size > MIN_FONT_SIZE, egui::Button::new("−"))
                    .clicked()
                {
                    font_size = (font_size - 1.0).max(MIN_FONT_SIZE);
                }
                ui.add_sized(
                    [36.0, ui.spacing().interact_size.y],
                    egui::Label::new(egui::RichText::new(format!("{:.0}", font_size)).strong()),
                );
                if ui
                    .add_enabled(font_size < MAX_FONT_SIZE, egui::Button::new("+"))
                    .clicked()
                {
                    font_size = (font_size + 1.0).min(MAX_FONT_SIZE);
                }
            });
        });
        if !open || modal.should_close() {
            self.overlays.settings_open = false;
        }
        if theme != self.settings.theme {
            self.set_theme(ctx, theme);
        }
        if (font_size - self.settings.font_size).abs() > f32::EPSILON {
            self.set_font_size(ctx, font_size);
        }
    }
}
