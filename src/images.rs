use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::{ApiError, FileVariant};

pub const MAX_PREVIEW_TEXTURE_SIDE: u32 = 1024;

pub const MAX_ORIGINAL_TEXTURE_SIDE: u32 = 2048;

pub const MAX_CLIPBOARD_IMAGE_SIDE: u32 = 4096;

pub const MAX_PREVIEW_TEXTURE_BYTES: usize = 48 * 1024 * 1024;
pub const MAX_PREVIEW_TEXTURES: usize = 32;

pub const MAX_PENDING_IMAGES: usize = 16;

const MAX_IMAGE_ENTRIES: usize = 512;
const MAX_CUSTOM_EMOJI_TEXTURES: usize = 256;
const MAX_CUSTOM_EMOJI_TEXTURE_BYTES: usize = 8 * 1024 * 1024;
const FAILED_RETRY: Duration = Duration::from_secs(30);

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

    pub fn user_avatar(user_id: impl Into<String>) -> Self {
        Self {
            file_id: user_id.into(),
            variant: FileVariant::UserAvatar,
        }
    }

    pub fn custom_emoji(emoji_id: impl Into<String>) -> Self {
        Self {
            file_id: emoji_id.into(),
            variant: FileVariant::CustomEmoji,
        }
    }

    pub fn texture_name(&self) -> String {
        format!("image:{:?}:{}", self.variant, self.file_id)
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
    Failed(Option<Instant>),
}

struct ImageEntry {
    state: ImageState,
    last_used: u64,
}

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
    tick: u64,
}

