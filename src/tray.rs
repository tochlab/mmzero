use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use eframe::egui;
#[cfg(windows)]
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

#[cfg(windows)]
const QUIT_MENU_ID: &str = "mmzero-quit";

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

    fn color(self) -> [u8; 4] {
        match self {
            Self::Normal => NORMAL_ICON_COLOR,
            Self::OtherUnread => [70, 160, 225, 255],
            Self::DirectUnread => [0, 100, 0, 255],
        }
    }
}

#[cfg(windows)]
pub struct SystemTray {
    _icon: TrayIcon,
    show_requested: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    icon_state: TrayIconState,
}

#[cfg(windows)]
impl SystemTray {
    pub fn new(ctx: egui::Context, _runtime: &tokio::runtime::Handle) -> Self {
        let show_requested = Arc::new(AtomicBool::new(false));
        let quit_requested = Arc::new(AtomicBool::new(false));

        let quit_item = MenuItem::with_id(QUIT_MENU_ID, "Quit", true, None);
        let menu = Menu::new();
        menu.append(&quit_item)
            .expect("failed to add quit item to tray menu");

        let icon = TrayIconBuilder::new()
            .with_tooltip("mmzero")
            .with_icon(app_icon(TrayIconState::Normal))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .expect("failed to create system tray icon");
        let icon_id = icon.id().clone();

        let show_flag = show_requested.clone();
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
                show_flag.store(true, Ordering::Release);
                repaint_ctx.request_repaint();
            }
        }));

        let quit_flag = quit_requested.clone();
        let repaint_ctx = ctx;
        MenuEvent::set_event_handler(Some(move |event: tray_icon::menu::MenuEvent| {
            if event.id == QUIT_MENU_ID {
                quit_flag.store(true, Ordering::Release);
                repaint_ctx.request_repaint();
            }
        }));

        Self {
            _icon: icon,
            show_requested,
            quit_requested,
            icon_state: TrayIconState::Normal,
        }
    }

    pub fn take_show_request(&self) -> bool {
        self.show_requested.swap(false, Ordering::AcqRel)
    }

    pub fn take_quit_request(&self) -> bool {
        self.quit_requested.swap(false, Ordering::AcqRel)
    }

    pub fn is_available(&self) -> bool {
        true
    }
}

#[cfg(windows)]
fn app_icon(state: TrayIconState) -> Icon {
    Icon::from_rgba(icon_rgba(state), 32, 32).expect("valid tray icon bitmap")
}

#[cfg(windows)]
impl SystemTray {
    pub fn set_unread(&mut self, direct_unread: bool, other_unread: bool) {
        let state = TrayIconState::from_unread(direct_unread, other_unread);
        if self.icon_state != state {
            self.icon_state = state;
            self._icon
                .set_icon(Some(app_icon(state)))
                .expect("failed to update system tray icon");
        }
    }
}

