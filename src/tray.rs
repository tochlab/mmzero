use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use crate::icon_shape::{self, Badge};
use crate::mattermost::PresenceStatus;
use crate::settings::TrayIconTheme;
use crate::state::{TrayBadge, TrayStatus};
#[cfg(target_os = "linux")]
use crate::status::DND_DURATION_MINUTES;
use crate::status::{StatusChoice, duration_label, format_until};

#[cfg(any(windows, target_os = "macos"))]
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[cfg(windows)]
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

#[cfg(target_os = "macos")]
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::{Accelerator, Code, Modifiers as MenuModifiers},
};

#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_TOGGLE_ID: &str = "mmzero-tray-toggle";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_NOTIFICATIONS_ID: &str = "mmzero-tray-notifications";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_SETTINGS_ID: &str = "mmzero-tray-settings";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_QUIT_ID: &str = "mmzero-tray-quit";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_ONLINE_ID: &str = "mmzero-tray-status-online";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_AWAY_ID: &str = "mmzero-tray-status-away";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_DND_FOREVER_ID: &str = "mmzero-tray-status-dnd-forever";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_DND_30_ID: &str = "mmzero-tray-status-dnd-30";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_DND_60_ID: &str = "mmzero-tray-status-dnd-60";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_DND_120_ID: &str = "mmzero-tray-status-dnd-120";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_DND_240_ID: &str = "mmzero-tray-status-dnd-240";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_DND_480_ID: &str = "mmzero-tray-status-dnd-480";
#[cfg(any(windows, target_os = "macos"))]
const TRAY_MENU_STATUS_CUSTOM_ID: &str = "mmzero-tray-status-custom";

#[cfg(target_os = "macos")]
const APP_MENU_CLOSE_ID: &str = "mmzero-app-close";
#[cfg(target_os = "macos")]
const APP_MENU_SETTINGS_ID: &str = "mmzero-app-settings";
#[cfg(target_os = "macos")]
const APP_MENU_ABOUT_ID: &str = "mmzero-app-about";
#[cfg(target_os = "macos")]
const APP_MENU_QUIT_ID: &str = "mmzero-app-quit";

const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(400);

