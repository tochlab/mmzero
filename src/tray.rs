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

#[cfg(windows)]
pub struct SystemTray {
    _icon: TrayIcon,
    show_requested: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    unread: bool,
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
            .with_icon(app_icon(false))
            .with_menu(Box::new(menu))
            // On Windows, left clicks should restore the window rather than
            // opening the menu; the context menu remains available on right click.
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
            unread: false,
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
fn app_icon(unread: bool) -> Icon {
    Icon::from_rgba(icon_rgba(unread), 32, 32).expect("valid tray icon bitmap")
}

#[cfg(windows)]
impl SystemTray {
    pub fn set_unread(&mut self, unread: bool) {
        if self.unread != unread {
            self.unread = unread;
            self._icon
                .set_icon(Some(app_icon(unread)))
                .expect("failed to update system tray icon");
        }
    }
}

#[cfg(target_os = "linux")]
pub struct SystemTray {
    _service: tokio::task::JoinHandle<()>,
    show_requested: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    unread_tx: tokio::sync::watch::Sender<bool>,
    available: Arc<AtomicBool>,
    unread: bool,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct LinuxTray {
    show_requested: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    ctx: egui::Context,
    unread: bool,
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
        let rgba = icon_rgba(self.unread);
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
        // The tray is requested unconditionally, so treat it as available until
        // registration proves otherwise. Starting optimistic avoids a race in
        // which closing the window in the first frames (before the async
        // spawn finishes) would exit instead of hiding to the tray.
        let available = Arc::new(AtomicBool::new(true));
        let (unread_tx, mut unread_rx) = tokio::sync::watch::channel(false);
        let tray = LinuxTray {
            show_requested: show_requested.clone(),
            quit_requested: quit_requested.clone(),
            ctx,
            unread: false,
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
            while unread_rx.changed().await.is_ok() {
                let unread = *unread_rx.borrow_and_update();
                if handle.update(|tray| tray.unread = unread).await.is_none() {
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
            unread_tx,
            available,
            unread: false,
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

    pub fn set_unread(&mut self, unread: bool) {
        if self.unread != unread {
            self.unread = unread;
            self.unread_tx.send_replace(unread);
        }
    }
}

/// Platforms without a tray implementation (currently macOS and anything that
/// is neither Linux nor Windows). No tray is created, so `is_available` reports
/// false and the close button quits instead of hiding to a tray.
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

    pub fn set_unread(&mut self, _unread: bool) {}
}

fn icon_rgba(unread: bool) -> Vec<u8> {
    const SIZE: usize = 32;
    let mut rgba = vec![0; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            // A simple high-contrast chat bubble, drawn without image assets or
            // an additional image-decoding dependency.
            let inside = (5..27).contains(&x)
                && (4..25).contains(&y)
                && !(!(9..=22).contains(&x) && !(8..=21).contains(&y));
            let tail = (7..15).contains(&x) && (23..29).contains(&y) && y > x + 15;
            if inside || tail {
                let i = (y * SIZE + x) * 4;
                let color = if unread {
                    [160, 80, 220, 255]
                } else {
                    [82, 155, 220, 255]
                };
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
        let rgba = super::icon_rgba(false);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }

    #[test]
    fn unread_icon_uses_purple_instead_of_default_blue() {
        let normal = super::icon_rgba(false);
        let unread = super::icon_rgba(true);
        let blue_pixel = normal
            .as_chunks::<4>()
            .0
            .iter()
            .find(|pixel| pixel[3] != 0)
            .unwrap();
        let purple_pixel = unread
            .as_chunks::<4>()
            .0
            .iter()
            .find(|pixel| pixel[3] != 0)
            .unwrap();

        assert_eq!(*blue_pixel, [82, 155, 220, 255]);
        assert_eq!(*purple_pixel, [160, 80, 220, 255]);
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
        let _ = app_icon(false);
    }
}
