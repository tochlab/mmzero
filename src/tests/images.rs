use super::*;
use image::ImageEncoder;

fn assert_size(actual: egui::Vec2, expected: egui::Vec2) {
    assert!(
        (actual.x - expected.x).abs() < 0.01 && (actual.y - expected.y).abs() < 0.01,
        "expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn fits_landscape_and_portrait_images() {
    assert_size(
        fit_attachment_size((1600, 800), 800.0, 1.0),
        egui::vec2(480.0, 240.0),
    );
    assert_size(
        fit_attachment_size((800, 1600), 800.0, 1.0),
        egui::vec2(180.0, 360.0),
    );
    assert_size(
        fit_attachment_size((1600, 800), 200.0, 1.0),
        egui::vec2(200.0, 100.0),
    );
}

#[test]
fn does_not_upscale_small_images() {
    assert_size(
        fit_attachment_size((100, 50), 800.0, 1.0),
        egui::vec2(100.0, 50.0),
    );
}

#[test]
fn converts_physical_pixels_to_points() {
    assert_size(
        fit_attachment_size((200, 100), 800.0, 2.0),
        egui::vec2(100.0, 50.0),
    );
}

#[test]
fn uses_a_placeholder_without_dimensions() {
    let size = fit_attachment_size((0, 0), 800.0, 1.0);
    assert_eq!(size, UNKNOWN_ATTACHMENT_SIZE);
}

#[test]
fn queues_and_deduplicates_requests() {
    let mut cache = ImageCache::default();
    let key = ImageKey::preview("file");
    assert!(cache.request(key.clone()));
    assert!(!cache.request(key.clone()));
    assert!(matches!(cache.slot(&key), ImageSlot::Loading));
    assert_eq!(cache.pop_queued(), Some(key.clone()));
    assert!(matches!(cache.slot(&key), ImageSlot::Loading));
    cache.fail(key.clone());
    assert!(matches!(cache.slot(&key), ImageSlot::Failed));
    cache.retry(&key);
    assert!(matches!(cache.slot(&key), ImageSlot::Missing));
    assert!(cache.request(key));
}

#[test]
fn user_avatars_have_distinct_keys_and_texture_names() {
    assert_eq!(FileVariant::UserAvatar.path("user"), "users/user/image");
    let avatar = ImageKey::user_avatar("user");
    let preview = ImageKey::preview("user");
    assert_eq!(avatar.variant, FileVariant::UserAvatar);
    assert_ne!(avatar.texture_name(), preview.texture_name());
    assert!(avatar_decode_side(1.0) <= 256);
    assert!(avatar_decode_side(100.0) <= 256);
}

#[test]
fn custom_emoji_textures_do_not_consume_the_preview_texture_budget() {
    let ctx = egui::Context::default();
    let mut cache = ImageCache::default();
    for index in 0..(MAX_PREVIEW_TEXTURES + 8) {
        let key = ImageKey::custom_emoji(format!("emoji-{index}"));
        let texture = ctx.load_texture(
            format!("emoji-test-{index}"),
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 0, 0, 255]),
            egui::TextureOptions::NEAREST,
        );
        cache.insert(key.clone(), texture);
        assert!(matches!(cache.peek(&key), ImageSlot::Ready(_)));
    }
}

#[test]
fn originals_allow_phone_camera_sized_images() {
    assert!(decode_byte_limit(MAX_ORIGINAL_TEXTURE_SIDE) >= 24_000_000 * 4);
    assert!(decode_byte_limit(MAX_PREVIEW_TEXTURE_SIDE) < 24_000_000 * 4);
}

#[test]
fn visible_avatars_do_not_consume_the_preview_texture_budget() {
    let ctx = egui::Context::default();
    let mut cache = ImageCache::default();
    let keys = (0..(MAX_PREVIEW_TEXTURES + 8))
        .map(|index| ImageKey::user_avatar(format!("user-{index}")))
        .collect::<Vec<_>>();
    for (index, key) in keys.iter().enumerate() {
        let texture = ctx.load_texture(
            format!("avatar-test-{index}"),
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 0, 0, 255]),
            egui::TextureOptions::NEAREST,
        );
        cache.insert(key.clone(), texture);
    }
    for key in &keys {
        assert!(matches!(cache.slot(key), ImageSlot::Ready(_)));
    }
}

#[test]
fn permanently_missing_images_are_not_retried() {
    let mut cache = ImageCache::default();
    let key = ImageKey::user_avatar("user");
    assert!(cache.request(key.clone()));
    cache.fail_permanently(key.clone());
    assert!(matches!(cache.slot(&key), ImageSlot::Failed));

    if let Some(entry) = cache.entries.get_mut(&key) {
        entry.state = ImageState::Failed(None);
    }
    assert!(matches!(cache.slot(&key), ImageSlot::Failed));
}

