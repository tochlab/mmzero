use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::icon_shape;

#[cfg(any(windows, target_os = "macos"))]
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[cfg(windows)]
use tray_icon::menu::{Menu, MenuEvent, MenuItem};

#[cfg(target_os = "macos")]
use tray_icon::menu::{
    Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::{Accelerator, Code, Modifiers as MenuModifiers},
};

#[cfg(any(windows, target_os = "macos"))]
const MENU_QUIT_ID: &str = "mmzero-menu-quit";

#[cfg(target_os = "macos")]
const TRAY_MENU_SHOW_ID: &str = "mmzero-tray-show";

#[cfg(target_os = "macos")]
const TRAY_MENU_SETTINGS_ID: &str = "mmzero-tray-settings";

#[cfg(target_os = "macos")]
const TRAY_MENU_QUIT_ID: &str = "mmzero-tray-quit";

#[cfg(target_os = "macos")]
const MENU_CLOSE_ID: &str = "mmzero-menu-close";

#[cfg(target_os = "macos")]
const MENU_SETTINGS_ID: &str = "mmzero-menu-settings";

#[cfg(target_os = "macos")]
const MENU_ABOUT_ID: &str = "mmzero-menu-about";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum TrayIconState {
    #[default]
    Normal,
    OtherUnread,
    DirectUnread,
}

impl TrayIconState {
    fn from_unread(direct_unread: bool, other_unread: bool) -> Self {
        if direct_unread {
            Self::DirectUnread
        } else if other_unread {
            Self::OtherUnread
        } else {
            Self::Normal
        }
    }

    #[cfg(any(windows, target_os = "linux", test))]
    fn color(self) -> [u8; 4] {
        match self {
            Self::Normal => NORMAL_ICON_COLOR,
            Self::OtherUnread => [70, 160, 225, 255],
            Self::DirectUnread => [0, 100, 0, 255],
        }
    }
}

#[derive(Debug, Default)]
struct Requests {
    show: AtomicBool,
    quit: AtomicBool,
    hide: AtomicBool,
    settings: AtomicBool,
    about: AtomicBool,
}

#[cfg(windows)]
pub struct SystemTray {
    _icon: TrayIcon,
    requests: Arc<Requests>,
    icon_state: TrayIconState,
}

#[cfg(windows)]
impl SystemTray {
    pub fn new(ctx: egui::Context, _runtime: &tokio::runtime::Handle) -> Option<Self> {
        let requests = Arc::new(Requests::default());

        let quit_item = MenuItem::with_id(MENU_QUIT_ID, "Quit", true, None);
        let menu = Menu::new();
        if let Err(error) = menu.append(&quit_item) {
            eprintln!("mmzero tray warning: failed to build the tray menu: {error}");
            return None;
        }

        let icon = match TrayIconBuilder::new()
            .with_tooltip("mmzero")
            .with_icon(app_icon(TrayIconState::Normal))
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

        let show_requested = requests.clone();
        let repaint_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: tray_icon::TrayIconEvent| {
            if event.id() == &icon_id
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                )
            {
                show_requested.show.store(true, Ordering::Release);
                repaint_ctx.request_repaint();
            }
        }));

        let quit_requested = requests.clone();
        let repaint_ctx = ctx;
        MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
            if event.id.0 == MENU_QUIT_ID {
                quit_requested.quit.store(true, Ordering::Release);
                repaint_ctx.request_repaint();
            }
        }));

        Some(Self {
            _icon: icon,
            requests,
            icon_state: TrayIconState::Normal,
        })
    }

    pub fn is_available(&self) -> bool {
        true
    }

    pub fn set_unread(&mut self, direct_unread: bool, other_unread: bool) {
        let state = TrayIconState::from_unread(direct_unread, other_unread);
        if self.icon_state == state {
            return;
        }
        self.icon_state = state;
        if let Err(error) = self._icon.set_icon(Some(app_icon(state))) {
            eprintln!("mmzero tray warning: failed to update the system tray icon: {error}");
        }
    }
}

#[cfg(windows)]
fn app_icon(state: TrayIconState) -> Icon {
    Icon::from_rgba(
        icon_rgba(state),
        TRAY_ICON_SIZE as u32,
        TRAY_ICON_SIZE as u32,
    )
    .expect("valid tray icon bitmap")
}

#[cfg(target_os = "macos")]
pub struct SystemTray {
    _icon: TrayIcon,
    _menu: Menu,
    requests: Arc<Requests>,
    icon_state: TrayIconState,
}