#[cfg(target_os = "linux")]
pub struct SystemTray {
    _service: tokio::task::JoinHandle<()>,
    show_requested: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    icon_state_tx: tokio::sync::watch::Sender<TrayIconState>,
    available: Arc<AtomicBool>,
    icon_state: TrayIconState,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct LinuxTray {
    show_requested: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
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
            width: 32,
            height: 32,
            data,
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.show_requested.store(true, Ordering::Release);
        self.ctx.request_repaint();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let quit_requested = self.quit_requested.clone();
        let ctx = self.ctx.clone();
        vec![
            StandardItem {
                label: "Quit".to_owned(),
                activate: Box::new(move |_| {
                    quit_requested.store(true, Ordering::Release);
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
    pub fn new(ctx: egui::Context, runtime: &tokio::runtime::Handle) -> Self {
        let show_requested = Arc::new(AtomicBool::new(false));
        let quit_requested = Arc::new(AtomicBool::new(false));

        let available = Arc::new(AtomicBool::new(true));
        let (icon_state_tx, mut icon_state_rx) = tokio::sync::watch::channel(TrayIconState::Normal);
        let tray = LinuxTray {
            show_requested: show_requested.clone(),
            quit_requested: quit_requested.clone(),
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
        Self {
            _service: service,
            show_requested,
            quit_requested,
            icon_state_tx,
            available,
            icon_state: TrayIconState::Normal,
        }
    }

    pub fn take_show_request(&self) -> bool {
        self.show_requested.swap(false, Ordering::AcqRel)
    }

    pub fn take_quit_request(&self) -> bool {
        self.quit_requested.swap(false, Ordering::AcqRel)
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

#[cfg(not(any(windows, target_os = "linux")))]
pub struct SystemTray {
    _private: (),
}

#[cfg(not(any(windows, target_os = "linux")))]
impl SystemTray {
    pub fn new(_ctx: egui::Context, _runtime: &tokio::runtime::Handle) -> Self {
        Self { _private: () }
    }

    pub fn take_show_request(&self) -> bool {
        false
    }

    pub fn take_quit_request(&self) -> bool {
        false
    }

    pub fn is_available(&self) -> bool {
        false
    }

    pub fn set_unread(&mut self, _direct_unread: bool, _other_unread: bool) {}
}

const TRAY_ICON_SIZE: usize = 32;
const WINDOW_ICON_SIZE: usize = 64;
const NORMAL_ICON_COLOR: [u8; 4] = [211, 211, 211, 255];
const WINDOW_ICON_COLOR: [u8; 4] = NORMAL_ICON_COLOR;

fn icon_rgba(state: TrayIconState) -> Vec<u8> {
    paint_icon(TRAY_ICON_SIZE, state.color())
}

pub(crate) fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: paint_icon(WINDOW_ICON_SIZE, WINDOW_ICON_COLOR),
        width: WINDOW_ICON_SIZE as u32,
        height: WINDOW_ICON_SIZE as u32,
    }
}

fn paint_icon(size: usize, color: [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let base_x = x * TRAY_ICON_SIZE / size;
            let base_y = y * TRAY_ICON_SIZE / size;
            let inside = (5..27).contains(&base_x)
                && (4..25).contains(&base_y)
                && !(!(9..=22).contains(&base_x) && !(8..=21).contains(&base_y));
            let tail =
                (7..15).contains(&base_x) && (23..29).contains(&base_y) && base_y > base_x + 15;
            if inside || tail {
                let i = (y * size + x) * 4;
                rgba[i..i + 4].copy_from_slice(&color);
            }
        }
    }
    rgba
}

pub(crate) fn should_hide_on_close(shutting_down: bool, tray_available: bool) -> bool {
    !shutting_down && tray_available
}

#[cfg(target_os = "linux")]
mod linux_tests {
    #[test]
    fn app_icon_is_a_32_pixel_argb_icon() {
        let rgba = super::icon_rgba(super::TrayIconState::Normal);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }

    #[test]
    fn window_icon_is_a_non_empty_64_pixel_icon() {
        let icon = super::window_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .contains(&super::NORMAL_ICON_COLOR)
        );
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
            super::icon_rgba(state)
                .as_chunks::<4>()
                .0
                .iter()
                .find(|pixel| pixel[3] != 0)
                .copied()
                .unwrap()
        };

        assert_eq!(color(super::TrayIconState::Normal), [211, 211, 211, 255]);
        assert_eq!(
            color(super::TrayIconState::OtherUnread),
            [70, 160, 225, 255]
        );
        assert_eq!(color(super::TrayIconState::DirectUnread), [0, 100, 0, 255]);
        assert_eq!(
            super::TrayIconState::from_unread(true, true),
            super::TrayIconState::DirectUnread
        );
        assert_eq!(
            super::TrayIconState::from_unread(false, true),
            super::TrayIconState::OtherUnread
        );
    }

    #[test]
    fn unavailable_tray_does_not_require_hiding_the_window() {
        assert!(!super::should_hide_on_close(false, false));
        assert!(super::should_hide_on_close(false, true));
        assert!(!super::should_hide_on_close(true, true));
    }
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_is_a_valid_rgba_icon() {
        let _ = app_icon(TrayIconState::Normal);
    }
}
