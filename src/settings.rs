#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use configparser::ini::Ini;

use crate::certificates::TrustedCertificate;

const TLS_SECTION: &str = "TLS";
const TRUSTED_CERTIFICATES_KEY: &str = "TrustedCertificates";
const SECTION: &str = "server";
const URL_KEY: &str = "url";
const USERNAME_KEY: &str = "username";
const TEAM_ID_KEY: &str = "team_id";
const NOTIFICATIONS_SECTION: &str = "Notifications";
const NOTIFICATIONS_ENABLED_KEY: &str = "Enabled";
const NOTIFICATIONS_SHOW_PREVIEW_KEY: &str = "ShowPreview";
const NOTIFICATIONS_SOUND_KEY: &str = "Sound";
const NOTIFICATIONS_ATTENTION_KEY: &str = "Attention";
const UI_SECTION: &str = "UI";
const FONT_SIZE_KEY: &str = "FontSize";
const THEME_KEY: &str = "Theme";
const NAV_WIDTH_KEY: &str = "NavWidthPercent";
const SEND_SHORTCUT_KEY: &str = "SendShortcut";
const UNREAD_ONLY_KEY: &str = "UnreadOnly";
const UNREAD_ON_TOP_KEY: &str = "UnreadOnTop";
const HIDE_JOIN_LEAVE_KEY: &str = "HideJoinLeave";
const SPELLCHECK_KEY: &str = "SpellCheck";
const SPELLCHECK_LANGUAGE_KEY: &str = "SpellCheckLanguage";
const SHOW_TRAY_ICON_KEY: &str = "ShowTrayIcon";
const CLOSE_TO_TRAY_KEY: &str = "CloseToTray";
const LAUNCH_MINIMIZED_KEY: &str = "LaunchMinimized";
const TRAY_ICON_THEME_KEY: &str = "TrayIconTheme";
const TRAY_NOTICE_SHOWN_KEY: &str = "TrayNoticeShown";
const REACTION_PICKER_WIDTH_KEY: &str = "ReactionPickerWidth";
const REACTION_PICKER_HEIGHT_KEY: &str = "ReactionPickerHeight";
const WINDOW_SECTION: &str = "Window";
const WIDTH_KEY: &str = "Width";
const HEIGHT_KEY: &str = "Height";
const X_KEY: &str = "X";
const Y_KEY: &str = "Y";
const MAXIMIZED_KEY: &str = "Maximized";
pub const DEFAULT_FONT_SIZE: f32 = 12.0;
pub const MIN_FONT_SIZE: f32 = 6.0;
pub const MAX_FONT_SIZE: f32 = 48.0;
pub const MIN_PANEL_PERCENT: f32 = 5.0;
pub const MAX_PANEL_PERCENT: f32 = 65.0;
pub const DEFAULT_NAV_WIDTH_PERCENT: f32 = 21.0;
pub const DEFAULT_REACTION_PICKER_WIDTH: f32 = 400.0;
pub const DEFAULT_REACTION_PICKER_HEIGHT: f32 = 520.0;
pub const MIN_REACTION_PICKER_WIDTH: f32 = 240.0;
pub const MIN_REACTION_PICKER_HEIGHT: f32 = 280.0;
pub const MIN_WINDOW_WIDTH: f32 = 320.0;
pub const MIN_WINDOW_HEIGHT: f32 = 240.0;
const MAX_WINDOW_SIZE: f32 = 20_000.0;

const MIN_POSITION: f32 = -16_000.0;
const MAX_POSITION: f32 = 16_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SendShortcut {
    Enter,
    #[default]
    CtrlEnter,
    ShiftEnter,
}

impl SendShortcut {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::CtrlEnter => "ctrl_enter",
            Self::ShiftEnter => "shift_enter",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "enter" => Some(Self::Enter),
            "ctrl_enter" => Some(Self::CtrlEnter),
            "shift_enter" => Some(Self::ShiftEnter),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Enter => "Enter",
            Self::CtrlEnter => {
                if cfg!(target_os = "macos") {
                    "Cmd+Enter"
                } else {
                    "Ctrl+Enter"
                }
            }
            Self::ShiftEnter => "Shift+Enter",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayIconTheme {
    #[default]
    System,
    Light,
    Dark,
}

impl TrayIconTheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    #[cfg(any(not(target_os = "macos"), test))]
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowGeometry {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
}

impl WindowGeometry {
    fn is_valid(self) -> bool {
        (MIN_WINDOW_WIDTH..=MAX_WINDOW_SIZE).contains(&self.width)
            && (MIN_WINDOW_HEIGHT..=MAX_WINDOW_SIZE).contains(&self.height)
            && self
                .x
                .is_none_or(|x| x.is_finite() && (MIN_POSITION..=MAX_POSITION).contains(&x))
            && self
                .y
                .is_none_or(|y| y.is_finite() && (MIN_POSITION..=MAX_POSITION).contains(&y))
    }