#[cfg(target_os = "macos")]
impl SystemTray {
    pub fn new(ctx: egui::Context, _runtime: &tokio::runtime::Handle) -> Option<Self> {
        let requests = Arc::new(Requests::default());

        let about_item = MenuItem::with_id(MENU_ABOUT_ID, "About mmzero", true, None);
        let settings_item = MenuItem::with_id(
            MENU_SETTINGS_ID,
            "Settings…",
            true,
            Some(Accelerator::new(Some(MenuModifiers::SUPER), Code::Comma)),
        );
        let quit_item = MenuItem::with_id(
            MENU_QUIT_ID,
            "Quit mmzero",
            true,
            Some(Accelerator::new(Some(MenuModifiers::SUPER), Code::KeyQ)),
        );
        let close_item = MenuItem::with_id(
            MENU_CLOSE_ID,
            "Close Window",
            true,
            Some(Accelerator::new(Some(MenuModifiers::SUPER), Code::KeyW)),
        );
        let show_item = MenuItem::with_id(TRAY_MENU_SHOW_ID, "Open mmzero", true, None);
        let tray_settings_item = MenuItem::with_id(TRAY_MENU_SETTINGS_ID, "Settings…", true, None);
        let tray_quit_item = MenuItem::with_id(TRAY_MENU_QUIT_ID, "Quit mmzero", true, None);

        let app_menu = Submenu::new("mmzero", true);
        let window_menu = Submenu::new("Window", true);
        let tray_menu = Menu::new();
        let menu = Menu::new();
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
                    &show_item,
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

        let icon = match TrayIconBuilder::new()
            .with_tooltip("mmzero")
            .with_icon(template_icon(TrayIconState::Normal))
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
        let icon_id = icon.id().clone();

        let show_requested = requests.clone();
        let repaint_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: tray_icon::TrayIconEvent| {
            if event.id() == &icon_id
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                )
            {
                show_requested.show.store(true, Ordering::Release);
                repaint_ctx.request_repaint();
            }
        }));

        let menu_requests = requests.clone();
        let repaint_ctx = ctx;
        MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
            let flag = match event.id.0.as_str() {
                MENU_CLOSE_ID => &menu_requests.hide,
                MENU_SETTINGS_ID | TRAY_MENU_SETTINGS_ID => &menu_requests.settings,
                MENU_ABOUT_ID => &menu_requests.about,
                MENU_QUIT_ID | TRAY_MENU_QUIT_ID => &menu_requests.quit,
                TRAY_MENU_SHOW_ID => &menu_requests.show,
                _ => return,
            };
            flag.store(true, Ordering::Release);
            repaint_ctx.request_repaint();
        }));

        Some(Self {
            _icon: icon,
            _menu: menu,
            requests,
            icon_state: TrayIconState::Normal,
        })
    }

    pub fn is_available(&self) -> bool {
        true
    }

    pub fn set_unread(&mut self, direct_unread: bool, other_unread: bool) {
        let state = TrayIconState::from_unread(direct_unread, other_unread);
        if self.icon_state == state {
            return;
        }
        self.icon_state = state;
        if let Err(error) = self
            ._icon
            .set_icon_with_as_template(Some(template_icon(state)), true)
        {
            eprintln!("mmzero tray warning: failed to update the system tray icon: {error}");
        }
    }
}