#[derive(Debug, Default)]
struct Requests {
    toggle: AtomicBool,
    notifications: AtomicBool,
    quit: AtomicBool,
    hide: AtomicBool,
    settings: AtomicBool,
    about: AtomicBool,
    status_refresh: AtomicBool,
    status_action: Mutex<Option<TrayStatusAction>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayStatusAction {
    Set(StatusChoice),
    OpenCustomStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrayOwnStatus {
    pub signed_in: bool,
    pub presence: PresenceStatus,
    pub dnd_end_time: i64,
    pub updating: bool,
}

impl Default for TrayOwnStatus {
    fn default() -> Self {
        Self {
            signed_in: false,
            presence: PresenceStatus::Unknown,
            dnd_end_time: 0,
            updating: false,
        }
    }
}

impl TrayOwnStatus {
    fn is_dnd(self) -> bool {
        self.signed_in && self.presence == PresenceStatus::Dnd
    }

    fn dnd_label(self) -> String {
        let base = if self.is_dnd() {
            "✓ Do Not Disturb"
        } else {
            "Do Not Disturb"
        };
        match self.dnd_until() {
            Some(until) => format!("{base} ({until})"),
            None => base.to_owned(),
        }
    }

    fn dnd_until(self) -> Option<String> {
        self.is_dnd()
            .then(|| (self.dnd_end_time > 0).then(|| format_until(self.dnd_end_time)))
            .flatten()
    }

    fn enabled(self) -> bool {
        self.signed_in && !self.updating
    }
}

impl Requests {
    fn set_status_action(&self, action: TrayStatusAction) {
        *self
            .status_action
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(action);
    }
}

#[cfg(any(windows, target_os = "macos"))]
struct NativeStatusMenu {
    submenu: Submenu,
    online: CheckMenuItem,
    away: CheckMenuItem,
    dnd: Submenu,
    dnd_items: Vec<(CheckMenuItem, TrayStatusAction)>,
    custom: MenuItem,
}

#[cfg(any(windows, target_os = "macos"))]
impl NativeStatusMenu {
    fn new() -> Self {
        let online =
            CheckMenuItem::with_id(TRAY_MENU_STATUS_ONLINE_ID, "Online", false, false, None);
        let away = CheckMenuItem::with_id(TRAY_MENU_STATUS_AWAY_ID, "Away", false, false, None);
        let dnd_items = vec![
            (
                CheckMenuItem::with_id(
                    TRAY_MENU_STATUS_DND_FOREVER_ID,
                    "Don't clear",
                    false,
                    false,
                    None,
                ),
                TrayStatusAction::Set(StatusChoice::Dnd(None)),
            ),
            (
                CheckMenuItem::with_id(
                    TRAY_MENU_STATUS_DND_30_ID,
                    duration_label(30),
                    false,
                    false,
                    None,
                ),
                TrayStatusAction::Set(StatusChoice::Dnd(Some(30))),
            ),
            (
                CheckMenuItem::with_id(
                    TRAY_MENU_STATUS_DND_60_ID,
                    duration_label(60),
                    false,
                    false,
                    None,
                ),
                TrayStatusAction::Set(StatusChoice::Dnd(Some(60))),
            ),
            (
                CheckMenuItem::with_id(
                    TRAY_MENU_STATUS_DND_120_ID,
                    duration_label(120),
                    false,
                    false,
                    None,
                ),
                TrayStatusAction::Set(StatusChoice::Dnd(Some(120))),
            ),
            (
                CheckMenuItem::with_id(
                    TRAY_MENU_STATUS_DND_240_ID,
                    duration_label(240),
                    false,
                    false,
                    None,
                ),
                TrayStatusAction::Set(StatusChoice::Dnd(Some(240))),
            ),
            (
                CheckMenuItem::with_id(
                    TRAY_MENU_STATUS_DND_480_ID,
                    duration_label(480),
                    false,
                    false,
                    None,
                ),
                TrayStatusAction::Set(StatusChoice::Dnd(Some(480))),
            ),
        ];
        let dnd = Submenu::new("Do Not Disturb", false);
        let custom =
            MenuItem::with_id(TRAY_MENU_STATUS_CUSTOM_ID, "Set custom status", false, None);
        let submenu = Submenu::new("Status", false);
        Self {
            submenu,
            online,
            away,
            dnd,
            dnd_items,
            custom,
        }
    }

    fn build(&self) {
        if let Err(error) = self.submenu.append_items(&[
            &self.online,
            &self.away,
            &self.dnd,
            &PredefinedMenuItem::separator(),
            &self.custom,
        ]) {
            eprintln!("mmzero tray warning: failed to add status menu items: {error}");
        }
        if self.dnd_items.is_empty() {
            return;
        }
        if let Err(error) = self.dnd.append_items(&[
            &self.dnd_items[0].0,
            &PredefinedMenuItem::separator(),
            &self.dnd_items[1].0,
            &self.dnd_items[2].0,
            &self.dnd_items[3].0,
            &self.dnd_items[4].0,
            &self.dnd_items[5].0,
        ]) {
            eprintln!("mmzero tray warning: failed to add DND menu items: {error}");
        }
    }

    fn update(&self, own: TrayOwnStatus) {
        let enabled = own.enabled();
        self.submenu.set_enabled(own.signed_in);
        self.online.set_enabled(enabled);
        self.away.set_enabled(enabled);
        self.dnd.set_enabled(own.signed_in);
        self.custom.set_enabled(enabled);
        self.online
            .set_checked(own.signed_in && own.presence == PresenceStatus::Online);
        self.away
            .set_checked(own.signed_in && own.presence == PresenceStatus::Away);
        self.dnd.set_text(own.dnd_label());
        for (item, action) in &self.dnd_items {
            item.set_enabled(enabled);
            let checked = matches!(action, TrayStatusAction::Set(StatusChoice::Dnd(None)))
                && own.is_dnd()
                && own.dnd_end_time == 0;
            item.set_checked(checked);
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn native_status_action(id: &str) -> Option<TrayStatusAction> {
    Some(match id {
        TRAY_MENU_STATUS_ONLINE_ID => TrayStatusAction::Set(StatusChoice::Online),
        TRAY_MENU_STATUS_AWAY_ID => TrayStatusAction::Set(StatusChoice::Away),
        TRAY_MENU_STATUS_DND_FOREVER_ID => TrayStatusAction::Set(StatusChoice::Dnd(None)),
        TRAY_MENU_STATUS_DND_30_ID => TrayStatusAction::Set(StatusChoice::Dnd(Some(30))),
        TRAY_MENU_STATUS_DND_60_ID => TrayStatusAction::Set(StatusChoice::Dnd(Some(60))),
        TRAY_MENU_STATUS_DND_120_ID => TrayStatusAction::Set(StatusChoice::Dnd(Some(120))),
        TRAY_MENU_STATUS_DND_240_ID => TrayStatusAction::Set(StatusChoice::Dnd(Some(240))),
        TRAY_MENU_STATUS_DND_480_ID => TrayStatusAction::Set(StatusChoice::Dnd(Some(480))),
        TRAY_MENU_STATUS_CUSTOM_ID => TrayStatusAction::OpenCustomStatus,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrayIconKey {
    badge: Option<Badge>,
    muted: bool,
    light_glyph: bool,
}

impl TrayIconKey {
    fn from_status(status: TrayStatus, theme: TrayIconTheme, dark: bool) -> Self {
        Self {
            badge: icon_badge(status),
            muted: status.muted,
            light_glyph: match theme {
                TrayIconTheme::Light => true,
                TrayIconTheme::Dark => false,
                TrayIconTheme::System => dark,
            },
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, Default)]
struct TrayViewState {
    status: TrayStatus,
    active: bool,
    notifications: bool,
    own_status: TrayOwnStatus,
    theme: TrayIconTheme,
    dark: bool,
}

#[cfg(windows)]
pub struct SystemTray {
    _icon: TrayIcon,
    toggle_item: MenuItem,
    notifications_item: MenuItem,
    status_menu: NativeStatusMenu,
    requests: Arc<Requests>,
    active: bool,
    notifications: bool,
    own_status: TrayOwnStatus,
    icon_key: TrayIconKey,
    last_status: TrayStatus,
    tooltip: String,
}

#[cfg(windows)]
impl SystemTray {
    pub fn new(
        ctx: egui::Context,
        _runtime: &tokio::runtime::Handle,
        show_icon: bool,
    ) -> Option<Self> {
        if !show_icon {
            return None;
        }
        let requests = Arc::new(Requests::default());

        let toggle_item = MenuItem::with_id(TRAY_MENU_TOGGLE_ID, "Open mmzero", true, None);
        let notifications_item = MenuItem::with_id(
            TRAY_MENU_NOTIFICATIONS_ID,
            notifications_label(true),
            true,
            None,
        );
        let settings_item = MenuItem::with_id(TRAY_MENU_SETTINGS_ID, "Settings…", true, None);
        let quit_item = MenuItem::with_id(TRAY_MENU_QUIT_ID, "Quit mmzero", true, None);
        let status_menu = NativeStatusMenu::new();
        status_menu.build();
        let menu = Menu::new();
        if let Err(error) = menu.append_items(&[
            &toggle_item,
            &status_menu.submenu,
            &notifications_item,
            &PredefinedMenuItem::separator(),
            &settings_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ]) {
            eprintln!("mmzero tray warning: failed to build the tray menu: {error}");
            return None;
        }

        let icon_key = TrayIconKey {
            badge: None,
            muted: false,
            light_glyph: true,
        };
        let icon = match TrayIconBuilder::new()
            .with_tooltip("mmzero")
            .with_icon(app_icon(icon_key))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
        {
            Ok(icon) => icon,
            Err(error) => {
                eprintln!("mmzero tray warning: failed to create the system tray icon: {error}");
                return None;
            }
        };
        let icon_id = icon.id().clone();

        let last_click = Arc::new(Mutex::new(None));
        let toggle_requested = requests.clone();
        let repaint_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: tray_icon::TrayIconEvent| {
            if event.id() != &icon_id
                || !matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                )
            {
                return;
            }
            let now = Instant::now();
            let mut last_click = last_click.lock().unwrap_or_else(|error| error.into_inner());
            if last_click
                .is_some_and(|last: Instant| now.duration_since(last) < DOUBLE_CLICK_INTERVAL)
            {
                return;
            }
            *last_click = Some(now);
            toggle_requested.toggle.store(true, Ordering::Release);
            repaint_ctx.request_repaint();
        }));

        let menu_requests = requests.clone();
        let repaint_ctx = ctx;
        MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
            if let Some(action) = native_status_action(event.id.0.as_str()) {
                menu_requests.set_status_action(action);
                repaint_ctx.request_repaint();
                return;
            }
            let flag = match event.id.0.as_str() {
                TRAY_MENU_TOGGLE_ID => &menu_requests.toggle,
                TRAY_MENU_NOTIFICATIONS_ID => &menu_requests.notifications,
                TRAY_MENU_SETTINGS_ID => &menu_requests.settings,
                TRAY_MENU_QUIT_ID => &menu_requests.quit,
                _ => return,
            };
            flag.store(true, Ordering::Release);
            repaint_ctx.request_repaint();
        }));

        Some(Self {
            _icon: icon,
            toggle_item,
            notifications_item,
            status_menu,
            requests,
            active: false,
            notifications: true,
            own_status: TrayOwnStatus::default(),
            icon_key,
            last_status: TrayStatus::default(),
            tooltip: "mmzero".to_owned(),
        })
    }

    pub fn is_available(&self) -> bool {
        true
    }

    pub fn set_notifications_enabled(&mut self, enabled: bool) {
        if self.notifications == enabled {
            return;
        }
        self.notifications = enabled;
        self.notifications_item
            .set_text(notifications_label(enabled));
    }

    pub fn set_status(&mut self, status: TrayStatus, theme: TrayIconTheme, dark: bool) {
        let status_changed = status != self.last_status;
        self.last_status = status;
        let key = TrayIconKey::from_status(status, theme, dark);
        if key != self.icon_key {
            self.icon_key = key;
            if let Err(error) = self._icon.set_icon(Some(app_icon(key))) {
                eprintln!("mmzero tray warning: failed to update the system tray icon: {error}");
            }
        }
        if !status_changed {
            return;
        }
        let tooltip = status.tooltip();
        if tooltip != self.tooltip {
            self.tooltip = tooltip;
            if let Err(error) = self._icon.set_tooltip(Some(self.tooltip.as_str())) {
                eprintln!("mmzero tray warning: failed to update the tooltip: {error}");
            }
        }
    }

    pub fn set_window_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.toggle_item.set_text(toggle_label(active));
    }

    pub fn set_own_status(&mut self, own: TrayOwnStatus) {
        if self.own_status == own {
            return;
        }
        self.own_status = own;
        self.status_menu.update(own);
    }
}

#[cfg(target_os = "macos")]
pub struct SystemTray {
    _icon: TrayIcon,
    _menu: Menu,
    toggle_item: MenuItem,
    notifications_item: MenuItem,
    status_menu: NativeStatusMenu,
    requests: Arc<Requests>,
    active: bool,
    notifications: bool,
    own_status: TrayOwnStatus,
    icon_key: TrayIconKey,
    last_status: TrayStatus,
    tooltip: String,
    icon_visible: bool,
}

#[cfg(target_os = "macos")]
impl SystemTray {
    pub fn new(
        ctx: egui::Context,
        _runtime: &tokio::runtime::Handle,
        show_icon: bool,
    ) -> Option<Self> {
        let requests = Arc::new(Requests::default());

        let about_item = MenuItem::with_id(APP_MENU_ABOUT_ID, "About mmzero", true, None);
        let settings_item = MenuItem::with_id(
            APP_MENU_SETTINGS_ID,
            "Settings…",
            true,
            Some(Accelerator::new(Some(MenuModifiers::SUPER), Code::Comma)),
        );
        let quit_item = MenuItem::with_id(
            APP_MENU_QUIT_ID,
            "Quit mmzero",
            true,
            Some(Accelerator::new(Some(MenuModifiers::SUPER), Code::KeyQ)),
        );
        let close_item = MenuItem::with_id(
            APP_MENU_CLOSE_ID,
            "Close Window",
            true,
            Some(Accelerator::new(Some(MenuModifiers::SUPER), Code::KeyW)),
        );
        let toggle_item = MenuItem::with_id(TRAY_MENU_TOGGLE_ID, "Open mmzero", true, None);
        let notifications_item = MenuItem::with_id(
            TRAY_MENU_NOTIFICATIONS_ID,
            notifications_label(true),
            true,
            None,
        );
        let tray_settings_item = MenuItem::with_id(TRAY_MENU_SETTINGS_ID, "Settings…", true, None);
        let tray_quit_item = MenuItem::with_id(TRAY_MENU_QUIT_ID, "Quit mmzero", true, None);

        let app_menu = Submenu::new("mmzero", true);
        let window_menu = Submenu::new("Window", true);
        let tray_menu = Menu::new();
        let menu = Menu::new();
        let status_menu = NativeStatusMenu::new();
        status_menu.build();
        let built = app_menu
            .append_items(&[
                &about_item,
                &PredefinedMenuItem::separator(),
                &settings_item,
                &PredefinedMenuItem::separator(),
                &quit_item,
            ])
            .and_then(|()| window_menu.append(&close_item))
            .and_then(|()| menu.append_items(&[&app_menu, &window_menu]))
            .and_then(|()| {
                tray_menu.append_items(&[
                    &toggle_item,
                    &status_menu.submenu,
                    &notifications_item,
                    &PredefinedMenuItem::separator(),
                    &tray_settings_item,
                    &PredefinedMenuItem::separator(),
                    &tray_quit_item,
                ])
            });
        if let Err(error) = built {
            eprintln!("mmzero tray warning: failed to build the application menu: {error}");
            return None;
        }
        menu.init_for_nsapp();

        let icon_key = TrayIconKey {
            badge: None,
            muted: false,
            light_glyph: true,
        };
        let icon = match TrayIconBuilder::new()
            .with_tooltip("mmzero")
            .with_icon(template_icon(icon_key))
            .with_icon_as_template(true)
            .with_menu(Box::new(tray_menu))
            .with_menu_on_left_click(false)
            .build()
        {
            Ok(icon) => icon,
            Err(error) => {
                eprintln!("mmzero tray warning: failed to create the system tray icon: {error}");
                return None;
            }
        };
        if !show_icon && let Err(error) = icon.set_visible(false) {
            eprintln!("mmzero tray warning: failed to hide the menu-bar icon: {error}");
        }
        let icon_id = icon.id().clone();

        let last_click = Arc::new(Mutex::new(None));
        let toggle_requested = requests.clone();
        let repaint_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: tray_icon::TrayIconEvent| {
            if event.id() != &icon_id
                || !matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                )
            {
                return;
            }
            let now = Instant::now();
            let mut last_click = last_click.lock().unwrap_or_else(|error| error.into_inner());
            if last_click
                .is_some_and(|last: Instant| now.duration_since(last) < DOUBLE_CLICK_INTERVAL)
            {
                return;
            }
            *last_click = Some(now);
            toggle_requested.toggle.store(true, Ordering::Release);
            repaint_ctx.request_repaint();
        }));

