use super::*;

#[test]
fn the_bubble_is_centred() {
    let mut min_x = GRID;
    let mut max_x = 0.0f64;
    let mut min_y = GRID;
    let mut max_y = 0.0f64;
    let mut x = 0.0;
    while x < GRID {
        let mut y = 0.0;
        while y < GRID {
            if bubble_contains(x, y) {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
            y += 0.25;
        }
        x += 0.25;
    }
    assert_eq!((min_x, min_y), (5.0, 4.0));
    assert!((max_x - 26.75).abs() < 1e-9);
    assert!((max_y - 28.75).abs() < 1e-9);
}

#[test]
fn the_application_icon_keeps_the_glyph_inside_the_background() {
    let size = 128;
    let rgba = app_icon_rgba(size);
    assert_eq!(rgba.len(), size * size * 4);
    assert_eq!((rgba[0], rgba[1], rgba[2], rgba[3]), (0, 0, 0, 0));
    let center = ((size / 2) * size + size / 2) * 4;
    assert_eq!(
        &rgba[center..center + 4],
        &APP_GLYPH_COLOR,
        "the middle of the icon is the bubble glyph"
    );
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| (1..255).contains(&pixel[3])),
        "the rounded corners are antialiased"
    );
}

#[test]
fn tray_badges_render_numbers_and_dots() {
    let base = tray_icon_rgba(
        32,
        [211, 211, 211, 255],
        None,
        [200, 50, 50, 255],
        [255, 255, 255, 255],
    );
    let dot = tray_icon_rgba(
        32,
        [211, 211, 211, 255],
        Some(Badge::Dot),
        [70, 160, 225, 255],
        [255, 255, 255, 255],
    );
    let one = tray_icon_rgba(
        32,
        [211, 211, 211, 255],
        Some(Badge::Number {
            value: 1,
            plus: false,
        }),
        [200, 50, 50, 255],
        [255, 255, 255, 255],
    );
    let many = tray_icon_rgba(
        32,
        [211, 211, 211, 255],
        Some(Badge::Number {
            value: 99,
            plus: true,
        }),
        [200, 50, 50, 255],
        [255, 255, 255, 255],
    );
    assert_ne!(base, dot);
    assert_ne!(dot, one);
    assert_ne!(one, many);
    assert!(one.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
}

#[test]
fn tray_badges_are_anchored_to_the_bottom_right() {
    let one = badge_rect(Badge::Number {
        value: 1,
        plus: false,
    });
    assert_eq!((one.2, one.3), (BADGE_RIGHT, BADGE_BOTTOM));
    assert!(one.0 > 16.0);
    assert!(one.1 > 12.0);

    let many = badge_rect(Badge::Number {
        value: 99,
        plus: true,
    });
    assert_eq!((many.2, many.3), (BADGE_RIGHT, BADGE_BOTTOM));
    assert!(many.0 > 0.0);
    assert!((many.0 - 1.7).abs() < 1e-9);

    assert_eq!(BADGE_DOT_CENTER, (25.5, 25.5));
    assert!(badge_contains(Badge::Dot, 25.5, 25.5));
    assert!(!badge_contains(Badge::Dot, 25.5, 8.5));
}

#[test]
fn template_tray_badge_keeps_digits_transparent() {
    let icon = tray_template_icon_rgba(
        44,
        Some(Badge::Number {
            value: 12,
            plus: false,
        }),
    );
    assert_eq!(icon.len(), 44 * 44 * 4);
    assert!(icon.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    assert!(
        icon.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0),
        "the badge digits must be transparent holes"
    );
}

#[test]
fn coverage_is_antialiased_and_bounded() {
    let alpha = coverage(32, |x, y| x < 16.0 && y < 16.0);
    assert_eq!(alpha[0], 255);
    assert_eq!(alpha[alpha.len() - 1], 0);
    let edge = alpha[15 * 32 + 15];
    assert!(edge == 255);
    let edge = alpha[15 * 32 + 16];
    assert_eq!(edge, 0);
    let partial = coverage(33, |x, _| x < 16.0);
    assert!(partial.iter().any(|value| (1..255).contains(value)));
}
