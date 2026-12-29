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

#[test]
fn decoded_images_are_bounded() {
    let mut cache = LoaderCache::default();
    let image = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [1, 1],
        &[255, 255, 255, 255],
    ));
    for index in 0..(MAX_DECODED_IMAGES + 10) {
        let uri = format!("emoji-custom://{index}");
        cache.decoded.insert(uri.clone(), image.clone());
        cache.decoded_order.push_back(uri);
        cache.trim_decoded();
    }
    assert_eq!(cache.decoded.len(), MAX_DECODED_IMAGES);
    assert_eq!(cache.decoded_order.len(), MAX_DECODED_IMAGES);
}

#[test]
fn evicted_textures_keep_their_decoded_images() {
    let ctx = egui::Context::default();
    let mut cache = LoaderCache::default();
    let image = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [1, 1],
        &[255, 255, 255, 255],
    ));
    let mut uris = Vec::new();
    for index in 0..=MAX_TEXTURES {
        let uri = format!("emoji-custom://{index}");
        let texture =
            ctx.load_texture(uri.clone(), (*image).clone(), egui::TextureOptions::NEAREST);
        cache.decoded.insert(uri.clone(), image.clone());
        cache.decoded_order.push_back(uri.clone());
        let _ = cache.insert(&uri, texture);
        uris.push(uri);
    }
    assert!(!cache.textures.contains_key(&uris[0]));
    assert!(cache.decoded.contains_key(&uris[0]));
}