#[cfg(target_os = "linux")]
pub struct SystemTray {
    _service: tokio::task::JoinHandle<()>,
    requests: Arc<Requests>,
    icon_state_tx: tokio::sync::watch::Sender<TrayIconState>,
    available: Arc<AtomicBool>,
    icon_state: TrayIconState,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct LinuxTray {
    requests: Arc<Requests>,
    ctx: egui::Context,
    icon_state: TrayIconState,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxTray {
    fn id(&self) -> String {
        "mmzero".to_owned()
    }

    fn title(&self) -> String {
        "mmzero".to_owned()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let rgba = icon_rgba(self.icon_state);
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
        self.requests.show.store(true, Ordering::Release);
        self.ctx.request_repaint();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let requests = self.requests.clone();
        let ctx = self.ctx.clone();
        vec![
            StandardItem {
                label: "Quit".to_owned(),
                activate: Box::new(move |_| {
                    requests.quit.store(true, Ordering::Release);
                    ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(target_os = "linux")]
impl SystemTray {
    pub fn new(ctx: egui::Context, runtime: &tokio::runtime::Handle) -> Option<Self> {
        let requests = Arc::new(Requests::default());

        let available = Arc::new(AtomicBool::new(true));
        let (icon_state_tx, mut icon_state_rx) = tokio::sync::watch::channel(TrayIconState::Normal);
        let tray = LinuxTray {
            requests: requests.clone(),
            ctx,
            icon_state: TrayIconState::Normal,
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
            while icon_state_rx.changed().await.is_ok() {
                let icon_state = *icon_state_rx.borrow_and_update();
                if handle
                    .update(|tray| tray.icon_state = icon_state)
                    .await
                    .is_none()
                {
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
            icon_state_tx,
            available,
            icon_state: TrayIconState::Normal,
        })
    }

    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    pub fn set_unread(&mut self, direct_unread: bool, other_unread: bool) {
        let state = TrayIconState::from_unread(direct_unread, other_unread);
        if self.icon_state != state {
            self.icon_state = state;
            self.icon_state_tx.send_replace(state);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub struct SystemTray {
    _private: (),
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl SystemTray {
    pub fn new(_ctx: egui::Context, _runtime: &tokio::runtime::Handle) -> Option<Self> {
        None
    }

    pub fn is_available(&self) -> bool {
        false
    }

    pub fn set_unread(&mut self, _direct_unread: bool, _other_unread: bool) {}
}

impl SystemTray {
    pub fn take_show_request(&self) -> bool {
        self.requests.show.swap(false, Ordering::AcqRel)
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

#[cfg(any(windows, target_os = "linux", test))]
const TRAY_ICON_SIZE: usize = 32;

#[cfg(target_os = "macos")]
const TEMPLATE_ICON_SIZE: usize = 44;

const WINDOW_ICON_SIZE: usize = 64;

#[cfg(any(windows, target_os = "linux", test))]
const NORMAL_ICON_COLOR: [u8; 4] = [211, 211, 211, 255];

const WINDOW_ICON_COLOR: [u8; 4] = [211, 211, 211, 255];

#[cfg(target_os = "macos")]
const TEMPLATE_ICON_COLOR: [u8; 4] = [0, 0, 0, 255];

#[cfg(any(windows, target_os = "linux", test))]
fn icon_rgba(state: TrayIconState) -> Vec<u8> {
    icon_shape::rgba(TRAY_ICON_SIZE, state.color(), icon_shape::bubble_contains)
}

#[cfg(target_os = "macos")]
fn template_icon(state: TrayIconState) -> Icon {
    let unread = state != TrayIconState::Normal;
    let rgba = icon_shape::rgba(TEMPLATE_ICON_SIZE, TEMPLATE_ICON_COLOR, move |x, y| {
        icon_shape::bubble_contains(x, y) || (unread && icon_shape::status_dot_contains(x, y))
    });
    Icon::from_rgba(rgba, TEMPLATE_ICON_SIZE as u32, TEMPLATE_ICON_SIZE as u32)
        .expect("valid tray icon bitmap")
}

pub(crate) fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: icon_shape::rgba(
            WINDOW_ICON_SIZE,
            WINDOW_ICON_COLOR,
            icon_shape::bubble_contains,
        ),
        width: WINDOW_ICON_SIZE as u32,
        height: WINDOW_ICON_SIZE as u32,
    }
}

pub(crate) fn should_hide_on_close(shutting_down: bool, tray_available: bool) -> bool {
    !shutting_down && tray_available
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_is_a_valid_rgba_icon() {
        let rgba = icon_rgba(TrayIconState::Normal);
        assert_eq!(rgba.len(), TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }

    #[test]
    fn window_icon_is_a_non_empty_64_pixel_icon() {
        let icon = window_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(icon.rgba.as_chunks::<4>().0.contains(&WINDOW_ICON_COLOR));
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0)
        );
    }

    #[test]
    fn icon_colors_follow_unread_priority() {
        let color = |state| {
            icon_rgba(state)
                .as_chunks::<4>()
                .0
                .iter()
                .find(|pixel| pixel[3] == 255)
                .copied()
                .unwrap()
        };

        assert_eq!(color(TrayIconState::Normal), [211, 211, 211, 255]);
        assert_eq!(color(TrayIconState::OtherUnread), [70, 160, 225, 255]);
        assert_eq!(color(TrayIconState::DirectUnread), [0, 100, 0, 255]);
        assert_eq!(
            TrayIconState::from_unread(true, true),
            TrayIconState::DirectUnread
        );
        assert_eq!(
            TrayIconState::from_unread(false, true),
            TrayIconState::OtherUnread
        );
    }

    #[test]
    fn unavailable_tray_does_not_require_hiding_the_window() {
        assert!(!should_hide_on_close(false, false));
        assert!(should_hide_on_close(false, true));
        assert!(!should_hide_on_close(true, true));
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
            .to_rgba8();
        assert_eq!(decoded.as_raw(), &icon_shape::app_icon_rgba(128));
    }
}
