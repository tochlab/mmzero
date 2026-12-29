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