impl ImageCache {
    pub fn slot(&mut self, key: &ImageKey) -> ImageSlot<'_> {
        self.tick = self.tick.wrapping_add(1);
        let retry_failed = self.entries.get(key).is_some_and(|entry| {
            matches!(entry.state, ImageState::Failed(Some(at)) if at.elapsed() >= FAILED_RETRY)
        });
        if retry_failed {
            self.entries.remove(key);
        }
        if let Some(entry) = self.entries.get_mut(key) {
            entry.last_used = self.tick;
        }
        self.peek(key)
    }

    pub fn ready_or_request(&mut self, key: &ImageKey) -> Option<egui::TextureHandle> {
        let ready = match self.slot(key) {
            ImageSlot::Ready(texture) => Some(texture.clone()),
            _ => None,
        };
        if ready.is_none() {
            self.request(key.clone());
        }
        ready
    }

    pub fn peek(&self, key: &ImageKey) -> ImageSlot<'_> {
        let Some(entry) = self.entries.get(key) else {
            return ImageSlot::Missing;
        };
        match &entry.state {
            ImageState::Queued | ImageState::Loading => ImageSlot::Loading,
            ImageState::Ready(texture) => ImageSlot::Ready(texture),
            ImageState::Failed(_) => ImageSlot::Failed,
        }
    }

    pub fn request(&mut self, key: ImageKey) -> bool {
        if self.entries.contains_key(&key) {
            return false;
        }

        if matches!(
            key.variant,
            FileVariant::Preview | FileVariant::UserAvatar | FileVariant::CustomEmoji
        ) && self.pending() >= MAX_PENDING_IMAGES
        {
            return false;
        }
        self.entries.insert(
            key.clone(),
            ImageEntry {
                state: ImageState::Queued,
                last_used: 0,
            },
        );

        if key.variant == FileVariant::Original {
            self.queued.push_front(key);
        } else {
            self.queued.push_back(key);
        }
        self.trim_entries();
        true
    }

    pub fn retry(&mut self, key: &ImageKey) {
        if matches!(
            self.entries.get(key).map(|entry| &entry.state),
            Some(ImageState::Failed(_))
        ) {
            self.entries.remove(key);
        }
    }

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
        self.entries.insert(
            key,
            ImageEntry {
                state: ImageState::Ready(texture),
                last_used: self.tick,
            },
        );
        self.trim_textures();
        self.trim_custom_emoji();
        self.trim_entries();
    }

    pub fn fail(&mut self, key: ImageKey) {
        self.loading.remove(&key);
        self.entries.insert(
            key,
            ImageEntry {
                state: ImageState::Failed(Some(Instant::now())),
                last_used: self.tick,
            },
        );
        self.trim_entries();
    }

    pub fn fail_permanently(&mut self, key: ImageKey) {
        self.loading.remove(&key);
        self.entries.insert(
            key,
            ImageEntry {
                state: ImageState::Failed(None),
                last_used: self.tick,
            },
        );
        self.trim_entries();
    }

    pub fn forget(&mut self, key: &ImageKey) {
        if let Some(handle) = self.loading.remove(key) {
            handle.abort();
        }
        self.queued.retain(|queued| queued != key);
        self.entries.remove(key);
    }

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
    }

    pub fn abandon_pending(&mut self) {
        self.queued.clear();
        for (_, handle) in self.loading.drain() {
            handle.abort();
        }
        self.entries
            .retain(|_, entry| !matches!(entry.state, ImageState::Queued | ImageState::Loading));
    }

    fn pending(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| matches!(entry.state, ImageState::Queued | ImageState::Loading))
            .count()
    }

    fn trim_textures(&mut self) {
        loop {
            let (textures, preview_bytes) = self
                .entries
                .iter()
                .filter(|(key, _)| key.variant == FileVariant::Preview)
                .fold((0, 0), |(count, bytes), (_, entry)| match &entry.state {
                    ImageState::Ready(texture) => (count + 1, bytes + texture.byte_size()),
                    _ => (count, bytes),
                });
            if textures <= MAX_PREVIEW_TEXTURES && preview_bytes <= MAX_PREVIEW_TEXTURE_BYTES {
                break;
            }
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(key, entry)| {
                    key.variant == FileVariant::Preview
                        && matches!(entry.state, ImageState::Ready(_))
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    fn trim_custom_emoji(&mut self) {
        loop {
            let mut count = 0;
            let mut bytes = 0;
            for (key, entry) in &self.entries {
                if key.variant == FileVariant::CustomEmoji
                    && let ImageState::Ready(texture) = &entry.state
                {
                    count += 1;
                    bytes += texture.byte_size();
                }
            }
            if count <= MAX_CUSTOM_EMOJI_TEXTURES && bytes <= MAX_CUSTOM_EMOJI_TEXTURE_BYTES {
                break;
            }
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(key, entry)| {
                    key.variant == FileVariant::CustomEmoji
                        && matches!(entry.state, ImageState::Ready(_))
                })
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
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

pub fn preview_decode_side(pixels_per_point: f32) -> u32 {
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    let side = (ATTACHMENT_MAX_WIDTH * ppp).ceil() as u32;
    side.clamp(64, MAX_PREVIEW_TEXTURE_SIDE)
}

pub fn avatar_decode_side(pixels_per_point: f32) -> u32 {
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    ((128.0 * ppp).ceil() as u32).clamp(64, 256)
}

pub fn emoji_decode_side(pixels_per_point: f32) -> u32 {
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    ((32.0 * ppp).ceil() as u32).clamp(32, 128)
}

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

fn decode_byte_limit(max_side: u32) -> u64 {
    if max_side >= MAX_ORIGINAL_TEXTURE_SIDE {
        128 * 1024 * 1024
    } else {
        64 * 1024 * 1024
    }
}

pub fn decode_image(bytes: &[u8], max_side: u32) -> Result<DecodedImage, ApiError> {
    use image::ImageDecoder as _;

    let decode_limit = decode_byte_limit(max_side);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| ApiError::Decode(format!("could not detect image format: {error}")))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(decode_limit);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| ApiError::Decode(format!("could not start image decoder: {error}")))?;

    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    if decoder.total_bytes() > decode_limit {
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

    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(DecodedImage {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

#[cfg(test)]
#[path = "tests/images.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/images_custom_emoji.rs"]
mod custom_emoji_tests;
