use super::*;

fn test_path(label: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir()
        .join(format!("mmzero-settings-{}-{unique}", std::process::id()))
        .join(label)
}

fn values(url: &str, username: &str, font_size: f32) -> SettingsValues {
    SettingsValues {
        url: url.to_owned(),
        username: username.to_owned(),
        font_size,
        ..SettingsValues::default()
    }
}

#[test]
fn saves_last_connection_and_preserves_unknown_sections() {
    let path = test_path("mmzero.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "[server]\nurl = https://old.example\nusername = old-user\n\n[UI]\nFontSize = 18\n\n[future]\noption = keep-me\n",
    )
    .unwrap();

    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.url, "https://old.example");
    assert_eq!(loaded.values.username, "old-user");
    assert!(loaded.warning.is_none());

    let mut store = loaded.store;
    assert!(
        store
            .save(&values(" https://new.example ", " alice ", 18.0))
            .unwrap()
    );
    let saved = fs::read_to_string(&path).unwrap();
    let mut parsed = Ini::new_cs();
    parsed.read(saved).unwrap();
    assert_eq!(
        parsed.get(SECTION, URL_KEY).as_deref(),
        Some("https://new.example")
    );
    assert_eq!(parsed.get(SECTION, USERNAME_KEY).as_deref(), Some("alice"));
    assert_eq!(parsed.get(UI_SECTION, FONT_SIZE_KEY).as_deref(), Some("18"));
    assert_eq!(parsed.get("future", "option").as_deref(), Some("keep-me"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn last_team_id_round_trips_and_is_omitted_when_empty() {
    let path = test_path("team.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.team_id = " team-7 ".to_owned();
    assert!(store.save(&saved).unwrap());
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.team_id, "team-7");

    let mut store = loaded.store;
    let mut cleared = loaded.values;
    cleared.team_id.clear();
    assert!(store.save(&cleared).unwrap());
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(parsed.get(SECTION, TEAM_ID_KEY), None);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn trusted_certificates_round_trip_and_invalid_json_is_ignored_with_warning() {
    let path = test_path("certificates.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let certificate = TrustedCertificate {
        origin: "https://chat.example.org".to_owned(),
        fingerprint: "ab".repeat(32),
        subject: "CN=chat.example.org #1; Production".to_owned(),
        issuer: "CN=Corporate CA".to_owned(),
        not_before: 1_700_000_000,
        not_after: 1_800_000_000,
    };
    let mut saved = values("https://chat.example.org", "alice", DEFAULT_FONT_SIZE);
    saved.trusted_certificates = vec![certificate.clone()];
    assert!(store.save(&saved).unwrap());

    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.warning.is_none());
    assert_eq!(loaded.values.trusted_certificates, vec![certificate]);

    fs::write(&path, "[TLS]\nTrustedCertificates = not-json\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.values.trusted_certificates.is_empty());
    assert!(loaded.warning.is_some());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn unchanged_values_do_not_rewrite_the_file() {
    let path = test_path("unchanged.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let values = values("https://example.org", "user", 12.0);
    assert!(store.save(&values).unwrap());
    assert!(!store.save(&values).unwrap());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn missing_file_is_normal_and_has_no_last_connection() {
    let loaded = SettingsStore::load_from_path(test_path("missing.ini"));
    assert!(loaded.values.url.is_empty());
    assert_eq!(loaded.values.font_size, DEFAULT_FONT_SIZE);
    assert!(loaded.warning.is_none());
    assert!(loaded.store.path.is_some());
}

#[test]
fn font_size_defaults_to_twelve_and_loads_ini_value() {
    let default_path = test_path("default.ini");
    let loaded = SettingsStore::load_from_path(default_path);
    assert_eq!(loaded.values.font_size, 12.0);

    let path = test_path("custom.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nFontSize = 15.5\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.font_size, 15.5);
    assert!(loaded.warning.is_none());
    let mut store = loaded.store;
    store
        .save(&values("https://example.org", "user", 15.5))
        .unwrap();
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(parsed.get("UI", "FontSize").as_deref(), Some("15.5"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn saves_font_size_in_ui_section_preserving_other_keys() {
    let path = test_path("font.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[other]\nKeep = yes\n").unwrap();
    let mut store = SettingsStore::load_from_path(path.clone()).store;
    store
        .save(&values("https://example.org", "user", 14.0))
        .unwrap();
    let contents = fs::read_to_string(&path).unwrap();
    let mut parsed = Ini::new_cs();
    parsed.read(contents).unwrap();
    assert_eq!(parsed.get("UI", "FontSize").as_deref(), Some("14"));
    assert_eq!(parsed.get("other", "Keep").as_deref(), Some("yes"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn theme_and_window_roundtrip() {
    let path = test_path("extended.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut store = SettingsStore::at_path(path.clone());
    let saved = SettingsValues {
        url: "https://chat.example".to_owned(),
        username: "alice".to_owned(),
        team_id: "team-42".to_owned(),
        trusted_certificates: Vec::new(),
        font_size: 16.0,
        theme: Theme::Light,
        nav_width_percent: DEFAULT_NAV_WIDTH_PERCENT,
        reaction_picker_width: DEFAULT_REACTION_PICKER_WIDTH,
        reaction_picker_height: DEFAULT_REACTION_PICKER_HEIGHT,
        send_shortcut: SendShortcut::Enter,
        unread_only: true,
        unread_on_top: false,
        hide_join_leave: true,
        tabs_mode: true,
        spell_check: false,
        spell_check_language: "ru-RU".to_owned(),
        show_tray_icon: false,
        close_to_tray: false,
        launch_minimized: true,
        tray_icon_theme: TrayIconTheme::Light,
        tray_notice_shown: true,
        notifications_enabled: false,
        notifications_show_preview: false,
        notifications_sound: false,
        notifications_attention: false,
        window: Some(WindowGeometry {
            width: 1280.0,
            height: 800.0,
            x: Some(10.0),
            y: Some(20.0),
            maximized: true,
        }),
    };
    store.save(&saved).unwrap();

    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.team_id, "team-42");
    assert_eq!(loaded.values.theme, Theme::Light);
    assert_eq!(loaded.values.send_shortcut, SendShortcut::Enter);
    assert!(loaded.values.unread_only);
    assert!(!loaded.values.unread_on_top);
    assert!(loaded.values.hide_join_leave);
    assert!(loaded.values.tabs_mode);
    assert!(!loaded.values.spell_check);
    assert_eq!(loaded.values.spell_check_language, "ru-RU");
    assert!(!loaded.values.show_tray_icon);
    assert!(!loaded.values.close_to_tray);
    assert!(loaded.values.launch_minimized);
    assert_eq!(loaded.values.tray_icon_theme, TrayIconTheme::Light);
    assert!(loaded.values.tray_notice_shown);
    assert!(!loaded.values.notifications_enabled);
    assert!(!loaded.values.notifications_show_preview);
    assert!(!loaded.values.notifications_sound);
    assert!(!loaded.values.notifications_attention);
    let window = loaded.values.window.unwrap();
    assert_eq!(window.width, 1280.0);
    assert_eq!(window.height, 800.0);
    assert_eq!(window.x, Some(10.0));
    assert_eq!(window.y, Some(20.0));
    assert!(window.maximized);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_theme_and_window_fall_back_with_warning() {
    let path = test_path("invalid-extended.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "[UI]\nTheme = neon\n\n[Window]\nWidth = 10\nHeight = 10\n",
    )
    .unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.theme, Theme::Dark);
    assert!(loaded.values.window.is_none());
    assert!(loaded.warning.is_some());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn updating_font_size_preserves_server_and_unknown_settings() {
    let path = test_path("font-update.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "[server]\nurl=https://chat.example\nusername=alice\n\n[other]\nkeep=yes\n",
    )
    .unwrap();
    let mut store = SettingsStore::load_from_path(path.clone()).store;
    store
        .save(&values("https://chat.example", "alice", 16.0))
        .unwrap();

    let contents = fs::read_to_string(&path).unwrap();
    let mut parsed = Ini::new_cs();
    parsed.read(contents).unwrap();
    assert_eq!(
        parsed.get("server", "url").as_deref(),
        Some("https://chat.example")
    );
    assert_eq!(parsed.get("server", "username").as_deref(), Some("alice"));
    assert_eq!(parsed.get("UI", "FontSize").as_deref(), Some("16"));
    assert_eq!(parsed.get("other", "keep").as_deref(), Some("yes"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_font_size_falls_back_to_default() {
    let path = test_path("invalid-font.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nFontSize = huge\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.font_size, DEFAULT_FONT_SIZE);
    assert!(loaded.warning.is_some());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn font_size_normalization_clamps_values_and_replaces_nan() {
    assert_eq!(normalize_font_size(5.0), MIN_FONT_SIZE);
    assert_eq!(normalize_font_size(100.0), MAX_FONT_SIZE);
    assert_eq!(normalize_font_size(f32::NAN), DEFAULT_FONT_SIZE);
}

#[test]
fn panel_width_percentages_round_trip() {
    let path = test_path("panel-widths.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.nav_width_percent = 27.5;
    assert!(store.save(&saved).unwrap());

    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.nav_width_percent, 27.5);
    assert!(loaded.warning.is_none());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_panel_width_percent_falls_back_to_default() {
    let path = test_path("invalid-panel-widths.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nNavWidthPercent = 999\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.nav_width_percent, DEFAULT_NAV_WIDTH_PERCENT);
    assert!(loaded.warning.is_some());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn reaction_picker_size_round_trips() {
    let path = test_path("picker-size.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.reaction_picker_width = 333.3;
    saved.reaction_picker_height = 444.4;
    assert!(store.save(&saved).unwrap());

    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.reaction_picker_width, 333.3);
    assert_eq!(loaded.values.reaction_picker_height, 444.4);
    assert!(loaded.warning.is_none());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_reaction_picker_size_falls_back_to_defaults() {
    let path = test_path("invalid-picker-size.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "[UI]\nReactionPickerWidth = wide\nReactionPickerHeight = 10\n",
    )
    .unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(
        loaded.values.reaction_picker_width,
        DEFAULT_REACTION_PICKER_WIDTH
    );
    assert_eq!(
        loaded.values.reaction_picker_height,
        DEFAULT_REACTION_PICKER_HEIGHT
    );
    assert!(loaded.warning.is_some());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn reaction_picker_size_is_clamped_when_saving() {
    assert_eq!(
        normalize_ui_size(
            100.0,
            DEFAULT_REACTION_PICKER_WIDTH,
            MIN_REACTION_PICKER_WIDTH
        ),
        MIN_REACTION_PICKER_WIDTH
    );
    assert_eq!(
        normalize_ui_size(
            100.0,
            DEFAULT_REACTION_PICKER_HEIGHT,
            MIN_REACTION_PICKER_HEIGHT
        ),
        MIN_REACTION_PICKER_HEIGHT
    );
    assert_eq!(
        normalize_ui_size(
            f32::NAN,
            DEFAULT_REACTION_PICKER_WIDTH,
            MIN_REACTION_PICKER_WIDTH
        ),
        DEFAULT_REACTION_PICKER_WIDTH
    );
    assert_eq!(format_number(333.34), "333.3");
}

#[test]
fn send_shortcut_defaults_to_ctrl_enter_and_round_trips() {
    let default_path = test_path("shortcut-default.ini");
    let loaded = SettingsStore::load_from_path(default_path);
    assert_eq!(loaded.values.send_shortcut, SendShortcut::CtrlEnter);

    let path = test_path("shortcut.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.send_shortcut = SendShortcut::ShiftEnter;
    store.save(&saved).unwrap();

    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.send_shortcut, SendShortcut::ShiftEnter);
    assert!(loaded.warning.is_none());

    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed.get(UI_SECTION, SEND_SHORTCUT_KEY).as_deref(),
        Some("shift_enter")
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn send_shortcut_names_parse_and_invalid_values_fall_back_with_warning() {
    assert_eq!(SendShortcut::parse(" Enter "), Some(SendShortcut::Enter));
    assert_eq!(
        SendShortcut::parse("ctrl_enter"),
        Some(SendShortcut::CtrlEnter)
    );
    assert_eq!(
        SendShortcut::parse("SHIFT_ENTER"),
        Some(SendShortcut::ShiftEnter)
    );
    assert_eq!(SendShortcut::parse("cmd_enter"), None);
    assert_eq!(SendShortcut::Enter.label(), "Enter");
    assert_eq!(SendShortcut::ShiftEnter.label(), "Shift+Enter");
    let command_enter = if cfg!(target_os = "macos") {
        "Cmd+Enter"
    } else {
        "Ctrl+Enter"
    };
    assert_eq!(SendShortcut::CtrlEnter.label(), command_enter);

    let path = test_path("invalid-shortcut.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nSendShortcut = cmd_enter\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert_eq!(loaded.values.send_shortcut, SendShortcut::CtrlEnter);
    assert!(loaded.warning.is_some());
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn panel_width_percent_is_clamped_when_saving() {
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.nav_width_percent = 1.0;
    assert_eq!(
        normalize_panel_percent(saved.nav_width_percent, DEFAULT_NAV_WIDTH_PERCENT),
        MIN_PANEL_PERCENT
    );
    assert_eq!(normalize_panel_percent(90.0, 21.0), MAX_PANEL_PERCENT);
    assert_eq!(normalize_panel_percent(f32::NAN, 21.0), 21.0);
    assert_eq!(format_number(27.46), "27.5");
    assert_eq!(format_number(41.0), "41");
}

#[test]
fn xdg_home_is_used_when_absolute_and_home_is_the_fallback() {
    let base = std::env::temp_dir();
    let xdg = base.join("mmzero-test-config");
    let home = base.join("mmzero-test-home");
    assert_eq!(
        config_path_from(Some(xdg.as_os_str()), None).unwrap(),
        xdg.join("mmzero.ini")
    );
    assert_eq!(
        config_path_from(None, Some(home.as_os_str())).unwrap(),
        home.join(".config").join("mmzero.ini")
    );
    assert_eq!(
        config_path_from(
            Some(std::ffi::OsStr::new("relative-config")),
            Some(home.as_os_str())
        )
        .unwrap(),
        home.join(".config").join("mmzero.ini")
    );
    assert!(config_path_from(None, None).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_settings_live_in_application_support() {
    assert_eq!(
        macos_config_path(Some(std::ffi::OsStr::new("/Users/alice"))).unwrap(),
        PathBuf::from("/Users/alice/Library/Application Support/mmzero/mmzero.ini")
    );
    assert!(macos_config_path(None).is_none());
    assert!(macos_config_path(Some(std::ffi::OsStr::new(""))).is_none());
}

#[test]
fn malformed_ini_warns_and_does_not_rewrite_file_on_load() {
    let path = test_path("broken.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "key=value\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.values.url.is_empty());
    assert!(loaded.warning.is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), "key=value\n");

    let mut store = loaded.store;

    assert!(!store.save(&SettingsValues::default()).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "key=value\n");

    assert!(
        store
            .save(&values("https://valid.example", "user", 12.0))
            .unwrap()
    );
    let mut parsed = Ini::new();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed.get(SECTION, URL_KEY).as_deref(),
        Some("https://valid.example")
    );
    assert_eq!(parsed.get("UI", FONT_SIZE_KEY).as_deref(), Some("12"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn damaged_file_is_backed_up_before_replacement() {
    let path = test_path("backup.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "key=value\n").unwrap();

    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.warning.is_some());
    let mut store = loaded.store;
    assert!(
        store
            .save(&values("https://valid.example", "user", 12.0))
            .unwrap()
    );

    let backup = path.with_extension("ini.bak");
    assert_eq!(
        fs::read_to_string(&backup).unwrap(),
        "key=value\n",
        "the damaged file must be preserved as a backup"
    );

    fs::remove_file(&backup).unwrap();
    let reloaded = SettingsStore::load_from_path(path.clone());
    let mut store = reloaded.store;
    assert!(!store.save(&reloaded.values).unwrap());
    assert!(!backup.exists(), "a healthy save must not create a backup");
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn window_geometry_accepts_the_configured_minimum_size() {
    let geometry = WindowGeometry {
        width: 320.0,
        height: 240.0,
        x: Some(0.0),
        y: Some(0.0),
        maximized: false,
    };
    assert!(geometry.is_valid());
    assert!(
        !WindowGeometry {
            width: 319.0,
            ..geometry
        }
        .is_valid()
    );
    assert!(
        !WindowGeometry {
            height: 239.0,
            ..geometry
        }
        .is_valid()
    );
}

#[test]
fn invalid_unread_only_falls_back_to_off() {
    let path = test_path("invalid-unread-only.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nUnreadOnly = maybe\n").unwrap();
    let loaded = SettingsStore::load_from_path(path);
    assert!(!loaded.values.unread_only);
    assert!(loaded.warning.unwrap_or_default().contains("UnreadOnly"));
}

#[test]
fn hide_join_leave_defaults_to_off_and_round_trips() {
    let default_path = test_path("hide-join-leave-default.ini");
    let loaded = SettingsStore::load_from_path(default_path);
    assert!(!loaded.values.hide_join_leave);

    let path = test_path("hide-join-leave.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.hide_join_leave = true;
    assert!(store.save(&saved).unwrap());
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.values.hide_join_leave);
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed.get(UI_SECTION, HIDE_JOIN_LEAVE_KEY).as_deref(),
        Some("true")
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn tabs_mode_defaults_to_classic_and_round_trips() {
    let default_path = test_path("tabs-default.ini");
    let loaded = SettingsStore::load_from_path(default_path);
    assert!(!loaded.values.tabs_mode);

    let path = test_path("tabs-mode.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.tabs_mode = true;
    assert!(store.save(&saved).unwrap());
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.values.tabs_mode);
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(parsed.get(UI_SECTION, TABS_KEY).as_deref(), Some("true"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_tabs_mode_falls_back_to_classic() {
    let path = test_path("invalid-tabs-mode.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nTabs = maybe\n").unwrap();
    let loaded = SettingsStore::load_from_path(path);
    assert!(!loaded.values.tabs_mode);
    assert!(loaded.warning.unwrap_or_default().contains("Tabs"));
}

#[test]
fn spell_check_defaults_on_and_round_trips() {
    let default_path = test_path("spell-check-default.ini");
    let loaded = SettingsStore::load_from_path(default_path);
    assert!(loaded.values.spell_check);
    assert!(loaded.values.spell_check_language.is_empty());

    let path = test_path("spell-check.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.spell_check = false;
    saved.spell_check_language = "ru-RU".to_owned();
    assert!(store.save(&saved).unwrap());
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(!loaded.values.spell_check);
    assert_eq!(loaded.values.spell_check_language, "ru-RU");
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed.get(UI_SECTION, SPELLCHECK_KEY).as_deref(),
        Some("false")
    );
    assert_eq!(
        parsed.get(UI_SECTION, SPELLCHECK_LANGUAGE_KEY).as_deref(),
        Some("ru-RU")
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_spell_check_falls_back_to_on() {
    let path = test_path("invalid-spell-check.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nSpellCheck = maybe\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.values.spell_check);
    assert!(loaded.warning.unwrap_or_default().contains("SpellCheck"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn unread_on_top_defaults_on_and_round_trips() {
    let default_path = test_path("unread-on-top-default.ini");
    let loaded = SettingsStore::load_from_path(default_path);
    assert!(loaded.values.unread_on_top);

    let path = test_path("unread-on-top.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.unread_on_top = false;
    assert!(store.save(&saved).unwrap());
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(!loaded.values.unread_on_top);
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed.get(UI_SECTION, UNREAD_ON_TOP_KEY).as_deref(),
        Some("false")
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_unread_on_top_falls_back_to_on() {
    let path = test_path("invalid-unread-on-top.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nUnreadOnTop = maybe\n").unwrap();
    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.values.unread_on_top);
    assert!(loaded.warning.unwrap_or_default().contains("UnreadOnTop"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_hide_join_leave_falls_back_to_off() {
    let path = test_path("invalid-hide-join-leave.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[UI]\nHideJoinLeave = maybe\n").unwrap();
    let loaded = SettingsStore::load_from_path(path);
    assert!(!loaded.values.hide_join_leave);
    assert!(loaded.warning.unwrap_or_default().contains("HideJoinLeave"));
}

#[test]
fn tray_settings_default_to_a_running_tray() {
    let path = test_path("tray-defaults.ini");
    let loaded = SettingsStore::load_from_path(path);
    assert!(loaded.values.show_tray_icon);
    assert!(loaded.values.close_to_tray);
    assert!(!loaded.values.launch_minimized);
    assert_eq!(loaded.values.tray_icon_theme, TrayIconTheme::System);
    assert!(!loaded.values.tray_notice_shown);
}

#[test]
fn tray_settings_round_trip() {
    let path = test_path("tray-settings.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.show_tray_icon = false;
    saved.close_to_tray = false;
    saved.launch_minimized = true;
    saved.tray_icon_theme = TrayIconTheme::Dark;
    saved.tray_notice_shown = true;
    assert!(store.save(&saved).unwrap());

    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(!loaded.values.show_tray_icon);
    assert!(!loaded.values.close_to_tray);
    assert!(loaded.values.launch_minimized);
    assert_eq!(loaded.values.tray_icon_theme, TrayIconTheme::Dark);
    assert!(loaded.values.tray_notice_shown);
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed.get(UI_SECTION, SHOW_TRAY_ICON_KEY).as_deref(),
        Some("false")
    );
    assert_eq!(
        parsed.get(UI_SECTION, TRAY_ICON_THEME_KEY).as_deref(),
        Some("dark")
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_tray_settings_fall_back_with_a_warning() {
    let path = test_path("invalid-tray.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "[UI]\nShowTrayIcon = maybe\nCloseToTray = sometimes\nTrayIconTheme = neon\n",
    )
    .unwrap();
    let loaded = SettingsStore::load_from_path(path);
    assert!(loaded.values.show_tray_icon);
    assert!(loaded.values.close_to_tray);
    assert_eq!(loaded.values.tray_icon_theme, TrayIconTheme::System);
    let warning = loaded.warning.unwrap_or_default();
    assert!(warning.contains("ShowTrayIcon"));
    assert!(warning.contains("CloseToTray"));
    assert!(warning.contains("TrayIconTheme"));
}

#[test]
fn notifications_default_to_enabled_with_sound_and_preview() {
    let path = test_path("notifications-defaults.ini");
    let loaded = SettingsStore::load_from_path(path);
    assert!(loaded.values.notifications_enabled);
    assert!(loaded.values.notifications_show_preview);
    assert!(loaded.values.notifications_sound);
    assert!(loaded.values.notifications_attention);
}

#[test]
fn notifications_round_trip() {
    let path = test_path("notifications.ini");
    let mut store = SettingsStore::at_path(path.clone());
    let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
    saved.notifications_enabled = false;
    saved.notifications_show_preview = false;
    saved.notifications_sound = false;
    saved.notifications_attention = false;
    assert!(store.save(&saved).unwrap());

    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(!loaded.values.notifications_enabled);
    assert!(!loaded.values.notifications_show_preview);
    assert!(!loaded.values.notifications_sound);
    assert!(!loaded.values.notifications_attention);

    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        parsed
            .get(NOTIFICATIONS_SECTION, NOTIFICATIONS_ENABLED_KEY)
            .as_deref(),
        Some("false")
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn invalid_notification_settings_fall_back_with_a_warning() {
    let path = test_path("invalid-notifications.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "[Notifications]\nEnabled = maybe\nSound = sometimes\n",
    )
    .unwrap();
    let loaded = SettingsStore::load_from_path(path);
    assert!(loaded.values.notifications_enabled);
    assert!(loaded.values.notifications_sound);
    let warning = loaded.warning.unwrap_or_default();
    assert!(warning.contains("Enabled"));
    assert!(warning.contains("Sound"));
}

#[test]
fn tray_icon_theme_names_parse() {
    assert_eq!(
        TrayIconTheme::parse(" System "),
        Some(TrayIconTheme::System)
    );
    assert_eq!(TrayIconTheme::parse("LIGHT"), Some(TrayIconTheme::Light));
    assert_eq!(TrayIconTheme::parse("dark"), Some(TrayIconTheme::Dark));
    assert_eq!(TrayIconTheme::parse("auto"), None);
    assert_eq!(TrayIconTheme::System.label(), "System");
}

#[test]
fn saving_clamps_out_of_range_window_geometry() {
    let path = test_path("clamped.ini");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut store = SettingsStore::at_path(path.clone());
    let saved = SettingsValues {
        url: String::new(),
        username: String::new(),
        team_id: String::new(),
        trusted_certificates: Vec::new(),
        font_size: DEFAULT_FONT_SIZE,
        theme: Theme::Dark,
        nav_width_percent: DEFAULT_NAV_WIDTH_PERCENT,
        reaction_picker_width: DEFAULT_REACTION_PICKER_WIDTH,
        reaction_picker_height: DEFAULT_REACTION_PICKER_HEIGHT,
        send_shortcut: SendShortcut::CtrlEnter,
        unread_only: false,
        unread_on_top: true,
        hide_join_leave: false,
        tabs_mode: false,
        spell_check: true,
        spell_check_language: String::new(),
        show_tray_icon: true,
        close_to_tray: true,
        launch_minimized: false,
        tray_icon_theme: TrayIconTheme::System,
        tray_notice_shown: false,
        notifications_enabled: true,
        notifications_show_preview: true,
        notifications_sound: true,
        notifications_attention: true,
        window: Some(WindowGeometry {
            width: 100.0,
            height: 100.0,
            x: Some(20_000.0),
            y: Some(f32::NAN),
            maximized: false,
        }),
    };
    store.save(&saved).unwrap();

    let loaded = SettingsStore::load_from_path(path.clone());
    assert!(loaded.warning.is_none());
    let window = loaded.values.window.unwrap();
    assert_eq!(window.width, MIN_WINDOW_WIDTH);
    assert_eq!(window.height, MIN_WINDOW_HEIGHT);
    assert_eq!(window.x, Some(MAX_POSITION));
    assert_eq!(window.y, None);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn window_position_bounds_reject_offscreen_coordinates() {
    let geometry = |x: f32| WindowGeometry {
        width: 800.0,
        height: 600.0,
        x: Some(x),
        y: Some(0.0),
        maximized: false,
    };
    assert!(geometry(0.0).is_valid());
    assert!(geometry(-15_000.0).is_valid());
    assert!(!geometry(-20_000.0).is_valid());
    assert!(!geometry(20_000.0).is_valid());
}

#[test]
fn next_geometry_skips_minimized_and_restores_from_maximized() {
    let normal = WindowGeometry {
        width: 800.0,
        height: 600.0,
        x: Some(10.0),
        y: Some(20.0),
        maximized: false,
    };
    let maximized = WindowGeometry {
        width: 1900.0,
        height: 1000.0,
        x: Some(0.0),
        y: Some(0.0),
        maximized: true,
    };

    assert_eq!(next_geometry(Some(normal), maximized, true), Some(normal));
    assert_eq!(next_geometry(None, maximized, true), None);

    let restored = next_geometry(Some(normal), maximized, false);
    assert_eq!(
        restored,
        Some(WindowGeometry {
            maximized: true,
            ..normal
        })
    );
    assert_eq!(
        next_geometry(restored, maximized, false),
        Some(WindowGeometry {
            maximized: true,
            ..normal
        })
    );

    assert_eq!(next_geometry(Some(normal), normal, false), Some(normal));
}

#[test]
fn write_failure_keeps_original_file_unchanged() {
    let path = test_path("directory.ini");
    fs::create_dir_all(&path).unwrap();
    let marker = path.join("do-not-remove");
    fs::write(&marker, "original").unwrap();
    let mut store = SettingsStore::at_path(path.clone());
    assert!(
        store
            .save(&values("https://example.org", "user", 12.0))
            .is_err()
    );
    assert_eq!(fs::read_to_string(marker).unwrap(), "original");
    let _ = fs::remove_dir_all(path);
}

#[cfg(unix)]
#[test]
fn config_file_is_created_with_private_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let path = test_path("private.ini");
    let mut store = SettingsStore::at_path(path.clone());
    store
        .save(&values("https://example.org", "user", 12.0))
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn saves_default_font_size_when_connection_is_saved_before_customizing_ui() {
    let path = test_path("default-font-on-save.ini");
    let mut store = SettingsStore::at_path(path.clone());
    store
        .save(&values("https://example.org", "user", DEFAULT_FONT_SIZE))
        .unwrap();
    let mut parsed = Ini::new_cs();
    parsed.read(fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(parsed.get("UI", "FontSize").as_deref(), Some("12"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}
