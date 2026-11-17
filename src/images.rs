//! Bounded in-memory image cache.
//!
//! Images are decoded off the UI thread and uploaded as egui textures only
//! after they arrive. The cache is deliberately memory-only: nothing is written
//! to disk, and both queued loads and textures are dropped when the session
//! ends. The texture LRU keeps long channels from growing the GPU footprint
//! without bound.

use std::collections::{HashMap, VecDeque};

use eframe::egui;

use crate::mattermost::{ApiError, FileVariant};

/// Ceiling on the longest side of a decoded preview texture, in physical
/// pixels. Previews are drawn at most [`ATTACHMENT_MAX_WIDTH`] points wide, so
/// [`preview_decode_side`] sizes the decode to the display; this bound only
/// guards very high pixel ratios and keeps a single texture bounded.
pub const MAX_PREVIEW_TEXTURE_SIDE: u32 = 1024;
/// Longest side of an original image opened in the viewer.
pub const MAX_ORIGINAL_TEXTURE_SIDE: u32 = 2048;
/// Texture budget for previews shown in message cards.
pub const MAX_PREVIEW_TEXTURE_BYTES: usize = 48 * 1024 * 1024;
pub const MAX_PREVIEW_TEXTURES: usize = 32;
/// Upper bound on queued/in-flight previews. Only visible images are enqueued,
/// so this mainly protects against a very tall window with many attachments.
pub const MAX_PENDING_IMAGES: usize = 16;
/// Upper bound on cache entries, including failed ones.
const MAX_IMAGE_ENTRIES: usize = 256;

const ATTACHMENT_MAX_WIDTH: f32 = 480.0;
const ATTACHMENT_MAX_HEIGHT: f32 = 360.0;
const UNKNOWN_ATTACHMENT_SIZE: egui::Vec2 = egui::vec2(240.0, 160.0);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageKey {
    pub file_id: String,
    pub variant: FileVariant,
}

impl ImageKey {
    pub fn preview(file_id: impl Into<String>) -> Self {
        Self {
            file_id: file_id.into(),
            variant: FileVariant::Preview,
        }
    }