        let menu_requests = requests.clone();
        let repaint_ctx = ctx;
        MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
            if let Some(action) = native_status_action(event.id.0.as_str()) {
                menu_requests.set_status_action(action);
                repaint_ctx.request_repaint();
                return;
            }
            let flag = match event.id.0.as_str() {
                APP_MENU_CLOSE_ID => &menu_requests.hide,
                APP_MENU_SETTINGS_ID | TRAY_MENU_SETTINGS_ID => &menu_requests.settings,
                APP_MENU_ABOUT_ID => &menu_requests.about,
                APP_MENU_QUIT_ID | TRAY_MENU_QUIT_ID => &menu_requests.quit,
                TRAY_MENU_TOGGLE_ID => &menu_requests.toggle,
                TRAY_MENU_NOTIFICATIONS_ID => &menu_requests.notifications,
                _ => return,
            };
            flag.store(true, Ordering::Release);
            repaint_ctx.request_repaint();
        }));

        Some(Self {
            _icon: icon,
            _menu: menu,
            toggle_item,
            notifications_item,
            status_menu,
            requests,
            active: false,
            notifications: true,
            own_status: TrayOwnStatus::default(),
            icon_key,
            last_status: TrayStatus::default(),
            tooltip: "mmzero".to_owned(),
            icon_visible: show_icon,
        })
    }

    pub fn is_available(&self) -> bool {
        self.icon_visible
    }

    pub fn set_notifications_enabled(&mut self, enabled: bool) {
        if !self.icon_visible || self.notifications == enabled {
            return;
        }
        self.notifications = enabled;
        self.notifications_item
            .set_text(notifications_label(enabled));
    }

    pub fn set_status(&mut self, status: TrayStatus, theme: TrayIconTheme, dark: bool) {
        if !self.icon_visible {
            return;
        }
        let status_changed = status != self.last_status;
        self.last_status = status;
        let key = TrayIconKey::from_status(status, theme, dark);
        if key != self.icon_key {
            self.icon_key = key;
            if let Err(error) = self
                ._icon
                .set_icon_with_as_template(Some(template_icon(key)), true)
            {
                eprintln!("mmzero tray warning: failed to update the system tray icon: {error}");
            }
        }
        if !status_changed {
            return;
        }
        let tooltip = status.tooltip();
        if tooltip != self.tooltip {
            self.tooltip = tooltip;
            if let Err(error) = self._icon.set_tooltip(Some(self.tooltip.as_str())) {
                eprintln!("mmzero tray warning: failed to update the tooltip: {error}");
            }
        }
    }

    pub fn set_window_active(&mut self, active: bool) {
        if !self.icon_visible || self.active == active {
            return;
        }
        self.active = active;
        self.toggle_item.set_text(toggle_label(active));
    }

    pub fn set_own_status(&mut self, own: TrayOwnStatus) {
        if !self.icon_visible || self.own_status == own {
            return;
        }
        self.own_status = own;
        self.status_menu.update(own);
    }
}

