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
    let personal = TrayIconKey::from_status(status(2, false, false), TrayIconTheme::Light, true);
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
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/macos/AppIcon.icns");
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
        let length = u32::from_be_bytes(data[offset + 4..offset + 8].try_into().unwrap()) as usize;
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
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/windows/mmzero.ico");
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
        let length = u32::from_le_bytes(data[offset + 8..offset + 12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(data[offset + 12..offset + 16].try_into().unwrap()) as usize;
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
