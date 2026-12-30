use super::*;

#[test]
fn repaint_debug_flag_accepts_truthy_values() {
    assert!(repaint_debug_enabled(Some("1")));
    assert!(repaint_debug_enabled(Some(" true ")));
    assert!(repaint_debug_enabled(Some("YES")));
    assert!(repaint_debug_enabled(Some("on")));
    assert!(!repaint_debug_enabled(None));
    assert!(!repaint_debug_enabled(Some("")));
    assert!(!repaint_debug_enabled(Some("0")));
    assert!(!repaint_debug_enabled(Some("false")));
    assert!(!repaint_debug_enabled(Some("off")));
}

#[test]
fn requested_paste_prefers_clipboard_files() {
    let path = PathBuf::from("/tmp/report.pdf");
    let result = requested_paste(Some(vec![path.clone()]), || {
        panic!("fallback should not be read when files are available")
    });
    let Some(RequestedPaste::Files(files)) = result else {
        panic!("expected pasted files");
    };
    assert_eq!(files, vec![path]);

    let event = requested_paste(None, || Some(egui::Event::Paste("fallback".to_owned())));
    assert!(matches!(
        event,
        Some(RequestedPaste::Event(egui::Event::Paste(text))) if text == "fallback"
    ));
}

#[test]
fn paste_shortcuts_follow_the_command_modifier() {
    use winit::event::ElementState;
    use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

    let command = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    assert!(is_paste_shortcut(
        command,
        ElementState::Pressed,
        &Key::Character("v".into()),
        PhysicalKey::Code(KeyCode::KeyV),
    ));
    assert!(is_paste_shortcut(
        ModifiersState::empty(),
        ElementState::Pressed,
        &Key::Named(NamedKey::Paste),
        PhysicalKey::Code(KeyCode::Paste),
    ));
    assert!(is_paste_shortcut(
        command,
        ElementState::Pressed,
        &Key::Character("м".into()),
        PhysicalKey::Code(KeyCode::KeyV),
    ));
    assert!(!is_paste_shortcut(
        ModifiersState::empty(),
        ElementState::Pressed,
        &Key::Character("v".into()),
        PhysicalKey::Code(KeyCode::KeyV),
    ));
    assert!(!is_paste_shortcut(
        command | ModifiersState::SHIFT,
        ElementState::Pressed,
        &Key::Character("v".into()),
        PhysicalKey::Code(KeyCode::KeyV),
    ));
    assert!(!is_paste_shortcut(
        command,
        ElementState::Released,
        &Key::Character("v".into()),
        PhysicalKey::Code(KeyCode::KeyV),
    ));
}

#[test]
fn requested_paste_prefers_text_and_normalizes_newlines() {
    let event = requested_paste_event(Some("first\r\nsecond".to_owned()), || {
        panic!("image should not be read when text is available")
    });
    assert!(matches!(
        event,
        Some(egui::Event::Paste(text)) if text == "first\nsecond"
    ));
    assert!(requested_paste_event(Some(String::new()), || None).is_none());
}

#[test]
fn requested_paste_falls_back_to_a_clipboard_image() {
    let image = egui::ColorImage::filled([2, 1], egui::Color32::RED);
    let event = requested_paste_event(None, || Some(image));
    let Some(egui::Event::PasteImage(pasted)) = event else {
        panic!("expected a pasted image");
    };
    assert_eq!(pasted.size, [2, 1]);
    assert!(requested_paste_event(None, || None).is_none());
}

#[test]
fn the_earliest_scheduled_wake_up_wins() {
    let now = Instant::now();
    let earlier = now + Duration::from_millis(10);
    let later = now + Duration::from_millis(500);

    assert_eq!(earliest_instant(None, None), None);
    assert_eq!(earliest_instant(Some(earlier), None), Some(earlier));
    assert_eq!(earliest_instant(None, Some(later)), Some(later));
    assert_eq!(earliest_instant(Some(later), Some(earlier)), Some(earlier));
    assert_eq!(earliest_instant(Some(earlier), Some(later)), Some(earlier));
}

#[test]
fn default_viewport_is_used_without_saved_geometry() {
    let viewport = Geometry::default().viewport();
    assert_eq!(viewport.inner_size, Some(egui::vec2(1180.0, 760.0)));
    assert_eq!(
        viewport.min_inner_size,
        Some(egui::vec2(
            crate::settings::MIN_WINDOW_WIDTH,
            crate::settings::MIN_WINDOW_HEIGHT
        ))
    );
    assert!(viewport.icon.is_some());
    assert_eq!(viewport.position, None);
}

#[test]
fn saved_geometry_is_restored() {
    let viewport = Geometry::from(Some(WindowGeometry {
        width: 900.0,
        height: 600.0,
        x: Some(-20.0),
        y: Some(40.0),
        maximized: false,
    }))
    .viewport();
    assert_eq!(viewport.inner_size, Some(egui::vec2(900.0, 600.0)));
    assert_eq!(viewport.position, Some(egui::pos2(-20.0, 40.0)));
    assert_eq!(viewport.maximized, None);
}

#[test]
fn a_maximized_window_keeps_its_normal_size_and_position() {
    let viewport = Geometry::from(Some(WindowGeometry {
        width: 640.0,
        height: 480.0,
        x: Some(10.0),
        y: Some(20.0),
        maximized: true,
    }))
    .viewport();
    assert_eq!(viewport.inner_size, Some(egui::vec2(640.0, 480.0)));
    assert_eq!(viewport.position, Some(egui::pos2(10.0, 20.0)));
    assert_eq!(viewport.maximized, Some(true));
}
