use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use eframe::egui;
use egui::load::{LoadError, SizedTexture, TextureLoadResult, TextureLoader, TexturePoll};

use crate::emoji;
use crate::images::{decode_image, emoji_decode_side};
use crate::mattermost::{ApiClient, FileVariant};

pub(super) const SYSTEM_SCHEME: &str = emoji::EMOJI_SCHEME;
pub(super) const CUSTOM_SCHEME: &str = emoji::CUSTOM_EMOJI_SCHEME;

const MAX_TEXTURES: usize = 256;

#[derive(Default)]
struct LoaderCache {
    textures: HashMap<String, egui::TextureHandle>,
    order: VecDeque<String>,
    decoded: HashMap<String, Arc<egui::ColorImage>>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    handles: HashMap<String, tokio::task::AbortHandle>,
}

impl LoaderCache {
    fn touch(&mut self, uri: &str) {
        if let Some(index) = self.order.iter().position(|entry| entry == uri) {
            self.order.remove(index);
        }
        self.order.push_back(uri.to_owned());
    }

    fn texture(&mut self, uri: &str) -> Option<egui::TextureHandle> {
        let texture = self.textures.get(uri).cloned()?;
        self.touch(uri);
        Some(texture)
    }

    fn insert(&mut self, uri: &str, texture: egui::TextureHandle) -> egui::TextureHandle {
        self.textures.insert(uri.to_owned(), texture.clone());
        self.touch(uri);
        while self.order.len() > MAX_TEXTURES {
            if let Some(oldest) = self.order.pop_front() {
                self.textures.remove(&oldest);
            }
        }
        texture
    }

    fn clear(&mut self) {
        for (_, handle) in self.handles.drain() {
            handle.abort();
        }
        self.textures.clear();
        self.order.clear();
        self.decoded.clear();
        self.pending.clear();
        self.failed.clear();
    }
}

pub(super) struct EmojiImageLoader {
    runtime: tokio::runtime::Handle,
    api: Mutex<Option<ApiClient>>,
    cache: Arc<Mutex<LoaderCache>>,
    generation: Arc<AtomicU64>,
}

