const GRID: f64 = 32.0;

const SUPERSAMPLE: usize = 4;

const STATUS_DOT_CENTER: (f64, f64) = (26.0, 28.0);

const STATUS_DOT_RADIUS: f64 = 3.3;

const APP_BACKGROUND_COLOR: [u8; 4] = [43, 54, 64, 255];

const APP_GLYPH_COLOR: [u8; 4] = [211, 211, 211, 255];

const APP_BACKGROUND_INSET: f64 = 1.0;

const APP_BACKGROUND_RADIUS: f64 = 7.0;

const APP_GLYPH_SCALE: f64 = 0.64;

pub(crate) fn bubble_contains(x: f64, y: f64) -> bool {
    let outer = (5.0..27.0).contains(&x) && (4.0..25.0).contains(&y);
    let band = (9.0..23.0).contains(&x) || (8.0..22.0).contains(&y);
    let body = outer && band;
    let tail = (7.0..15.0).contains(&x) && (23.0..29.0).contains(&y) && y > x + 15.0;
    body || tail
}

pub(crate) fn status_dot_contains(x: f64, y: f64) -> bool {
    let dx = x - STATUS_DOT_CENTER.0;
    let dy = y - STATUS_DOT_CENTER.1;
    dx * dx + dy * dy <= STATUS_DOT_RADIUS * STATUS_DOT_RADIUS
}

pub(crate) fn app_background_contains(x: f64, y: f64) -> bool {
    rounded_rect_contains(
        x,
        y,
        APP_BACKGROUND_INSET,
        APP_BACKGROUND_INSET,
        GRID - APP_BACKGROUND_INSET,
        GRID - APP_BACKGROUND_INSET,
        APP_BACKGROUND_RADIUS,
    )
}

pub(crate) fn app_glyph_contains(x: f64, y: f64) -> bool {
    let center_x = 16.0;
    let center_y = 16.5;
    bubble_contains(
        (x - center_x) / APP_GLYPH_SCALE + center_x,
        (y - center_y) / APP_GLYPH_SCALE + center_y,
    )
}

pub(crate) fn coverage(size: usize, contains: impl Fn(f64, f64) -> bool) -> Vec<u8> {
    let scale = GRID / size as f64;
    let step = 1.0 / SUPERSAMPLE as f64;
    let samples = (SUPERSAMPLE * SUPERSAMPLE) as u32;
    let mut out = vec![0u8; size * size];
    for (index, alpha) in out.iter_mut().enumerate() {
        let px = index % size;
        let py = index / size;
        let mut hits = 0u32;
        for sy in 0..SUPERSAMPLE {
            for sx in 0..SUPERSAMPLE {
                let x = (px as f64 + (sx as f64 + 0.5) * step) * scale;
                let y = (py as f64 + (sy as f64 + 0.5) * step) * scale;
                if contains(x, y) {
                    hits += 1;
                }
            }
        }
        *alpha = (hits * 255 / samples) as u8;
    }
    out
}

pub(crate) fn rgba(size: usize, color: [u8; 4], contains: impl Fn(f64, f64) -> bool) -> Vec<u8> {
    let alpha = coverage(size, contains);
    let mut out = vec![0u8; size * size * 4];
    for (pixel, alpha) in out.as_chunks_mut::<4>().0.iter_mut().zip(alpha) {
        pixel[0] = color[0];
        pixel[1] = color[1];
        pixel[2] = color[2];
        pixel[3] = (color[3] as u32 * alpha as u32 / 255) as u8;
    }
    out
}

pub(crate) fn app_icon_rgba(size: usize) -> Vec<u8> {
    let background = coverage(size, app_background_contains);
    let glyph = coverage(size, app_glyph_contains);
    let mut out = vec![0u8; size * size * 4];
    for (index, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let base = background[index] as u32;
        let over = glyph[index] as u32;
        let alpha = over + base * (255 - over) / 255;
        pixel[3] = alpha as u8;
        if alpha == 0 {
            continue;
        }
        for channel in 0..3 {
            let under = APP_BACKGROUND_COLOR[channel] as u32;
            let over_color = APP_GLYPH_COLOR[channel] as u32;
            let value = (over_color * over * 255 + under * base * (255 - over)) / (255 * alpha);
            pixel[channel] = value.min(255) as u8;
        }
    }
    out
}

fn rounded_rect_contains(
    x: f64,
    y: f64,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    radius: f64,
) -> bool {
    if x < left || x > right || y < top || y > bottom {
        return false;
    }
    let center_x = x.clamp(left + radius, right - radius);
    let center_y = y.clamp(top + radius, bottom - radius);
    let dx = x - center_x;
    let dy = y - center_y;
    dx * dx + dy * dy <= radius * radius
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Badge {
    Dot,
    Number { value: u16, plus: bool },
}

const BADGE_DIGITS: [[u8; 5]; 11] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
    [0b000, 0b010, 0b111, 0b010, 0b000],
];

const BADGE_TEXT_SCALE: f64 = 2.4;
const BADGE_TEXT_PADDING: f64 = 2.4;
const BADGE_TEXT_GAP: f64 = 1.2;
const BADGE_RIGHT: f64 = 30.5;
const BADGE_BOTTOM: f64 = 30.5;
const BADGE_DOT_CENTER: (f64, f64) = (25.5, 25.5);
const BADGE_DOT_RADIUS: f64 = 5.0;

