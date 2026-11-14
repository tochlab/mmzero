#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use configparser::ini::Ini;

const SECTION: &str = "server";
const URL_KEY: &str = "url";
const USERNAME_KEY: &str = "username";
const TEAM_ID_KEY: &str = "team_id";
const UI_SECTION: &str = "UI";
const FONT_SIZE_KEY: &str = "FontSize";
const THEME_KEY: &str = "Theme";
const FONT_PATH_KEY: &str = "FontPath";
const NAV_WIDTH_KEY: &str = "NavWidthPercent";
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
const MIN_WINDOW_SIZE: f32 = 320.0;
const MAX_WINDOW_SIZE: f32 = 20_000.0;
/// Bounds on a saved window position. Values beyond this are not meaningful
/// screen coordinates (a minimized window on Windows reports a large negative
/// position) and are rejected.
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

    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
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
        (MIN_WINDOW_SIZE..=MAX_WINDOW_SIZE).contains(&self.width)
            && (MIN_WINDOW_SIZE..=MAX_WINDOW_SIZE).contains(&self.height)
            && self
                .x
                .is_none_or(|x| x.is_finite() && (MIN_POSITION..=MAX_POSITION).contains(&x))
            && self
                .y
                .is_none_or(|y| y.is_finite() && (MIN_POSITION..=MAX_POSITION).contains(&y))
    }
}

/// Geometry to remember for the next launch, derived from the live viewport.
///
/// A minimized window reports bogus coordinates (a large negative position on
/// Windows), so its state is skipped. While maximized, the previous
/// non-maximized size and position are kept so restoring the window does not
/// pin it to the maximized size.
pub(crate) fn next_geometry(
    previous: Option<WindowGeometry>,
    current: WindowGeometry,
    minimized: bool,
) -> Option<WindowGeometry> {
    if minimized {
        return previous;
    }
    if current.maximized
        && let Some(restored) = previous.filter(|geometry| !geometry.maximized)
    {
        return Some(WindowGeometry {
            maximized: true,
            ..restored
        });
    }
    Some(current)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsValues {
    pub url: String,
    pub username: String,
    pub team_id: String,
    pub font_size: f32,
    pub theme: Theme,
    pub font_path: Option<String>,
    pub nav_width_percent: f32,
    pub window: Option<WindowGeometry>,
}

impl Default for SettingsValues {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            team_id: String::new(),
            font_size: DEFAULT_FONT_SIZE,
            theme: Theme::Dark,
            font_path: None,
            nav_width_percent: DEFAULT_NAV_WIDTH_PERCENT,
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
    /// Set when the file on disk was damaged; the next save backs it up to
    /// `<path>.bak` before replacing it.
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
                            // Keep the damaged file untouched unless the user
                            // actually changes something (for example by
                            // logging in or switching the theme).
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
                        backup_pending: false,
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
        let font_path = ini
            .get(UI_SECTION, FONT_PATH_KEY)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let nav_width_percent =
            parse_panel_percent(&ini, NAV_WIDTH_KEY, DEFAULT_NAV_WIDTH_PERCENT, &mut warning);
        let window = parse_window(&ini, &mut warning);

        let values = SettingsValues {
            url,
            username,
            team_id,
            font_size: configured_font_size.unwrap_or(DEFAULT_FONT_SIZE),
            theme,
            font_path,
            nav_width_percent,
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

    /// Persists the complete known configuration, preserving unknown sections
    /// and keys. Returns `true` when the file was actually rewritten.
    pub fn save(&mut self, values: &SettingsValues) -> Result<bool, String> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| "Could not determine the settings file path".to_owned())?;
        let normalized = SettingsValues {
            url: values.url.trim().to_owned(),
            username: values.username.trim().to_owned(),
            team_id: values.team_id.trim().to_owned(),
            font_size: normalize_font_size(values.font_size),
            theme: values.theme,
            font_path: values
                .font_path
                .as_deref()
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(str::to_owned),
            nav_width_percent: normalize_panel_percent(
                values.nav_width_percent,
                DEFAULT_NAV_WIDTH_PERCENT,
            ),
            window: values.window,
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
            Some(&format_font_size(normalized.font_size)),
        );
        updated_ini.setstr(UI_SECTION, THEME_KEY, Some(normalized.theme.as_str()));
        updated_ini.setstr(UI_SECTION, FONT_PATH_KEY, normalized.font_path.as_deref());
        updated_ini.setstr(
            UI_SECTION,
            NAV_WIDTH_KEY,
            Some(&format_percent(normalized.nav_width_percent)),
        );
        match normalized.window {
            Some(window) => {
                updated_ini.setstr(WINDOW_SECTION, WIDTH_KEY, Some(&format_float(window.width)));
                updated_ini.setstr(
                    WINDOW_SECTION,
                    HEIGHT_KEY,
                    Some(&format_float(window.height)),
                );
                updated_ini.setstr(WINDOW_SECTION, X_KEY, window.x.map(format_float).as_deref());
                updated_ini.setstr(WINDOW_SECTION, Y_KEY, window.y.map(format_float).as_deref());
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
        // A damaged file is about to be replaced: keep a best-effort copy so
        // the user can recover keys the parser could not read.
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
        maximized: ini.get(WINDOW_SECTION, MAXIMIZED_KEY).is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes"
            )
        }),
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

fn format_float(value: f32) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn format_font_size(size: f32) -> String {
    format_float(size)
}

fn normalize_font_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    } else {
        DEFAULT_FONT_SIZE
    }
}