impl EmojiImageLoader {
    pub(super) fn new(runtime: tokio::runtime::Handle) -> Self {
        Self {
            runtime,
            api: Mutex::new(None),
            cache: Arc::new(Mutex::new(LoaderCache::default())),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(super) fn set_api(&self, api: Option<ApiClient>) {
        *lock(&self.api) = api;
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn clear(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        lock(&self.cache).clear();
    }

    fn system_texture(
        &self,
        ctx: &egui::Context,
        uri: &str,
        id: &str,
        options: egui::TextureOptions,
    ) -> TextureLoadResult {
        let size = emoji_size(ctx);
        let mut cache = lock(&self.cache);
        if let Some(texture) = cache.texture(uri) {
            return Ok(ready(texture, size));
        }
        let Some(entry) = id.parse::<usize>().ok().and_then(emoji::entry_by_id) else {
            return Err(LoadError::NotSupported);
        };
        let Some(png) = emoji::png(entry) else {
            return Err(LoadError::Loading("missing emoji image".to_owned()));
        };
        let decoded = decode_image(png, emoji_decode_side(ctx.pixels_per_point()))
            .map_err(|error| LoadError::Loading(error.to_string()))?;
        let texture = ctx.load_texture(uri.to_owned(), decoded.into_color_image(), options);
        let texture = cache.insert(uri, texture);
        Ok(ready(texture, size))
    }

    fn custom_texture(
        &self,
        ctx: &egui::Context,
        uri: &str,
        id: &str,
        options: egui::TextureOptions,
    ) -> TextureLoadResult {
        let size = emoji_size(ctx);
        let max_side = emoji_decode_side(ctx.pixels_per_point());
        let mut cache = lock(&self.cache);
        if let Some(texture) = cache.texture(uri) {
            return Ok(ready(texture, size));
        }
        if let Some(image) = cache.decoded.remove(uri) {
            let texture = ctx.load_texture(uri.to_owned(), (*image).clone(), options);
            let texture = cache.insert(uri, texture);
            return Ok(ready(texture, size));
        }
        if cache.failed.contains(uri) {
            return Err(LoadError::Loading(
                "custom emoji image is unavailable".to_owned(),
            ));
        }
        if cache.pending.contains(uri) {
            return Ok(pending(size));
        }
        let Some(api) = lock(&self.api).clone() else {
            return Ok(pending(size));
        };
        cache.pending.insert(uri.to_owned());
        drop(cache);

        let cache_handle = Arc::clone(&self.cache);
        let generation_handle = Arc::clone(&self.generation);
        let generation = self.generation.load(Ordering::Relaxed);
        let ctx_handle = ctx.clone();
        let key = uri.to_owned();
        let task_key = key.clone();
        let emoji_id = id.to_owned();
        let handle = self.runtime.spawn(async move {
            let bytes = match api.file_bytes(&emoji_id, FileVariant::CustomEmoji).await {
                Ok(bytes) => bytes,
                Err(_) => {
                    let mut cache = lock(&cache_handle);
                    cache.pending.remove(&task_key);
                    cache.handles.remove(&task_key);
                    if generation == generation_handle.load(Ordering::Relaxed) {
                        cache.failed.insert(task_key);
                    }
                    ctx_handle.request_repaint();
                    return;
                }
            };
            let decoded = tokio::task::spawn_blocking(move || decode_image(&bytes, max_side))
                .await
                .ok()
                .and_then(Result::ok);
            let mut cache = lock(&cache_handle);
            cache.pending.remove(&task_key);
            cache.handles.remove(&task_key);
            if generation != generation_handle.load(Ordering::Relaxed) {
                return;
            }
            match decoded {
                Some(image) => {
                    cache
                        .decoded
                        .insert(task_key, Arc::new(image.into_color_image()));
                }
                None => {
                    cache.failed.insert(task_key);
                }
            }
            ctx_handle.request_repaint();
        });
        lock(&self.cache).handles.insert(key, handle.abort_handle());
        Ok(pending(size))
    }
}

impl TextureLoader for EmojiImageLoader {
    fn id(&self) -> &str {
        concat!(module_path!(), "::EmojiImageLoader")
    }

    fn load(
        &self,
        ctx: &egui::Context,
        uri: &str,
        options: egui::TextureOptions,
        _size_hint: egui::load::SizeHint,
    ) -> TextureLoadResult {
        if let Some(id) = uri.strip_prefix(SYSTEM_SCHEME) {
            return self.system_texture(ctx, uri, id, options);
        }
        if let Some(id) = uri.strip_prefix(CUSTOM_SCHEME) {
            return self.custom_texture(ctx, uri, id, options);
        }
        Err(LoadError::NotSupported)
    }

    fn forget(&self, uri: &str) {
        let mut cache = lock(&self.cache);
        if let Some(handle) = cache.handles.remove(uri) {
            handle.abort();
        }
        cache.pending.remove(uri);
        cache.textures.remove(uri);
        cache.decoded.remove(uri);
        cache.failed.remove(uri);
        cache.order.retain(|entry| entry != uri);
    }

    fn forget_all(&self) {
        lock(&self.cache).clear();
    }

    fn byte_size(&self) -> usize {
        let cache = lock(&self.cache);
        let textures = cache
            .textures
            .values()
            .map(|texture| texture.byte_size())
            .sum::<usize>();
        let decoded = cache
            .decoded
            .values()
            .map(|image| image.pixels.len() * std::mem::size_of::<egui::Color32>())
            .sum::<usize>();
        textures + decoded
    }
}

fn ready(texture: egui::TextureHandle, size: f32) -> TexturePoll {
    TexturePoll::Ready {
        texture: SizedTexture::new(texture.id(), egui::vec2(size, size)),
    }
}

fn pending(size: f32) -> TexturePoll {
    TexturePoll::Pending {
        size: Some(egui::vec2(size, size)),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn emoji_size(ctx: &egui::Context) -> f32 {
    ctx.style_of(ctx.theme())
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|font| font.size)
        .unwrap_or(14.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loader() -> Arc<EmojiImageLoader> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        Arc::new(EmojiImageLoader::new(runtime.handle().clone()))
    }

    #[test]
    fn known_schemes_load_and_unknown_ones_are_rejected() {
        let ctx = egui::Context::default();
        let loader = loader();
        ctx.add_texture_loader(loader.clone());

        let system = ctx.try_load_texture(
            "emoji://0",
            egui::TextureOptions::LINEAR,
            egui::load::SizeHint::default(),
        );
        assert!(matches!(system, Ok(TexturePoll::Ready { .. })));

        let custom = ctx.try_load_texture(
            "emoji-custom://emoji-id",
            egui::TextureOptions::LINEAR,
            egui::load::SizeHint::default(),
        );
        assert!(matches!(custom, Ok(TexturePoll::Pending { .. })));

        let other = ctx.try_load_texture(
            "https://example.com/x.png",
            egui::TextureOptions::LINEAR,
            egui::load::SizeHint::default(),
        );
        assert!(other.is_err());
    }

    #[test]
    fn clearing_the_loader_drops_cached_textures() {
        let ctx = egui::Context::default();
        let loader = loader();
        let _ = loader.load(
            &ctx,
            "emoji://0",
            egui::TextureOptions::LINEAR,
            egui::load::SizeHint::default(),
        );
        assert!(!lock(&loader.cache).textures.is_empty());
        loader.clear();
        assert!(lock(&loader.cache).textures.is_empty());
    }
}