    fn clamped(self) -> Self {
        Self {
            width: clamp_window_size(self.width, MIN_WINDOW_WIDTH),
            height: clamp_window_size(self.height, MIN_WINDOW_HEIGHT),
            x: self.x.and_then(clamp_window_position),
            y: self.y.and_then(clamp_window_position),
            maximized: self.maximized,
        }
    }
}

fn clamp_window_size(value: f32, minimum: f32) -> f32 {
    if value.is_finite() {
        value.clamp(minimum, MAX_WINDOW_SIZE)
    } else {
        minimum
    }
}

fn clamp_window_position(value: f32) -> Option<f32> {
    value
        .is_finite()
        .then(|| value.clamp(MIN_POSITION, MAX_POSITION))
}

pub(crate) fn next_geometry(
    previous: Option<WindowGeometry>,
    current: WindowGeometry,
    minimized: bool,
) -> Option<WindowGeometry> {
    if minimized {
        return previous;
    }
    if current.maximized {
        return Some(match previous {
            Some(previous) => WindowGeometry {
                maximized: true,
                ..previous
            },
            None => current,
        });
    }
    Some(current)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsValues {
    pub url: String,
    pub username: String,
    pub team_id: String,
    pub trusted_certificates: Vec<TrustedCertificate>,
    pub font_size: f32,
    pub theme: Theme,
    pub nav_width_percent: f32,
    pub reaction_picker_width: f32,
    pub reaction_picker_height: f32,
    pub send_shortcut: SendShortcut,
    pub unread_only: bool,
    pub unread_on_top: bool,
    pub hide_join_leave: bool,
    pub spell_check: bool,
    pub spell_check_language: String,
    pub show_tray_icon: bool,
    pub close_to_tray: bool,
    pub launch_minimized: bool,
    pub tray_icon_theme: TrayIconTheme,
    pub tray_notice_shown: bool,
    pub notifications_enabled: bool,
    pub notifications_show_preview: bool,
    pub notifications_sound: bool,
    pub notifications_attention: bool,
    pub window: Option<WindowGeometry>,
}

impl Default for SettingsValues {
    fn default() -> Self {
        Self {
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
            window: None,
        }
    }
}

pub struct LoadedSettings {
    pub store: SettingsStore,
    pub values: SettingsValues,
    pub warning: Option<String>,
}

pub struct SettingsStore {
    path: Option<PathBuf>,
    ini: Ini,
    last_saved: Option<SettingsValues>,

    backup_pending: bool,
}

impl SettingsStore {
    pub fn load() -> LoadedSettings {
        let path = match config_path() {
            Ok(path) => path,
            Err(error) => {
                eprintln!("mmzero settings warning: {error}");
                return LoadedSettings {
                    store: Self {
                        path: None,
                        ini: Ini::new_cs(),
                        last_saved: None,
                        backup_pending: false,
                    },
                    values: SettingsValues::default(),
                    warning: Some(error),
                };
            }
        };
        Self::load_from_path(path)
    }

    #[cfg(test)]
    fn at_path(path: PathBuf) -> Self {
        let mut ini = Ini::new_cs();
        ini.set_default_section("__unsectioned__");
        Self {
            path: Some(path),
            ini,
            last_saved: None,
            backup_pending: false,
        }
    }

    fn load_from_path(path: PathBuf) -> LoadedSettings {
        let mut ini = Ini::new_cs();
        ini.set_default_section("__unsectioned__");
        let mut warning = None;
        match fs::read_to_string(&path) {
            Ok(contents) => {
                let parsed = ini.read(contents);
                let unsectioned_values = ini
                    .get_map_ref()
                    .get("__unsectioned__")
                    .is_some_and(|values| !values.is_empty());
                if let Err(error) = parsed {
                    eprintln!("mmzero settings warning: malformed INI: {error}");
                    return LoadedSettings {
                        store: Self {
                            path: Some(path),
                            ini: Ini::new_cs(),

                            last_saved: Some(SettingsValues::default()),
                            backup_pending: true,
                        },
                        values: SettingsValues::default(),
                        warning: Some(
                            "The settings file is damaged and will be replaced on the next save"
                                .to_owned(),
                        ),
                    };
                }
                if unsectioned_values {
                    eprintln!("mmzero settings warning: keys found outside a section");
                    return LoadedSettings {
                        store: Self {
                            path: Some(path),
                            ini: Ini::new_cs(),
                            last_saved: Some(SettingsValues::default()),
                            backup_pending: true,
                        },
                        values: SettingsValues::default(),
                        warning: Some(
                            "The settings file is damaged: keys must be inside a section"
                                .to_owned(),
                        ),
                    };
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                eprintln!(
                    "mmzero settings warning: unable to read {}: {error}",
                    path.display()
                );
                return LoadedSettings {
                    store: Self {
                        path: Some(path.clone()),
                        ini,
                        last_saved: None,
                        backup_pending: true,
                    },
                    values: SettingsValues::default(),
                    warning: Some(format!(
                        "Could not read settings {}: {error}",
                        path.display()
                    )),
                };
            }
        }

        let url = ini.get(SECTION, URL_KEY).unwrap_or_default();
        let username = ini.get(SECTION, USERNAME_KEY).unwrap_or_default();
        let team_id = ini
            .get(SECTION, TEAM_ID_KEY)
            .map(|value| value.trim().to_owned())
            .unwrap_or_default();
        let configured_font_size = ini
            .get(UI_SECTION, FONT_SIZE_KEY)
            .and_then(|value| value.trim().parse::<f32>().ok())
            .filter(|size| size.is_finite() && (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(size));
        if ini.get(UI_SECTION, FONT_SIZE_KEY).is_some() && configured_font_size.is_none() {
            push_warning(
                &mut warning,
                format!("Invalid [UI] FontSize; using {DEFAULT_FONT_SIZE}"),
            );
        }
        let theme = match ini.get(UI_SECTION, THEME_KEY) {
            Some(value) => match Theme::parse(&value) {
                Some(theme) => theme,
                None => {
                    push_warning(&mut warning, "Invalid [UI] Theme; using dark".to_owned());
                    Theme::Dark
                }
            },
            None => Theme::Dark,
        };
        let nav_width_percent =
            parse_panel_percent(&ini, NAV_WIDTH_KEY, DEFAULT_NAV_WIDTH_PERCENT, &mut warning);
        let reaction_picker_width = parse_ui_size(
            &ini,
            REACTION_PICKER_WIDTH_KEY,
            DEFAULT_REACTION_PICKER_WIDTH,
            MIN_REACTION_PICKER_WIDTH,
            &mut warning,
        );
        let reaction_picker_height = parse_ui_size(
            &ini,
            REACTION_PICKER_HEIGHT_KEY,
            DEFAULT_REACTION_PICKER_HEIGHT,
            MIN_REACTION_PICKER_HEIGHT,
            &mut warning,
        );
        let send_shortcut = match ini.get(UI_SECTION, SEND_SHORTCUT_KEY) {
            Some(value) => match SendShortcut::parse(&value) {
                Some(shortcut) => shortcut,
                None => {
                    push_warning(
                        &mut warning,
                        format!(
                            "Invalid [UI] SendShortcut; using {}",
                            SendShortcut::CtrlEnter.label()
                        ),
                    );
                    SendShortcut::CtrlEnter
                }
            },
            None => SendShortcut::CtrlEnter,
        };
        let unread_only = parse_ui_bool(&ini, UNREAD_ONLY_KEY, &mut warning);
        let unread_on_top = parse_ui_bool_or(&ini, UNREAD_ON_TOP_KEY, true, &mut warning);
        let hide_join_leave = parse_ui_bool(&ini, HIDE_JOIN_LEAVE_KEY, &mut warning);
        let spell_check = parse_ui_bool_or(&ini, SPELLCHECK_KEY, true, &mut warning);
        let spell_check_language = ini
            .get(UI_SECTION, SPELLCHECK_LANGUAGE_KEY)
            .map(|value| value.trim().to_owned())
            .unwrap_or_default();
        let show_tray_icon = parse_ui_bool_or(&ini, SHOW_TRAY_ICON_KEY, true, &mut warning);
        let close_to_tray = parse_ui_bool_or(&ini, CLOSE_TO_TRAY_KEY, true, &mut warning);
        let launch_minimized = parse_ui_bool(&ini, LAUNCH_MINIMIZED_KEY, &mut warning);
        let tray_icon_theme = match ini.get(UI_SECTION, TRAY_ICON_THEME_KEY) {
            Some(value) => match TrayIconTheme::parse(&value) {
                Some(theme) => theme,
                None => {
                    push_warning(
                        &mut warning,
                        "Invalid [UI] TrayIconTheme; using system".to_owned(),
                    );
                    TrayIconTheme::System
                }
            },
            None => TrayIconTheme::System,
        };
        let tray_notice_shown = parse_ui_bool(&ini, TRAY_NOTICE_SHOWN_KEY, &mut warning);
        let notifications_enabled = parse_section_bool_or(
            &ini,
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_ENABLED_KEY,
            true,
            &mut warning,
        );
        let notifications_show_preview = parse_section_bool_or(
            &ini,
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_SHOW_PREVIEW_KEY,
            true,
            &mut warning,
        );
        let notifications_sound = parse_section_bool_or(
            &ini,
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_SOUND_KEY,
            true,
            &mut warning,
        );
        let notifications_attention = parse_section_bool_or(
            &ini,
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_ATTENTION_KEY,
            true,
            &mut warning,
        );
        let trusted_certificates = match ini.get(TLS_SECTION, TRUSTED_CERTIFICATES_KEY) {
            Some(value) => match serde_json::from_str::<Vec<TrustedCertificate>>(&value) {
                Ok(entries) => {
                    let mut valid = Vec::with_capacity(entries.len());
                    let mut dropped = false;
                    for entry in entries {
                        if let Some(entry) = entry.normalized() {
                            TrustedCertificate::upsert(&mut valid, entry);
                        } else {
                            dropped = true;
                        }
                    }
                    if dropped {
                        push_warning(
                            &mut warning,
                            "Invalid entry in [TLS] TrustedCertificates; ignoring it".to_owned(),
                        );
                    }
                    valid
                }
                Err(_) => {
                    push_warning(
                        &mut warning,
                        "Invalid [TLS] TrustedCertificates; ignoring saved certificate decisions"
                            .to_owned(),
                    );
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let window = parse_window(&ini, &mut warning);

        let values = SettingsValues {
            url,
            username,
            team_id,
            trusted_certificates,
            font_size: configured_font_size.unwrap_or(DEFAULT_FONT_SIZE),
            theme,
            nav_width_percent,
            reaction_picker_width,
            reaction_picker_height,
            send_shortcut,
            unread_only,
            unread_on_top,
            hide_join_leave,
            spell_check,
            spell_check_language,
            show_tray_icon,
            close_to_tray,
            launch_minimized,
            tray_icon_theme,
            tray_notice_shown,
            notifications_enabled,
            notifications_show_preview,
            notifications_sound,
            notifications_attention,
            window,
        };
        LoadedSettings {
            store: Self {
                path: Some(path),
                ini,
                last_saved: Some(values.clone()),
                backup_pending: false,
            },
            values,
            warning,
        }
    }

    pub fn save(&mut self, values: &SettingsValues) -> Result<bool, String> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| "Could not determine the settings file path".to_owned())?;
        let mut trusted_certificates = Vec::new();
        for certificate in values.trusted_certificates.iter().cloned() {
            if let Some(certificate) = certificate.normalized() {
                TrustedCertificate::upsert(&mut trusted_certificates, certificate);
            }
        }
        let normalized = SettingsValues {
            url: values.url.trim().to_owned(),
            username: values.username.trim().to_owned(),
            team_id: values.team_id.trim().to_owned(),
            trusted_certificates,
            font_size: normalize_font_size(values.font_size),
            theme: values.theme,
            nav_width_percent: normalize_panel_percent(
                values.nav_width_percent,
                DEFAULT_NAV_WIDTH_PERCENT,
            ),
            reaction_picker_width: normalize_ui_size(
                values.reaction_picker_width,
                DEFAULT_REACTION_PICKER_WIDTH,
                MIN_REACTION_PICKER_WIDTH,
            ),
            reaction_picker_height: normalize_ui_size(
                values.reaction_picker_height,
                DEFAULT_REACTION_PICKER_HEIGHT,
                MIN_REACTION_PICKER_HEIGHT,
            ),
            send_shortcut: values.send_shortcut,
            unread_only: values.unread_only,
            unread_on_top: values.unread_on_top,
            hide_join_leave: values.hide_join_leave,
            spell_check: values.spell_check,
            spell_check_language: values.spell_check_language.trim().to_owned(),
            show_tray_icon: values.show_tray_icon,
            close_to_tray: values.close_to_tray,
            launch_minimized: values.launch_minimized,
            tray_icon_theme: values.tray_icon_theme,
            tray_notice_shown: values.tray_notice_shown,
            notifications_enabled: values.notifications_enabled,
            notifications_show_preview: values.notifications_show_preview,
            notifications_sound: values.notifications_sound,
            notifications_attention: values.notifications_attention,
            window: values.window.map(WindowGeometry::clamped),
        };
        if self.last_saved.as_ref() == Some(&normalized) {
            return Ok(false);
        }
        let mut updated_ini = self.ini.clone();
        updated_ini.setstr(SECTION, URL_KEY, Some(&normalized.url));
        updated_ini.setstr(SECTION, USERNAME_KEY, Some(&normalized.username));
        updated_ini.setstr(
            SECTION,
            TEAM_ID_KEY,
            (!normalized.team_id.is_empty()).then_some(normalized.team_id.as_str()),
        );
        updated_ini.setstr(
            UI_SECTION,
            FONT_SIZE_KEY,
            Some(&normalized.font_size.to_string()),
        );
        updated_ini.setstr(UI_SECTION, THEME_KEY, Some(normalized.theme.as_str()));
        updated_ini.setstr(
            UI_SECTION,
            NAV_WIDTH_KEY,
            Some(&format_number(normalized.nav_width_percent)),
        );
        updated_ini.setstr(
            UI_SECTION,
            REACTION_PICKER_WIDTH_KEY,
            Some(&format_number(normalized.reaction_picker_width)),
        );
        updated_ini.setstr(
            UI_SECTION,
            REACTION_PICKER_HEIGHT_KEY,
            Some(&format_number(normalized.reaction_picker_height)),
        );
        updated_ini.setstr(
            UI_SECTION,
            SEND_SHORTCUT_KEY,
            Some(normalized.send_shortcut.as_str()),
        );
        updated_ini.setstr(
            UI_SECTION,
            UNREAD_ONLY_KEY,
            Some(if normalized.unread_only {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            UNREAD_ON_TOP_KEY,
            Some(if normalized.unread_on_top {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            HIDE_JOIN_LEAVE_KEY,
            Some(if normalized.hide_join_leave {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            SPELLCHECK_KEY,
            Some(if normalized.spell_check {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            SPELLCHECK_LANGUAGE_KEY,
            (!normalized.spell_check_language.is_empty())
                .then_some(normalized.spell_check_language.as_str()),
        );
        updated_ini.setstr(
            UI_SECTION,
            SHOW_TRAY_ICON_KEY,
            Some(if normalized.show_tray_icon {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            CLOSE_TO_TRAY_KEY,
            Some(if normalized.close_to_tray {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            LAUNCH_MINIMIZED_KEY,
            Some(if normalized.launch_minimized {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            UI_SECTION,
            TRAY_ICON_THEME_KEY,
            Some(normalized.tray_icon_theme.as_str()),
        );
        updated_ini.setstr(
            UI_SECTION,
            TRAY_NOTICE_SHOWN_KEY,
            Some(if normalized.tray_notice_shown {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_ENABLED_KEY,
            Some(if normalized.notifications_enabled {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_SHOW_PREVIEW_KEY,
            Some(if normalized.notifications_show_preview {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_SOUND_KEY,
            Some(if normalized.notifications_sound {
                "true"
            } else {
                "false"
            }),
        );
        updated_ini.setstr(
            NOTIFICATIONS_SECTION,
            NOTIFICATIONS_ATTENTION_KEY,
            Some(if normalized.notifications_attention {
                "true"
            } else {
                "false"
            }),
        );
        let trusted_json = (!normalized.trusted_certificates.is_empty()).then(|| {
            serde_json::to_string(&normalized.trusted_certificates)
                .unwrap_or_default()
                .replace('#', "\\u0023")
                .replace(';', "\\u003b")
        });
        updated_ini.setstr(
            TLS_SECTION,
            TRUSTED_CERTIFICATES_KEY,
            trusted_json.as_deref(),
        );
        match normalized.window {
            Some(window) => {
                updated_ini.setstr(WINDOW_SECTION, WIDTH_KEY, Some(&window.width.to_string()));
                updated_ini.setstr(WINDOW_SECTION, HEIGHT_KEY, Some(&window.height.to_string()));
                updated_ini.setstr(
                    WINDOW_SECTION,
                    X_KEY,
                    window.x.map(|value| value.to_string()).as_deref(),
                );
                updated_ini.setstr(
                    WINDOW_SECTION,
                    Y_KEY,
                    window.y.map(|value| value.to_string()).as_deref(),
                );
                updated_ini.setstr(
                    WINDOW_SECTION,
                    MAXIMIZED_KEY,
                    Some(if window.maximized { "true" } else { "false" }),
                );
            }
            None => {
                updated_ini.setstr(WINDOW_SECTION, WIDTH_KEY, None);
                updated_ini.setstr(WINDOW_SECTION, HEIGHT_KEY, None);
                updated_ini.setstr(WINDOW_SECTION, X_KEY, None);
                updated_ini.setstr(WINDOW_SECTION, Y_KEY, None);
                updated_ini.setstr(WINDOW_SECTION, MAXIMIZED_KEY, None);
            }
        }

        let contents = updated_ini.writes();
        if fs::read_to_string(&path).ok().as_deref() == Some(contents.as_str()) {
            self.ini = updated_ini;
            self.last_saved = Some(normalized);
            return Ok(false);
        }

        if self.backup_pending {
            self.backup_pending = false;
            let backup = path.with_extension("ini.bak");
            if let Err(error) = fs::copy(&path, &backup) {
                eprintln!(
                    "mmzero settings warning: could not back up {}: {error}",
                    path.display()
                );
            }
        }
        write_atomically(&path, contents.as_bytes())
            .map_err(|error| format!("Could not save settings {}: {error}", path.display()))?;
        self.ini = updated_ini;
        self.last_saved = Some(normalized);
        Ok(true)
    }
}

fn push_warning(slot: &mut Option<String>, message: String) {
    match slot {
        Some(existing) => {
            existing.push_str("; ");
            existing.push_str(&message);
        }
        None => *slot = Some(message),
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_ui_bool(ini: &Ini, key: &str, warning: &mut Option<String>) -> bool {
    parse_ui_bool_or(ini, key, false, warning)
}

fn parse_ui_bool_or(ini: &Ini, key: &str, default: bool, warning: &mut Option<String>) -> bool {
    parse_section_bool_or(ini, UI_SECTION, key, default, warning)
}

fn parse_section_bool_or(
    ini: &Ini,
    section: &str,
    key: &str,
    default: bool,
    warning: &mut Option<String>,
) -> bool {
    match ini.get(section, key) {
        Some(value) => match parse_bool(&value) {
            Some(flag) => flag,
            None => {
                push_warning(
                    warning,
                    format!(
                        "Invalid [{section}] {key}; using {}",
                        if default { "on" } else { "off" }
                    ),
                );
                default
            }
        },
        None => default,
    }
}

fn parse_window(ini: &Ini, warning: &mut Option<String>) -> Option<WindowGeometry> {
    let width = ini.get(WINDOW_SECTION, WIDTH_KEY);
    let height = ini.get(WINDOW_SECTION, HEIGHT_KEY);
    let (Some(width), Some(height)) = (width, height) else {
        return None;
    };
    let width = width.trim().parse::<f32>().ok();
    let height = height.trim().parse::<f32>().ok();
    let (Some(width), Some(height)) = (width, height) else {
        push_warning(
            warning,
            "Invalid window size in [Window]; using the default size".to_owned(),
        );
        return None;
    };
    let x = ini
        .get(WINDOW_SECTION, X_KEY)
        .and_then(|value| value.trim().parse::<f32>().ok());
    let y = ini
        .get(WINDOW_SECTION, Y_KEY)
        .and_then(|value| value.trim().parse::<f32>().ok());
    let geometry = WindowGeometry {
        width,
        height,
        x,
        y,
        maximized: ini
            .get(WINDOW_SECTION, MAXIMIZED_KEY)
            .and_then(|value| parse_bool(&value))
            .unwrap_or(false),
    };
    if !geometry.is_valid() {
        push_warning(
            warning,
            "Invalid window size in [Window]; using the default size".to_owned(),
        );
        return None;
    }
    Some(geometry)
}

fn normalize_font_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    } else {
        DEFAULT_FONT_SIZE
    }
}

fn parse_ui_number(
    ini: &Ini,
    key: &str,
    default: f32,
    valid: impl Fn(f32) -> bool,
    warning: &mut Option<String>,
) -> f32 {
    let Some(value) = ini.get(UI_SECTION, key) else {
        return default;
    };
    match value.trim().parse::<f32>() {
        Ok(number) if number.is_finite() && valid(number) => number,
        _ => {
            push_warning(warning, format!("Invalid [UI] {key}; using {default}"));
            default
        }
    }
}

fn parse_panel_percent(ini: &Ini, key: &str, default: f32, warning: &mut Option<String>) -> f32 {
    parse_ui_number(
        ini,
        key,
        default,
        |percent| (MIN_PANEL_PERCENT..=MAX_PANEL_PERCENT).contains(&percent),
        warning,
    )
}

fn normalize_panel_percent(value: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_PANEL_PERCENT, MAX_PANEL_PERCENT)
    } else {
        default
    }
}

fn parse_ui_size(
    ini: &Ini,
    key: &str,
    default: f32,
    minimum: f32,
    warning: &mut Option<String>,
) -> f32 {
    parse_ui_number(
        ini,
        key,
        default,
        |size| (minimum..=MAX_WINDOW_SIZE).contains(&size),
        warning,
    )
}

fn normalize_ui_size(value: f32, default: f32, minimum: f32) -> f32 {
    if value.is_finite() {
        (value.clamp(minimum, MAX_WINDOW_SIZE) * 10.0).round() / 10.0
    } else {
        default
    }
}

fn format_number(value: f32) -> String {
    ((value * 10.0).round() / 10.0).to_string()
}

fn config_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("MMZERO_CONFIG")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Ok(path);
    }

    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(appdata).join("mmzero").join("mmzero.ini"));
    }

    #[cfg(target_os = "macos")]
    if let Some(path) = macos_config_path(std::env::var_os("HOME").as_deref()) {
        return Ok(path);
    }

    config_path_from(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

fn config_path_from(
    xdg_config_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, String> {
    if let Some(xdg_config_home) = xdg_config_home.filter(|value| !value.is_empty()) {
        let path = PathBuf::from(xdg_config_home);
        if path.is_absolute() {
            return Ok(path.join("mmzero.ini"));
        }
    }

    let home = home.filter(|value| !value.is_empty()).ok_or_else(|| {
        "Neither a valid XDG_CONFIG_HOME nor HOME is set; settings will not be saved".to_owned()
    })?;
    Ok(PathBuf::from(home).join(".config").join("mmzero.ini"))
}

#[cfg(target_os = "macos")]
fn macos_config_path(home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let home = home.filter(|value| !value.is_empty())?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("mmzero")
            .join("mmzero.ini"),
    )
}

fn write_atomically(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("mmzero.ini"));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut temp_name = file_name.to_os_string();
    temp_name.push(format!(".tmp-{}-{nonce}-{seq}", std::process::id()));
    let temp_path = parent.join(temp_name);

    let write_result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp_path)?;
        file.write_all(contents)?;
        file.sync_all()?;
        replace_file(&temp_path, path)?;
        #[cfg(unix)]
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result
}

#[cfg(windows)]
fn replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    match fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(error) => {
            if target.exists() {
                fs::remove_file(target)?;
                fs::rename(source, target)
            } else {
                Err(error)
            }
        }
    }
}

#[cfg(not(windows))]
fn replace_file(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::rename(source, target)
}

#[cfg(test)]
mod tests {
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
}