    pub fn original(file_id: impl Into<String>) -> Self {
        Self {
            file_id: file_id.into(),
            variant: FileVariant::Original,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl DecodedImage {
    pub fn into_color_image(self) -> egui::ColorImage {
        egui::ColorImage::from_rgba_unmultiplied(
            [self.width as usize, self.height as usize],
            &self.rgba,
        )
    }
}

enum ImageState {
    Queued,
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

struct ImageEntry {
    state: ImageState,
    last_used: u64,
}

/// What the message card should draw for a key.
pub enum ImageSlot<'a> {
    Ready(&'a egui::TextureHandle),
    Loading,
    Failed,
    Missing,
}

#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<ImageKey, ImageEntry>,
    queued: VecDeque<ImageKey>,
    loading: HashMap<ImageKey, tokio::task::AbortHandle>,
    texture_bytes: usize,
    tick: u64,
}

impl ImageCache {
    /// Looks up an image and refreshes its LRU timestamp.
    pub fn slot(&mut self, key: &ImageKey) -> ImageSlot<'_> {
        self.tick = self.tick.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(key) {
            entry.last_used = self.tick;
        }
        self.peek(key)
    }

    /// Looks up an image without refreshing its LRU timestamp.
    ///
    /// ScrollArea lays out every card, including cards far outside the
    /// viewport. Touching those entries would let offscreen images compete
    /// with visible ones for the texture budget, so clipped cards use `peek`.
    pub fn peek(&self, key: &ImageKey) -> ImageSlot<'_> {
        let Some(entry) = self.entries.get(key) else {
            return ImageSlot::Missing;
        };
        match &entry.state {
            ImageState::Queued | ImageState::Loading => ImageSlot::Loading,
            ImageState::Ready(texture) => ImageSlot::Ready(texture),
            ImageState::Failed => ImageSlot::Failed,
        }
    }

    /// Marks an image for loading if it is not already known. Returns true when
    /// a new request was queued.
    pub fn request(&mut self, key: ImageKey) -> bool {
        if self.entries.contains_key(&key) {
            return false;
        }
        // The viewer's original is a single high-priority request and must not
        // be starved by a queue full of message previews.
        if key.variant == FileVariant::Preview && self.pending() >= MAX_PENDING_IMAGES {
            return false;
        }
        self.entries.insert(
            key.clone(),
            ImageEntry {
                state: ImageState::Queued,
                last_used: 0,
            },
        );
        // The viewer's original is a single request the user is actively
        // waiting for; previews in the same queue are decoration.
        if key.variant == FileVariant::Original {
            self.queued.push_front(key);
        } else {
            self.queued.push_back(key);
        }
        self.trim_entries();
        true
    }

    /// Forgets a failed image so the next [`Self::request`] can retry it.
    pub fn retry(&mut self, key: &ImageKey) {
        if matches!(
            self.entries.get(key).map(|entry| &entry.state),
            Some(ImageState::Failed)
        ) {
            self.entries.remove(key);
        }
    }

    /// Takes the next queued key and moves it to the loading state.
    pub fn pop_queued(&mut self) -> Option<ImageKey> {
        while let Some(key) = self.queued.pop_front() {
            if let Some(entry) = self.entries.get_mut(&key)
                && matches!(entry.state, ImageState::Queued)
            {
                entry.state = ImageState::Loading;
                return Some(key);
            }
        }
        None
    }

    pub fn loading_started(&mut self, key: ImageKey, handle: tokio::task::AbortHandle) {
        if let Some(previous) = self.loading.insert(key, handle) {
            previous.abort();
        }
    }

    pub fn load_finished(&mut self, key: &ImageKey) {
        self.loading.remove(key);
    }

    pub fn insert(&mut self, key: ImageKey, texture: egui::TextureHandle) {
        self.loading.remove(&key);
        let texture_bytes = texture.byte_size();
        let previous = self.entries.insert(
            key,
            ImageEntry {
                state: ImageState::Ready(texture),
                last_used: self.tick,
            },
        );
        if let Some(previous) = previous
            && let ImageState::Ready(texture) = previous.state
        {
            self.texture_bytes = self.texture_bytes.saturating_sub(texture.byte_size());
        }
        self.texture_bytes = self.texture_bytes.saturating_add(texture_bytes);
        self.trim_textures();
        self.trim_entries();
    }

    pub fn fail(&mut self, key: ImageKey) {
        self.loading.remove(&key);
        let previous = self.entries.insert(
            key,
            ImageEntry {
                state: ImageState::Failed,
                last_used: self.tick,
            },
        );
        if let Some(previous) = previous
            && let ImageState::Ready(texture) = previous.state
        {
            self.texture_bytes = self.texture_bytes.saturating_sub(texture.byte_size());
        }
        self.trim_entries();
    }

    /// Removes an entry and aborts a load that is still in flight. Used for the
    /// viewer's original, which is not kept in the shared cache.
    pub fn forget(&mut self, key: &ImageKey) {
        if let Some(handle) = self.loading.remove(key) {
            handle.abort();
        }
        self.queued.retain(|queued| queued != key);
        if let Some(entry) = self.entries.remove(key)
            && let ImageState::Ready(texture) = entry.state
        {
            self.texture_bytes = self.texture_bytes.saturating_sub(texture.byte_size());
        }
    }

    /// Drops queued work that has not started yet. In-flight requests are left
    /// alone and will either populate the cache or report their failure.
    pub fn cancel_queued(&mut self) {
        self.queued.clear();
        self.entries
            .retain(|_, entry| !matches!(entry.state, ImageState::Queued));
    }

    pub fn clear(&mut self) {
        self.queued.clear();
        for (_, handle) in self.loading.drain() {
            handle.abort();
        }
        self.entries.clear();
        self.texture_bytes = 0;
    }

    fn pending(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| matches!(entry.state, ImageState::Queued | ImageState::Loading))
            .count()
    }