pub(crate) fn tray_icon_rgba(
    size: usize,
    glyph_color: [u8; 4],
    badge: Option<Badge>,
    badge_background: [u8; 4],
    badge_foreground: [u8; 4],
) -> Vec<u8> {
    let base = coverage(size, bubble_contains);
    let badge_alpha = badge
        .map(|badge| coverage(size, move |x, y| badge_contains(badge, x, y)))
        .unwrap_or_else(|| vec![0; size * size]);
    let text_alpha = badge
        .and_then(badge_text)
        .map(|text| coverage(size, move |x, y| badge_text_contains(&text, x, y)))
        .unwrap_or_else(|| vec![0; size * size]);

    let mut out = vec![0u8; size * size * 4];
    for (index, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        blend_over(pixel, glyph_color, base[index]);
        blend_over(pixel, badge_background, badge_alpha[index]);
        let text = (text_alpha[index] as u32 * badge_alpha[index] as u32 / 255) as u8;
        blend_over(pixel, badge_foreground, text);
    }
    out
}

pub(crate) fn tray_template_icon_rgba(size: usize, badge: Option<Badge>) -> Vec<u8> {
    let base = coverage(size, bubble_contains);
    let badge_alpha = badge
        .map(|badge| coverage(size, move |x, y| badge_contains(badge, x, y)))
        .unwrap_or_else(|| vec![0; size * size]);
    let text_alpha = badge
        .and_then(badge_text)
        .map(|text| coverage(size, move |x, y| badge_text_contains(&text, x, y)))
        .unwrap_or_else(|| vec![0; size * size]);

    let mut out = vec![0u8; size * size * 4];
    for (index, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let base = base[index] as u32 * (255 - badge_alpha[index] as u32) / 255;
        let badge = badge_alpha[index] as u32 * (255 - text_alpha[index] as u32) / 255;
        pixel[3] = base.max(badge) as u8;
    }
    out
}

fn badge_text(badge: Badge) -> Option<String> {
    match badge {
        Badge::Dot => None,
        Badge::Number { value, plus } => Some(format!("{value}{}", if plus { "+" } else { "" })),
    }
}

fn badge_contains(badge: Badge, x: f64, y: f64) -> bool {
    match badge {
        Badge::Dot => {
            let dx = x - BADGE_DOT_CENTER.0;
            let dy = y - BADGE_DOT_CENTER.1;
            dx * dx + dy * dy <= BADGE_DOT_RADIUS * BADGE_DOT_RADIUS
        }
        Badge::Number { .. } => {
            let (left, top, right, bottom) = badge_rect(badge);
            let radius = (bottom - top).min(right - left) / 2.0;
            rounded_rect_contains(x, y, left, top, right, bottom, radius)
        }
    }
}

fn badge_text_contains(text: &str, x: f64, y: f64) -> bool {
    let (left, top, ..) = badge_rect_for_text(text);
    let text_left = left + BADGE_TEXT_PADDING;
    let text_top = top + BADGE_TEXT_PADDING;
    for (index, character) in text.chars().enumerate() {
        let origin_x = text_left + index as f64 * (3.0 * BADGE_TEXT_SCALE + BADGE_TEXT_GAP);
        let local_x = (x - origin_x) / BADGE_TEXT_SCALE;
        let local_y = (y - text_top) / BADGE_TEXT_SCALE;
        if !(0.0..3.0).contains(&local_x) || !(0.0..5.0).contains(&local_y) {
            continue;
        }
        let Some(glyph) = badge_glyph(character) else {
            continue;
        };
        let column = local_x.floor() as usize;
        let row = local_y.floor() as usize;
        if glyph[row] & (1 << (2 - column)) != 0 {
            return true;
        }
    }
    false
}

fn badge_rect(badge: Badge) -> (f64, f64, f64, f64) {
    let text = badge_text(badge).unwrap_or_default();
    badge_rect_for_text(&text)
}

fn badge_rect_for_text(text: &str) -> (f64, f64, f64, f64) {
    let text_width = if text.is_empty() {
        0.0
    } else {
        text.chars().count() as f64 * 3.0 * BADGE_TEXT_SCALE
            + text.chars().count().saturating_sub(1) as f64 * BADGE_TEXT_GAP
    };
    let width = text_width + 2.0 * BADGE_TEXT_PADDING;
    let height = 5.0 * BADGE_TEXT_SCALE + 2.0 * BADGE_TEXT_PADDING;
    let top = BADGE_BOTTOM - height;
    (BADGE_RIGHT - width, top, BADGE_RIGHT, BADGE_BOTTOM)
}

fn badge_glyph(character: char) -> Option<&'static [u8; 5]> {
    match character {
        '0'..='9' => Some(&BADGE_DIGITS[character as usize - '0' as usize]),
        '+' => Some(&BADGE_DIGITS[10]),
        _ => None,
    }
}

fn blend_over(pixel: &mut [u8; 4], color: [u8; 4], alpha: u8) {
    let source_alpha = color[3] as u32 * alpha as u32 / 255;
    if source_alpha == 0 {
        return;
    }
    let destination_alpha = pixel[3] as u32;
    let out_alpha = source_alpha + destination_alpha * (255 - source_alpha) / 255;
    if out_alpha == 0 {
        return;
    }
    for channel in 0..3 {
        pixel[channel] = ((color[channel] as u32 * source_alpha
            + pixel[channel] as u32 * destination_alpha * (255 - source_alpha) / 255)
            / out_alpha)
            .min(255) as u8;
    }
    pixel[3] = out_alpha as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bubble_is_centred_and_the_status_dot_does_not_touch_it() {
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

        let mut y = 0.0;
        while y < GRID {
            let mut x = 0.0;
            while x < GRID {
                assert!(!(bubble_contains(x, y) && status_dot_contains(x, y)));
                x += 0.25;
            }
            y += 0.25;
        }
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
}