#[test]
fn failed_images_are_retried_after_the_cooldown() {
    let mut cache = ImageCache::default();
    let key = ImageKey::user_avatar("user");
    assert!(cache.request(key.clone()));
    cache.fail(key.clone());
    assert!(matches!(cache.slot(&key), ImageSlot::Failed));

    if let Some(entry) = cache.entries.get_mut(&key) {
        entry.state =
            ImageState::Failed(Some(Instant::now() - FAILED_RETRY - Duration::from_secs(1)));
    }
    assert!(matches!(cache.slot(&key), ImageSlot::Missing));
    assert!(cache.request(key));
}

#[test]
fn abandoning_pending_images_releases_the_queue() {
    let mut cache = ImageCache::default();
    for index in 0..MAX_PENDING_IMAGES {
        assert!(cache.request(ImageKey::preview(format!("file-{index}"))));
    }
    assert!(!cache.request(ImageKey::preview("overflow")));
    cache.abandon_pending();
    assert!(cache.request(ImageKey::preview("overflow")));
}

#[test]
fn pending_queue_is_bounded() {
    let mut cache = ImageCache::default();
    for index in 0..MAX_PENDING_IMAGES {
        assert!(cache.request(ImageKey::preview(format!("file-{index}"))));
    }
    assert!(!cache.request(ImageKey::preview("overflow")));
}

#[test]
fn originals_jump_ahead_of_queued_previews() {
    let mut cache = ImageCache::default();
    let preview = ImageKey::preview("preview");
    let original = ImageKey::original("original");
    assert!(cache.request(preview.clone()));
    assert!(cache.request(original.clone()));
    assert_eq!(cache.pop_queued(), Some(original));
    assert_eq!(cache.pop_queued(), Some(preview));
}

#[test]
fn peek_does_not_refresh_the_lru_timestamp() {
    let mut cache = ImageCache::default();
    let key = ImageKey::preview("file");
    assert!(cache.request(key.clone()));
    let before = cache.tick;
    assert!(matches!(cache.peek(&key), ImageSlot::Loading));
    assert_eq!(cache.tick, before);
    assert!(matches!(cache.slot(&key), ImageSlot::Loading));
    assert_eq!(cache.tick, before + 1);
}

#[test]
fn cancelled_requests_can_be_queued_again() {
    let mut cache = ImageCache::default();
    let key = ImageKey::preview("file");
    assert!(cache.request(key.clone()));
    cache.cancel_queued();
    assert!(matches!(cache.peek(&key), ImageSlot::Missing));
    assert!(cache.request(key));
}

#[test]
fn texture_cache_evicts_the_oldest() {
    let ctx = egui::Context::default();
    let mut cache = ImageCache::default();
    for index in 0..(MAX_PREVIEW_TEXTURES + 2) {
        let key = ImageKey::preview(format!("file-{index}"));

        let _ = cache.slot(&key);
        let texture = ctx.load_texture(
            format!("test-{index}"),
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[index as u8, 0, 0, 255]),
            egui::TextureOptions::NEAREST,
        );
        cache.insert(key, texture);
    }
    let textures = cache
        .entries
        .values()
        .filter(|entry| matches!(entry.state, ImageState::Ready(_)))
        .count();
    assert!(textures <= MAX_PREVIEW_TEXTURES, "{textures}");
}

#[test]
fn decodes_a_small_png() {
    let image = image::RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]));
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    let decoded = decode_image(&bytes, 1024).unwrap();
    assert_eq!((decoded.width, decoded.height), (4, 2));
    assert_eq!(decoded.rgba.len(), 4 * 2 * 4);
}

#[test]
fn rejects_corrupt_image_bytes() {
    assert!(decode_image(b"this is not an image", 1024).is_err());
}

#[test]
fn downsamples_large_previews() {
    let image = image::RgbaImage::from_pixel(1200, 600, image::Rgba([1, 2, 3, 255]));
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    let decoded = decode_image(&bytes, 1024).unwrap();
    assert_eq!((decoded.width, decoded.height), (1024, 512));
}

#[test]
fn preview_decode_side_tracks_the_display_pixel_ratio() {
    assert_eq!(preview_decode_side(1.0), 480);
    assert_eq!(preview_decode_side(2.0), 960);

    assert_eq!(preview_decode_side(0.0), 480);
    assert_eq!(preview_decode_side(f32::NAN), 480);

    assert_eq!(preview_decode_side(4.0), MAX_PREVIEW_TEXTURE_SIDE);
}