    fn trim_textures(&mut self) {
        loop {
            let textures = self
                .entries
                .values()
                .filter(|entry| matches!(entry.state, ImageState::Ready(_)))
                .count();
            if textures <= MAX_PREVIEW_TEXTURES && self.texture_bytes <= MAX_PREVIEW_TEXTURE_BYTES {
                break;
            }
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(_, entry)| matches!(entry.state, ImageState::Ready(_)))
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest)
                && let ImageState::Ready(texture) = entry.state
            {
                self.texture_bytes = self.texture_bytes.saturating_sub(texture.byte_size());
            }
        }
    }

    fn trim_entries(&mut self) {
        while self.entries.len() > MAX_IMAGE_ENTRIES {
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(_, entry)| {
                    !matches!(entry.state, ImageState::Queued | ImageState::Loading)
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.forget(&oldest);
        }
    }
}

/// Decode size (longest side, physical pixels) for a preview texture. The card
/// never draws a preview wider than [`ATTACHMENT_MAX_WIDTH`] points, so the
/// decode is sized to that width on the current display rather than a fixed
/// size; this keeps the GPU and CPU footprint small on 1x displays while
/// staying sharp on HiDPI. Invalid pixel ratios fall back to 1.0.
pub fn preview_decode_side(pixels_per_point: f32) -> u32 {
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    let side = (ATTACHMENT_MAX_WIDTH * ppp).ceil() as u32;
    side.clamp(64, MAX_PREVIEW_TEXTURE_SIDE)
}

/// Sizes an attachment inside a message card. The result never exceeds the
/// available width nor the attachment maxima, and small images are not
/// upscaled. Image dimensions are in physical pixels and are converted to
/// points so HiDPI screens do not show unexpectedly large pictures.
pub fn fit_attachment_size(
    natural: (u32, u32),
    available_width: f32,
    pixels_per_point: f32,
) -> egui::Vec2 {
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    let natural = if natural.0 > 0 && natural.1 > 0 {
        egui::vec2(natural.0 as f32 / ppp, natural.1 as f32 / ppp)
    } else {
        UNKNOWN_ATTACHMENT_SIZE
    };
    let max_width = ATTACHMENT_MAX_WIDTH.min(available_width.max(1.0));
    let max_height = ATTACHMENT_MAX_HEIGHT;
    let scale = (max_width / natural.x).min(max_height / natural.y).min(1.0);
    egui::vec2(natural.x * scale, natural.y * scale)
}

/// Decodes an image and downsamples it so its longest side is at most
/// `max_side`. Callers pick the side from the target use: previews use
/// [`preview_decode_side`], originals use [`MAX_ORIGINAL_TEXTURE_SIDE`].
pub fn decode_image(bytes: &[u8], max_side: u32) -> Result<DecodedImage, ApiError> {
    use image::ImageDecoder as _;

    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| ApiError::Decode(format!("could not detect image format: {error}")))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| ApiError::Decode(format!("could not start image decoder: {error}")))?;
    // Phone photos commonly store orientation in EXIF rather than rotating
    // pixels. The server preview is already upright, but the original is not.
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    if decoder.total_bytes() > 64 * 1024 * 1024 {
        return Err(ApiError::Decode(
            "image is too large to decode safely".to_owned(),
        ));
    }
    let mut image = image::DynamicImage::from_decoder(decoder)
        .map_err(|error| ApiError::Decode(format!("could not decode image: {error}")))?;
    image.apply_orientation(orientation);
    let longest = image.width().max(image.height());
    let image = if longest > max_side {
        let scale = max_side as f32 / longest as f32;
        image.resize(
            ((image.width() as f32 * scale).round() as u32).max(1),
            ((image.height() as f32 * scale).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    // `into_rgba8` moves the buffer for RGBA inputs; `to_rgba8` would clone
    // up to the full decode allocation just before the texture is uploaded.
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(DecodedImage {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

#[cfg(test)]
mod tests {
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
            // Touch the key so each insertion gets a distinct LRU timestamp.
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
        // Invalid or absent pixel ratios fall back to 1.0.
        assert_eq!(preview_decode_side(0.0), 480);
        assert_eq!(preview_decode_side(f32::NAN), 480);
        // Very high ratios are still capped by the absolute ceiling.
        assert_eq!(preview_decode_side(4.0), MAX_PREVIEW_TEXTURE_SIDE);
    }
}
