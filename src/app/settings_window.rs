use crate::certificates::format_timestamp;
#[cfg(not(target_os = "macos"))]
use crate::settings::TrayIconTheme;
use crate::settings::{MAX_FONT_SIZE, MIN_FONT_SIZE, SendShortcut, Theme};
use crate::ui;

use super::App;

impl App {
    pub(super) fn show_settings(&mut self, ctx: &egui::Context) {
        if !self.overlays.settings_open {
            return;
        }
        let mut theme = self.settings.theme;
        let mut font_size = self.settings.font_size;
        let mut send_shortcut = self.settings.send_shortcut;
        let mut tabs_mode = self.settings.tabs_mode;
        let mut unread_on_top = self.settings.unread_on_top;
        let mut hide_join_leave = self.settings.hide_join_leave;
        let mut spell_check = self.settings.spell_check;
        let mut spell_check_language = self.settings.spell_check_language.clone();
        let spellcheck_warning = self.spellcheck_status_warning();
        let spellcheck_languages = self.spellcheck_available_languages();
        let mut show_tray_icon = self.settings.show_tray_icon;
        let mut close_to_tray = self.settings.close_to_tray;
        let mut launch_minimized = self.settings.launch_minimized;
        #[cfg(not(target_os = "macos"))]
        let mut tray_icon_theme = self.settings.tray_icon_theme;
        #[cfg(target_os = "macos")]
        let tray_icon_theme = self.settings.tray_icon_theme;
        let mut notifications_enabled = self.settings.notifications_enabled;
        let mut notifications_show_preview = self.settings.notifications_show_preview;
        let mut notifications_sound = self.settings.notifications_sound;
        let mut notifications_attention = self.settings.notifications_attention;
        let trusted_certificates = self.settings.trusted_certificates.clone();
        let mut remove_trusted_certificate = None;
        let width = (ctx.content_rect().width() - 48.0).clamp(360.0, 640.0);
        let max_body_height = (ctx.content_rect().height() - 72.0).max(200.0);
        let modal = ui::show_modal(ctx, "settings-modal", "Settings", width, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("settings-modal-scroll")
                .auto_shrink([false, true])
                .max_height(max_body_height)
                .show(ui, |ui| {
                    ui.label("Theme");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut theme, Theme::Dark, "Dark");
                        ui.radio_value(&mut theme, Theme::Light, "Light");
                    });
                    ui.add_space(10.0);
                    ui.label("Chat layout");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut tabs_mode, false, "Classic");
                        ui.radio_value(&mut tabs_mode, true, "Tabs");
                    });
                    ui.add_space(10.0);
                    ui.label("Send message with");
                    ui.horizontal_wrapped(|ui| {
                        ui.radio_value(
                            &mut send_shortcut,
                            SendShortcut::Enter,
                            SendShortcut::Enter.label(),
                        );
                        ui.radio_value(
                            &mut send_shortcut,
                            SendShortcut::CtrlEnter,
                            SendShortcut::CtrlEnter.label(),
                        );
                        ui.radio_value(
                            &mut send_shortcut,
                            SendShortcut::ShiftEnter,
                            SendShortcut::ShiftEnter.label(),
                        );
                    });
                    ui.add_space(10.0);
                    ui.checkbox(&mut unread_on_top, "Show unread conversations first")
                        .on_hover_text("Keep unread conversations at the top of the list");
                    ui.add_space(10.0);
                    ui.checkbox(&mut hide_join_leave, "Hide join/leave messages")
                        .on_hover_text(
                            "Hide system messages about members joining, leaving, or being added to or removed from channels and teams",
                        );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut spell_check, "Check spelling").on_hover_text(
                            "Underline misspelled words using the system spell checker",
                        );
                        if spell_check
                            && let Some(warning) = spellcheck_warning.as_deref()
                        {
                            ui.add(egui::Label::new(
                                egui::RichText::new(warning)
                                    .color(ui.visuals().error_fg_color),
                            ));
                        }
                    });
                    if !spellcheck_languages.is_empty() || !spell_check_language.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label("Spell check language");
                            let selected = if spell_check_language.is_empty() {
                                "Follow input language"
                            } else {
                                spell_check_language.as_str()
                            };
                            egui::ComboBox::from_id_salt("spellcheck-language")
                                .selected_text(selected)
                                .show_ui(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("spellcheck-language-list")
                                        .max_height(240.0)
                                        .show(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    spell_check_language.is_empty(),
                                                    "Follow input language",
                                                )
                                                .clicked()
                                            {
                                                spell_check_language.clear();
                                            }
                                            for language in &spellcheck_languages {
                                                if ui
                                                    .selectable_label(
                                                        spell_check_language == *language,
                                                        language,
                                                    )
                                                    .clicked()
                                                {
                                                    spell_check_language = language.clone();
                                                }
                                            }
                                        });
                                });
                        });
                    }
                    ui.add_space(10.0);
                    let (tray_section, show_icon_label, close_label) = if cfg!(target_os = "macos")
                    {
                        (
                            "Menu bar",
                            "Show menu bar icon",
                            "Keep mmzero running in the menu bar when the window is closed",
                        )
                    } else {
                        (
                            "Tray",
                            "Show tray icon",
                            "Keep mmzero running in the tray when the window is closed",
                        )
                    };
                    ui.label(tray_section);
                    ui.checkbox(&mut show_tray_icon, show_icon_label)
                        .on_hover_text("Takes effect after restarting mmzero");
                    ui.add_enabled_ui(show_tray_icon, |ui| {
                        ui.checkbox(&mut close_to_tray, close_label);
                        ui.checkbox(&mut launch_minimized, "Launch minimized")
                            .on_hover_text("Takes effect on the next start");
                    });
                    #[cfg(not(target_os = "macos"))]
                    {
                        ui.add_enabled_ui(show_tray_icon, |ui| {
                            ui.label("Tray icon color");
                            ui.horizontal(|ui| {
                                ui.radio_value(
                                    &mut tray_icon_theme,
                                    TrayIconTheme::System,
                                    TrayIconTheme::System.label(),
                                );
                                ui.radio_value(
                                    &mut tray_icon_theme,
                                    TrayIconTheme::Light,
                                    TrayIconTheme::Light.label(),
                                );
                                ui.radio_value(
                                    &mut tray_icon_theme,
                                    TrayIconTheme::Dark,
                                    TrayIconTheme::Dark.label(),
                                );
                            });
                        });
                    }
                    ui.add_space(10.0);
                    ui.label("Notifications");
                    ui.checkbox(&mut notifications_enabled, "Enable desktop notifications");
                    ui.add_enabled_ui(notifications_enabled, |ui| {
                        ui.checkbox(
                            &mut notifications_show_preview,
                            "Show message text in notifications",
                        );
                        ui.checkbox(&mut notifications_sound, "Play a sound");
                        let attention_label = if cfg!(target_os = "macos") {
                            "Bounce the Dock icon"
                        } else {
                            "Flash the taskbar icon"
                        };
                        ui.checkbox(&mut notifications_attention, attention_label);
                    });
                    ui.add_space(10.0);
                    ui.label("Trusted certificates");
                    if trusted_certificates.is_empty() {
                        ui.small("No server certificates have been accepted.");
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("settings-trusted-certificates-scroll")
                            .auto_shrink([false, true])
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for (index, certificate) in trusted_certificates.iter().enumerate()
                                {
                                    ui.group(|ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            egui::RichText::new(&certificate.origin).strong(),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(
                                                    certificate.formatted_fingerprint(),
                                                )
                                                .monospace()
                                                .small(),
                                            )
                                            .wrap(),
                                        );
                                        ui.small(format!(
                                            "Valid until {}",
                                            format_timestamp(certificate.not_after)
                                        ));
                                        if ui.button("Forget").clicked() {
                                            remove_trusted_certificate = Some(index);
                                        }
                                    });
                                }
                            });
                    }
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
                            egui::Label::new(
                                egui::RichText::new(format!("{:.0}", font_size)).strong(),
                            ),
                        );
                        if ui
                            .add_enabled(font_size < MAX_FONT_SIZE, egui::Button::new("+"))
                            .clicked()
                        {
                            font_size = (font_size + 1.0).min(MAX_FONT_SIZE);
                        }
                    });
                });
        });
        if modal.header_closed || modal.dismissed {
            self.overlays.settings_open = false;
        }
        if theme != self.settings.theme {
            self.set_theme(ctx, theme);
        }
        if (font_size - self.settings.font_size).abs() > f32::EPSILON {
            self.set_font_size(ctx, font_size);
        }
        if send_shortcut != self.settings.send_shortcut {
            self.set_send_shortcut(send_shortcut);
        }
        if tabs_mode != self.settings.tabs_mode {
            self.set_tabs_mode(tabs_mode);
        }
        if unread_on_top != self.settings.unread_on_top {
            self.set_unread_on_top(unread_on_top);
        }
        if hide_join_leave != self.settings.hide_join_leave {
            self.set_hide_join_leave(hide_join_leave);
        }
        if spell_check != self.settings.spell_check {
            self.set_spell_check(spell_check);
        }
        if spell_check_language != self.settings.spell_check_language {
            self.set_spell_check_language(spell_check_language);
        }
        if show_tray_icon != self.settings.show_tray_icon {
            self.set_show_tray_icon(show_tray_icon);
        }
        if close_to_tray != self.settings.close_to_tray {
            self.set_close_to_tray(close_to_tray);
        }
        if launch_minimized != self.settings.launch_minimized {
            self.set_launch_minimized(launch_minimized);
        }
        if tray_icon_theme != self.settings.tray_icon_theme {
            self.set_tray_icon_theme(tray_icon_theme);
        }
        if notifications_enabled != self.settings.notifications_enabled {
            self.set_notifications_enabled(notifications_enabled);
        }
        if notifications_show_preview != self.settings.notifications_show_preview {
            self.set_notifications_show_preview(notifications_show_preview);
        }
        if notifications_sound != self.settings.notifications_sound {
            self.set_notifications_sound(notifications_sound);
        }
        if notifications_attention != self.settings.notifications_attention {
            self.set_notifications_attention(notifications_attention);
        }
        if let Some(index) = remove_trusted_certificate
            && index < self.settings.trusted_certificates.len()
        {
            let removed = self.settings.trusted_certificates.remove(index);
            if let Some(api) = self.state.api.as_ref() {
                api.forget_trusted_certificate(&removed.origin);
            }
            self.persist_settings();
        }
    }
}