fn parse_panel_percent(ini: &Ini, key: &str, default: f32, warning: &mut Option<String>) -> f32 {
    let Some(value) = ini.get(UI_SECTION, key) else {
        return default;
    };
    match value.trim().parse::<f32>() {
        Ok(percent)
            if percent.is_finite()
                && (MIN_PANEL_PERCENT..=MAX_PANEL_PERCENT).contains(&percent) =>
        {
            percent
        }
        _ => {
            push_warning(warning, format!("Invalid [UI] {key}; using {default}"));
            default
        }
    }
}

fn normalize_panel_percent(value: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_PANEL_PERCENT, MAX_PANEL_PERCENT)
    } else {
        default
    }
}

fn format_percent(value: f32) -> String {
    format_float((value * 10.0).round() / 10.0)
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
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("mmzero")
            .join("mmzero.ini"));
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

fn write_atomically(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("mmzero.ini"));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut temp_name = file_name.to_os_string();
    temp_name.push(format!(".tmp-{}-{nonce}", std::process::id()));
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
            // Make the rename durable across power loss. Ignore errors: some
            // filesystems do not allow syncing a directory handle.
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
            // std::fs::rename does not replace an existing file on Windows.
            // Fall back to remove+rename; this is not atomic, so the window in
            // which settings can be lost is kept as small as possible.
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
    fn theme_font_path_and_window_roundtrip() {
        let path = test_path("extended.ini");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut store = SettingsStore::at_path(path.clone());
        let saved = SettingsValues {
            url: "https://chat.example".to_owned(),
            username: "alice".to_owned(),
            team_id: "team-42".to_owned(),
            font_size: 16.0,
            theme: Theme::Light,
            font_path: Some("/tmp/font.ttf".to_owned()),
            nav_width_percent: DEFAULT_NAV_WIDTH_PERCENT,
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
        assert_eq!(loaded.values.font_path.as_deref(), Some("/tmp/font.ttf"));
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
    fn panel_width_percent_is_clamped_when_saving() {
        let mut saved = values("https://example.org", "user", DEFAULT_FONT_SIZE);
        saved.nav_width_percent = 1.0;
        assert_eq!(
            normalize_panel_percent(saved.nav_width_percent, DEFAULT_NAV_WIDTH_PERCENT),
            MIN_PANEL_PERCENT
        );
        assert_eq!(normalize_panel_percent(90.0, 21.0), MAX_PANEL_PERCENT);
        assert_eq!(normalize_panel_percent(f32::NAN, 21.0), 21.0);
        assert_eq!(format_percent(27.46), "27.5");
        assert_eq!(format_percent(41.0), "41");
    }

    #[test]
    fn xdg_home_is_used_when_absolute_and_home_is_the_fallback() {
        assert_eq!(
            config_path_from(Some(std::ffi::OsStr::new("/tmp/user-config")), None).unwrap(),
            PathBuf::from("/tmp/user-config/mmzero.ini")
        );
        assert_eq!(
            config_path_from(None, Some(std::ffi::OsStr::new("/home/alice"))).unwrap(),
            PathBuf::from("/home/alice/.config/mmzero.ini")
        );
        assert_eq!(
            config_path_from(
                Some(std::ffi::OsStr::new("relative-config")),
                Some(std::ffi::OsStr::new("/home/alice"))
            )
            .unwrap(),
            PathBuf::from("/home/alice/.config/mmzero.ini")
        );
        assert!(config_path_from(None, None).is_err());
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
        // An exit without user changes must not replace the damaged file.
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
        // A healthy file is never backed up: remove the backup from above and
        // confirm a no-op save does not recreate it.
        fs::remove_file(&backup).unwrap();
        let reloaded = SettingsStore::load_from_path(path.clone());
        let mut store = reloaded.store;
        assert!(!store.save(&reloaded.values).unwrap());
        assert!(!backup.exists(), "a healthy save must not create a backup");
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

        // A minimized window keeps the previous geometry.
        assert_eq!(next_geometry(Some(normal), maximized, true), Some(normal));
        assert_eq!(next_geometry(None, maximized, true), None);

        // While maximized, the non-maximized size and position are remembered.
        assert_eq!(
            next_geometry(Some(normal), maximized, false),
            Some(WindowGeometry {
                maximized: true,
                ..normal
            })
        );

        // A plain resize overwrites the previous geometry.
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