#[cfg(target_os = "linux")]
pub struct SystemTray {
    _service: tokio::task::JoinHandle<()>,
    requests: Arc<Requests>,
    view_tx: tokio::sync::watch::Sender<TrayViewState>,
    available: Arc<AtomicBool>,
    view: TrayViewState,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct LinuxTray {
    requests: Arc<Requests>,
    ctx: egui::Context,
    view: TrayViewState,
    available: Arc<AtomicBool>,
    last_click: Arc<Mutex<Option<Instant>>>,
    last_menu_refresh: Mutex<Option<Instant>>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxTray {
    fn id(&self) -> String {
        "mmzero".to_owned()
    }

    fn title(&self) -> String {
        self.view.status.tooltip()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let rgba = icon_rgba(self.view.status, self.view.theme, self.view.dark);
        let data = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
            .collect();
        vec![ksni::Icon {
            width: TRAY_ICON_SIZE as i32,
            height: TRAY_ICON_SIZE as i32,
            data,
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let now = Instant::now();
        let mut last_click = self
            .last_click
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if last_click.is_some_and(|last: Instant| now.duration_since(last) < DOUBLE_CLICK_INTERVAL)
        {
            return;
        }
        *last_click = Some(now);
        self.requests.toggle.store(true, Ordering::Release);
        self.ctx.request_repaint();
    }

    fn watcher_online(&self) {
        self.available.store(true, Ordering::Release);
        self.ctx.request_repaint();
    }

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        self.available.store(false, Ordering::Release);
        self.ctx.request_repaint();
        true
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        if self.view.own_status.signed_in {
            let now = Instant::now();
            let mut last = self
                .last_menu_refresh
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if last.is_none_or(|time| now.duration_since(time) >= Duration::from_secs(2)) {
                *last = Some(now);
                self.requests.status_refresh.store(true, Ordering::Release);
                self.ctx.request_repaint();
            }
        }
        let toggle_requests = self.requests.clone();
        let toggle_ctx = self.ctx.clone();
        let notifications_requests = self.requests.clone();
        let notifications_ctx = self.ctx.clone();
        let settings_requests = self.requests.clone();
        let settings_ctx = self.ctx.clone();
        let quit_requests = self.requests.clone();
        let quit_ctx = self.ctx.clone();
        let mut menu = vec![
            StandardItem {
                label: toggle_label(self.view.active).to_owned(),
                activate: Box::new(move |_| {
                    toggle_requests.toggle.store(true, Ordering::Release);
                    toggle_ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
        ];
        if self.view.own_status.signed_in {
            let own = self.view.own_status;
            let mut submenu = vec![
                linux_status_item(
                    "Online".to_owned(),
                    own.presence == PresenceStatus::Online,
                    own.enabled(),
                    TrayStatusAction::Set(StatusChoice::Online),
                    self.requests.clone(),
                    self.ctx.clone(),
                ),
                linux_status_item(
                    "Away".to_owned(),
                    own.presence == PresenceStatus::Away,
                    own.enabled(),
                    TrayStatusAction::Set(StatusChoice::Away),
                    self.requests.clone(),
                    self.ctx.clone(),
                ),
            ];
            let mut dnd_submenu = vec![linux_status_item(
                "Don't clear".to_owned(),
                own.is_dnd() && own.dnd_end_time == 0,
                own.enabled(),
                TrayStatusAction::Set(StatusChoice::Dnd(None)),
                self.requests.clone(),
                self.ctx.clone(),
            )];
            dnd_submenu.push(ksni::MenuItem::Separator);
            for minutes in DND_DURATION_MINUTES {
                dnd_submenu.push(linux_status_item(
                    duration_label(minutes).to_owned(),
                    false,
                    own.enabled(),
                    TrayStatusAction::Set(StatusChoice::Dnd(Some(minutes))),
                    self.requests.clone(),
                    self.ctx.clone(),
                ));
            }
            submenu.push(
                ksni::menu::SubMenu {
                    label: own.dnd_label(),
                    enabled: own.signed_in,
                    submenu: dnd_submenu,
                    ..Default::default()
                }
                .into(),
            );
            submenu.push(ksni::MenuItem::Separator);
            let custom_requests = self.requests.clone();
            let custom_ctx = self.ctx.clone();
            submenu.push(
                StandardItem {
                    label: "Set custom status".to_owned(),
                    enabled: own.enabled(),
                    activate: Box::new(move |_| {
                        custom_requests.set_status_action(TrayStatusAction::OpenCustomStatus);
                        custom_ctx.request_repaint();
                    }),
                    ..Default::default()
                }
                .into(),
            );
            menu.push(
                ksni::menu::SubMenu {
                    label: "Status".to_owned(),
                    enabled: own.signed_in,
                    submenu,
                    ..Default::default()
                }
                .into(),
            );
        }
        menu.extend([
            StandardItem {
                label: notifications_label(self.view.notifications).to_owned(),
                activate: Box::new(move |_| {
                    notifications_requests
                        .notifications
                        .store(true, Ordering::Release);
                    notifications_ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Settings…".to_owned(),
                activate: Box::new(move |_| {
                    settings_requests.settings.store(true, Ordering::Release);
                    settings_ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Quit mmzero".to_owned(),
                activate: Box::new(move |_| {
                    quit_requests.quit.store(true, Ordering::Release);
                    quit_ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
        ]);
        menu
    }
}

#[cfg(target_os = "linux")]
fn linux_status_item(
    label: String,
    checked: bool,
    enabled: bool,
    action: TrayStatusAction,
    requests: Arc<Requests>,
    ctx: egui::Context,
) -> ksni::MenuItem<LinuxTray> {
    ksni::menu::CheckmarkItem {
        label,
        checked,
        enabled,
        activate: Box::new(move |_| {
            requests.set_status_action(action);
            ctx.request_repaint();
        }),
        ..Default::default()
    }
    .into()
}

#[cfg(target_os = "linux")]
impl SystemTray {
    pub fn new(
        ctx: egui::Context,
        runtime: &tokio::runtime::Handle,
        show_icon: bool,
    ) -> Option<Self> {
        if !show_icon {
            return None;
        }
        let requests = Arc::new(Requests::default());

        let available = Arc::new(AtomicBool::new(true));
        let initial_view = TrayViewState {
            notifications: true,
            ..TrayViewState::default()
        };
        let (view_tx, mut view_rx) = tokio::sync::watch::channel(initial_view);
        let tray = LinuxTray {
            requests: requests.clone(),
            ctx,
            view: initial_view,
            available: available.clone(),
            last_click: Arc::new(Mutex::new(None)),
            last_menu_refresh: Mutex::new(None),
        };
        use ksni::TrayMethods;
        let service_available = available.clone();
        let service = runtime.spawn(async move {
            let handle = match tray.spawn().await {
                Ok(handle) => handle,
                Err(error) => {
                    eprintln!("mmzero tray warning: failed to create system tray icon: {error}");
                    service_available.store(false, Ordering::Release);
                    return;
                }
            };
            while view_rx.changed().await.is_ok() {
                let view = *view_rx.borrow_and_update();
                if handle.update(|tray| tray.view = view).await.is_none() {
                    eprintln!("mmzero tray warning: system tray service stopped");
                    service_available.store(false, Ordering::Release);
                    return;
                }
            }
            service_available.store(false, Ordering::Release);
        });
        Some(Self {
            _service: service,
            requests,
            view_tx,
            available,
            view: initial_view,
        })
    }

    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    pub fn set_status(&mut self, status: TrayStatus, theme: TrayIconTheme, dark: bool) {
        if self.view.status == status && self.view.theme == theme && self.view.dark == dark {
            return;
        }
        self.view.status = status;
        self.view.theme = theme;
        self.view.dark = dark;
        self.view_tx.send_replace(self.view);
    }

    pub fn set_window_active(&mut self, active: bool) {
        if self.view.active == active {
            return;
        }
        self.view.active = active;
        self.view_tx.send_replace(self.view);
    }

    pub fn set_notifications_enabled(&mut self, enabled: bool) {
        if self.view.notifications == enabled {
            return;
        }
        self.view.notifications = enabled;
        self.view_tx.send_replace(self.view);
    }

    pub fn set_own_status(&mut self, own: TrayOwnStatus) {
        if self.view.own_status == own {
            return;
        }
        self.view.own_status = own;
        self.view_tx.send_replace(self.view);
    }
}

#[cfg(target_os = "linux")]
impl Drop for SystemTray {
    fn drop(&mut self) {
        self._service.abort();
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub struct SystemTray {
    requests: Arc<Requests>,
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl SystemTray {
    pub fn new(
        _ctx: egui::Context,
        _runtime: &tokio::runtime::Handle,
        _show_icon: bool,
    ) -> Option<Self> {
        None
    }

    pub fn is_available(&self) -> bool {
        false
    }

    pub fn set_status(&mut self, _status: TrayStatus, _theme: TrayIconTheme, _dark: bool) {}

    pub fn set_window_active(&mut self, _active: bool) {}

    pub fn set_notifications_enabled(&mut self, _enabled: bool) {}

    pub fn set_own_status(&mut self, _own: TrayOwnStatus) {}
}

impl SystemTray {
    pub fn take_toggle_request(&self) -> bool {
        self.requests.toggle.swap(false, Ordering::AcqRel)
    }

    pub fn take_notifications_request(&self) -> bool {
        self.requests.notifications.swap(false, Ordering::AcqRel)
    }

    pub fn take_quit_request(&self) -> bool {
        self.requests.quit.swap(false, Ordering::AcqRel)
    }

    pub fn take_hide_request(&self) -> bool {
        self.requests.hide.swap(false, Ordering::AcqRel)
    }

    pub fn take_settings_request(&self) -> bool {
        self.requests.settings.swap(false, Ordering::AcqRel)
    }

    pub fn take_about_request(&self) -> bool {
        self.requests.about.swap(false, Ordering::AcqRel)
    }

    pub fn take_status_refresh_request(&self) -> bool {
        self.requests.status_refresh.swap(false, Ordering::AcqRel)
    }

    pub fn take_status_action(&self) -> Option<TrayStatusAction> {
        self.requests
            .status_action
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn show_dock_icon(visible: bool) {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let policy = if visible {
        objc2_app_kit::NSApplicationActivationPolicy::Regular
    } else {
        objc2_app_kit::NSApplicationActivationPolicy::Accessory
    };
    if !app.setActivationPolicy(policy) {
        eprintln!("mmzero: failed to change the macOS activation policy");
        return;
    }
    if visible {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn show_dock_icon(_visible: bool) {}

fn toggle_label(active: bool) -> &'static str {
    if active {
        "Minimize to Tray"
    } else {
        "Open mmzero"
    }
}

fn notifications_label(enabled: bool) -> &'static str {
    if enabled {
        "Disable notifications"
    } else {
        "Enable notifications"
    }
}

fn icon_badge(status: TrayStatus) -> Option<Badge> {
    match status.badge() {
        Some(TrayBadge::Dot) => Some(Badge::Dot),
        Some(TrayBadge::Number { value, plus }) => Some(Badge::Number { value, plus }),
        None => None,
    }
}

#[cfg(any(windows, target_os = "linux", test))]
const TRAY_ICON_SIZE: usize = 32;

#[cfg(target_os = "macos")]
const TEMPLATE_ICON_SIZE: usize = 44;

const WINDOW_ICON_SIZE: usize = 64;

#[cfg(any(windows, target_os = "linux", test))]
const LIGHT_ICON_COLOR: [u8; 4] = [211, 211, 211, 255];

#[cfg(any(windows, target_os = "linux", test))]
const DARK_ICON_COLOR: [u8; 4] = [64, 64, 64, 255];

#[cfg(any(windows, target_os = "linux", test))]
const PERSONAL_BADGE_COLOR: [u8; 4] = [200, 55, 55, 255];

#[cfg(any(windows, target_os = "linux", test))]
const OTHER_BADGE_COLOR: [u8; 4] = [70, 160, 225, 255];

#[cfg(any(windows, target_os = "linux", test))]
const MUTED_BADGE_COLOR: [u8; 4] = [122, 122, 122, 255];

#[cfg(any(windows, target_os = "linux", test))]
const BADGE_TEXT_COLOR: [u8; 4] = [255, 255, 255, 255];

#[cfg(any(windows, target_os = "linux", test))]
fn icon_colors(key: TrayIconKey) -> ([u8; 4], [u8; 4]) {
    let glyph = if key.light_glyph {
        LIGHT_ICON_COLOR
    } else {
        DARK_ICON_COLOR
    };
    let badge = if key.muted {
        MUTED_BADGE_COLOR
    } else if matches!(key.badge, Some(Badge::Number { .. })) {
        PERSONAL_BADGE_COLOR
    } else {
        OTHER_BADGE_COLOR
    };
    (glyph, badge)
}

#[cfg(any(target_os = "linux", test))]
fn icon_rgba(status: TrayStatus, theme: TrayIconTheme, dark: bool) -> Vec<u8> {
    let key = TrayIconKey::from_status(status, theme, dark);
    let (glyph, badge) = icon_colors(key);
    icon_shape::tray_icon_rgba(TRAY_ICON_SIZE, glyph, key.badge, badge, BADGE_TEXT_COLOR)
}

#[cfg(windows)]
fn app_icon(key: TrayIconKey) -> Icon {
    let (glyph, badge) = icon_colors(key);
    let rgba =
        icon_shape::tray_icon_rgba(TRAY_ICON_SIZE, glyph, key.badge, badge, BADGE_TEXT_COLOR);
    Icon::from_rgba(rgba, TRAY_ICON_SIZE as u32, TRAY_ICON_SIZE as u32)
        .expect("valid tray icon bitmap")
}

#[cfg(target_os = "macos")]
fn template_icon(key: TrayIconKey) -> Icon {
    let rgba = icon_shape::tray_template_icon_rgba(TEMPLATE_ICON_SIZE, key.badge);
    Icon::from_rgba(rgba, TEMPLATE_ICON_SIZE as u32, TEMPLATE_ICON_SIZE as u32)
        .expect("valid tray icon bitmap")
}

pub(crate) fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: icon_shape::app_icon_rgba(WINDOW_ICON_SIZE),
        width: WINDOW_ICON_SIZE as u32,
        height: WINDOW_ICON_SIZE as u32,
    }
}

pub(crate) fn should_hide_on_close(
    shutting_down: bool,
    tray_available: bool,
    close_to_tray: bool,
) -> bool {
    !shutting_down && tray_available && close_to_tray
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(badge_count: usize, other_unread: bool, muted: bool) -> TrayStatus {
        TrayStatus {
            badge_count,
            other_unread,
            muted,
            conversations: usize::from(badge_count > 0 || other_unread),
            mentions: 0,
        }
    }

    #[test]
    fn icon_colors_follow_the_badge_kind() {
        let personal =
            TrayIconKey::from_status(status(2, false, false), TrayIconTheme::Light, true);
        assert_eq!(icon_colors(personal).1, PERSONAL_BADGE_COLOR);
        let other = TrayIconKey::from_status(status(0, true, false), TrayIconTheme::Light, true);
        assert_eq!(icon_colors(other).1, OTHER_BADGE_COLOR);
        let muted = TrayIconKey::from_status(status(2, false, true), TrayIconTheme::Light, true);
        assert_eq!(icon_colors(muted).1, MUTED_BADGE_COLOR);
    }

    #[test]
    fn icon_theme_selects_the_glyph_contrast() {
        let light = TrayIconKey::from_status(TrayStatus::default(), TrayIconTheme::Light, false);
        let dark = TrayIconKey::from_status(TrayStatus::default(), TrayIconTheme::Dark, true);
        let system_light =
            TrayIconKey::from_status(TrayStatus::default(), TrayIconTheme::System, false);
        assert!(light.light_glyph);
        assert!(!dark.light_glyph);
        assert!(!system_light.light_glyph);
    }

    #[test]
    fn badge_prefers_the_personal_count() {
        let value = status(3, true, false);
        assert!(matches!(
            value.badge(),
            Some(TrayBadge::Number {
                value: 3,
                plus: false
            })
        ));
        assert!(matches!(
            status(0, true, false).badge(),
            Some(TrayBadge::Dot)
        ));
        assert!(status(0, false, false).badge().is_none());
    }

    #[test]
    fn badge_caps_the_displayed_count() {
        let value = status(120, false, false);
        assert!(matches!(
            value.badge(),
            Some(TrayBadge::Number {
                value: 99,
                plus: true
            })
        ));
    }

    #[test]
    fn tooltip_shows_unread_conversations_and_mentions() {
        let mut value = status(2, false, false);
        assert_eq!(value.tooltip(), "mmzero (1 unread)");
        value.conversations = 3;
        value.mentions = 1;
        assert_eq!(value.tooltip(), "mmzero (3 unread, 1 mention)");
        value.mentions = 2;
        assert_eq!(value.tooltip(), "mmzero (3 unread, 2 mentions)");
        assert_eq!(TrayStatus::default().tooltip(), "mmzero");
    }

    #[test]
    fn app_icon_is_a_valid_rgba_icon() {
        let rgba = icon_rgba(TrayStatus::default(), TrayIconTheme::System, true);
        assert_eq!(rgba.len(), TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }

    #[test]
    fn window_icon_is_a_non_empty_64_pixel_icon() {
        let icon = window_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0)
        );
    }

    #[test]
    fn notification_labels_follow_the_enabled_flag() {
        assert_eq!(notifications_label(true), "Disable notifications");
        assert_eq!(notifications_label(false), "Enable notifications");
    }

    #[test]
    fn unavailable_tray_does_not_require_hiding_the_window() {
        assert!(!should_hide_on_close(false, false, true));
        assert!(!should_hide_on_close(false, true, false));
        assert!(should_hide_on_close(false, true, true));
        assert!(!should_hide_on_close(true, true, true));
    }

    #[test]
    fn the_macos_application_icon_is_generated_from_the_current_shape() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/icons/macos/AppIcon.icns");
        let data = std::fs::read(&path).expect("the macOS application icon is committed");
        assert_eq!(&data[0..4], b"icns");
        assert_eq!(
            u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize,
            data.len()
        );

        let mut entries = Vec::new();
        let mut offset = 8;
        while offset + 8 <= data.len() {
            let kind = &data[offset..offset + 4];
            let length =
                u32::from_be_bytes(data[offset + 4..offset + 8].try_into().unwrap()) as usize;
            assert!(length >= 8 && offset + length <= data.len());
            entries.push((kind.to_vec(), &data[offset + 8..offset + length]));
            offset += length;
        }
        assert_eq!(offset, data.len());

        for kind in [
            b"icp4", b"icp5", b"icp6", b"ic07", b"ic08", b"ic09", b"ic10",
        ] {
            assert!(
                entries.iter().any(|(entry, _)| entry == kind),
                "the icon is missing the {} entry",
                String::from_utf8_lossy(kind)
            );
        }

        let payload = entries
            .iter()
            .find(|(entry, _)| entry == b"ic07")
            .map(|(_, payload)| *payload)
            .unwrap();
        let decoded = image::load_from_memory_with_format(payload, image::ImageFormat::Png)
            .expect("the icon payload is a PNG image")
            .into_rgba8();
        assert_eq!(decoded.as_raw(), &icon_shape::app_icon_rgba(128));
    }

    #[test]
    fn the_windows_application_icon_is_generated_from_the_current_shape() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/icons/windows/mmzero.ico");
        let data = std::fs::read(&path).expect("the Windows application icon is committed");
        assert_eq!(u16::from_le_bytes([data[0], data[1]]), 0);
        assert_eq!(u16::from_le_bytes([data[2], data[3]]), 1);
        let count = u16::from_le_bytes([data[4], data[5]]) as usize;
        assert_eq!(count, 7);

        let mut entries = Vec::new();
        for index in 0..count {
            let offset = 6 + index * 16;
            let width = data[offset] as usize;
            let height = data[offset + 1] as usize;
            let width = if width == 0 { 256 } else { width };
            let height = if height == 0 { 256 } else { height };
            assert_eq!(width, height);
            let length =
                u32::from_le_bytes(data[offset + 8..offset + 12].try_into().unwrap()) as usize;
            let start =
                u32::from_le_bytes(data[offset + 12..offset + 16].try_into().unwrap()) as usize;
            assert!(start + length <= data.len());
            entries.push((width, &data[start..start + length]));
        }

        let mut sizes: Vec<usize> = entries.iter().map(|(size, _)| *size).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, [16, 24, 32, 48, 64, 128, 256]);

        let (_, png) = entries.iter().find(|(size, _)| *size == 256).unwrap();
        assert_eq!(
            &png[..8],
            &[137, 80, 78, 71, 13, 10, 26, 10],
            "the 256 pixel entry is a PNG image"
        );

        let (_, dib) = entries.iter().find(|(size, _)| *size == 128).unwrap();
        assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(dib[4..8].try_into().unwrap()), 128);
        assert_eq!(i32::from_le_bytes(dib[8..12].try_into().unwrap()), 256);
        assert_eq!(u16::from_le_bytes(dib[12..14].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);
        let mut rgba = vec![0u8; 128 * 128 * 4];
        for y in 0..128 {
            let source_y = 128 - 1 - y;
            for x in 0..128 {
                let source = 40 + (source_y * 128 + x) * 4;
                let target = (y * 128 + x) * 4;
                rgba[target] = dib[source + 2];
                rgba[target + 1] = dib[source + 1];
                rgba[target + 2] = dib[source];
                rgba[target + 3] = dib[source + 3];
            }
        }
        assert_eq!(rgba, icon_shape::app_icon_rgba(128));
    }
}
