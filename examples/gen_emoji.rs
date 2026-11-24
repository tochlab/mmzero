use std::collections::HashMap;
use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use futures_util::stream::{self, StreamExt};
use image::{ExtendedColorType, ImageEncoder};
use serde::{Deserialize, Serialize};
const FLUENT_COMMIT: &str = "1ffb34c752ecf5d402f04cfb4b392c77f57c54bc";
const EMOJI_DATA_URL: &str = "https://cdn.jsdelivr.net/npm/emoji-datasource@16.0.0/emoji.json";
const FLUENT_TREE_URL: &str = "https://api.github.com/repos/microsoft/fluentui-emoji/git/trees";
const FLUENT_RAW_URL: &str = "https://raw.githubusercontent.com/microsoft/fluentui-emoji";
const TILE: u32 = 48;
const FETCH_CONCURRENCY: usize = 12;
const MAX_KEYWORDS: usize = 16;
const MAX_KEYWORD_CHARS: usize = 48;

#[derive(Deserialize)]
struct EmojiData {
    name: String,
    unified: String,
    short_name: String,
    #[serde(default)]
    short_names: Vec<String>,
    category: String,
    sort_order: i64,
    #[serde(default)]
    skin_variations: std::collections::BTreeMap<String, SkinVariation>,
}

#[derive(Deserialize)]
struct SkinVariation {
    unified: String,
}

#[derive(Deserialize, Default)]
struct Metadata {
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    tts: String,
    #[serde(default)]
    unicode: String,
}

#[derive(Deserialize)]
struct Tree {
    tree: Vec<TreeEntry>,
    #[serde(default)]
    truncated: bool,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
}

#[derive(Serialize)]
struct Index {
    version: u32,
    size: u32,
    source: String,
    emoji: Vec<IndexEntry>,
    sequences: std::collections::BTreeMap<String, usize>,
}

#[derive(Serialize)]
struct IndexEntry {
    names: Vec<String>,
    keywords: Vec<String>,
    category: String,
    order: i64,
    offset: usize,
    len: usize,
}

struct Source {
    svg_path: String,
    metadata: Metadata,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let limit = std::env::args()
        .skip_while(|arg| arg != "--limit")
        .nth(1)
        .and_then(|value| value.parse::<usize>().ok());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let output = if limit.is_some() {
        root.join("target/emoji-sample")
    } else {
        root.join("assets/emoji")
    };
    std::fs::create_dir_all(&output)?;
    let cache = root.join("target/emoji-gen-cache");
    std::fs::create_dir_all(&cache)?;

    let client = reqwest::Client::builder()
        .user_agent("mmzero-emoji-generator")
        .build()?;

    eprintln!("fetching emoji-datasource");
    let emoji_data: Vec<EmojiData> =
        serde_json::from_slice(&fetch(&client, &cache, EMOJI_DATA_URL).await?)?;

    eprintln!("fetching fluentui-emoji tree");
    let tree_url = format!("{FLUENT_TREE_URL}/{FLUENT_COMMIT}?recursive=1");
    let tree: Tree = serde_json::from_slice(&fetch(&client, &cache, &tree_url).await?)?;
    if tree.truncated {
        return Err("GitHub returned a truncated tree".into());
    }

    let mut colored: HashMap<&str, &str> = HashMap::new();
    let mut default_colored: HashMap<&str, &str> = HashMap::new();
    for entry in &tree.tree {
        let parts = entry.path.split('/').collect::<Vec<_>>();
        if parts.len() == 4
            && parts[0] == "assets"
            && parts[2] == "Color"
            && parts[3].ends_with(".svg")
        {
            colored.insert(parts[1], entry.path.as_str());
        } else if parts.len() == 5
            && parts[0] == "assets"
            && parts[2] == "Default"
            && parts[3] == "Color"
            && parts[4].ends_with(".svg")
        {
            default_colored.insert(parts[1], entry.path.as_str());
        }
    }
    eprintln!(
        "fluent directories: {} with a top-level Color, {} with a Default Color",
        colored.len(),
        default_colored.len()
    );

    let mut directories = Vec::new();
    for (dir, path) in &colored {
        directories.push((*dir, *path));
    }
    for (dir, path) in &default_colored {
        if !colored.contains_key(dir) {
            directories.push((*dir, *path));
        }
    }
    directories.sort_unstable();

    let metadata_urls = directories
        .iter()
        .map(|(dir, _)| {
            format!(
                "{FLUENT_RAW_URL}/{FLUENT_COMMIT}/assets/{}/metadata.json",
                percent(dir)
            )
        })
        .collect::<Vec<_>>();
    let metadata = fetch_all(&client, &cache, &metadata_urls).await;
    eprintln!("metadata fetched: {}", metadata.len());

    let mut sources: HashMap<String, Source> = HashMap::new();
    for ((_, svg), bytes) in directories.iter().zip(metadata) {
        let Ok(metadata) = serde_json::from_slice::<Metadata>(&bytes) else {
            continue;
        };
        if metadata.unicode.trim().is_empty() {
            continue;
        }
        for key in unicode_keys(&metadata.unicode) {
            sources.entry(key).or_insert_with(|| Source {
                svg_path: (*svg).to_owned(),
                metadata: Metadata {
                    keywords: metadata.keywords.clone(),
                    tts: metadata.tts.clone(),
                    unicode: metadata.unicode.clone(),
                },
            });
        }
    }
    eprintln!("unicode keys: {}", sources.len());

    let mut entries: Vec<(EmojiData, &Source)> = Vec::new();
    let mut missing = Vec::new();
    for data in emoji_data {
        if data.category == "Component" {
            continue;
        }
        let source = unicode_keys(&data.unified)
            .into_iter()
            .find_map(|key| sources.get(&key).map(|source| (key, source)));
        let Some((_, source)) = source else {
            missing.push(data.short_name.clone());
            continue;
        };
        entries.push((data, source));
    }
    entries.sort_by_key(|(data, _)| (data.sort_order, data.short_name.clone()));
    if let Some(limit) = limit {
        entries.truncate(limit);
    }
    eprintln!(
        "entries: {} (missing fluent images: {})",
        entries.len(),
        missing.len()
    );
    if !missing.is_empty() {
        eprintln!("missing sample: {:?}", &missing[..missing.len().min(15)]);
    }

    let mut blob = Vec::new();
    let mut rendered = HashMap::<String, (usize, usize)>::new();
    let mut index = Vec::with_capacity(entries.len());
    let mut sequences = std::collections::BTreeMap::new();
    for (position, (data, source)) in entries.iter().enumerate() {
        let (offset, len) = match rendered.get(&source.svg_path) {
            Some(size) => *size,
            None => {
                let url = format!(
                    "{FLUENT_RAW_URL}/{FLUENT_COMMIT}/{}",
                    percent_path(&source.svg_path)
                );
                let svg = fetch(&client, &cache, &url).await?;
                let png = render(&svg)?;
                let offset = blob.len();
                let len = png.len();
                blob.extend_from_slice(&png);
                rendered.insert(source.svg_path.clone(), (offset, len));
                (offset, len)
            }
        };

        let mut names = data.short_names.clone();
        if !names.contains(&data.short_name) {
            names.push(data.short_name.clone());
        }
        let mut names = names
            .into_iter()
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>();
        names.dedup();

        let mut keywords = source.metadata.keywords.clone();
        if !source.metadata.tts.is_empty() {
            keywords.push(source.metadata.tts.clone());
        }
        keywords.push(data.name.to_ascii_lowercase());
        let mut keywords = keywords
            .into_iter()
            .map(|keyword| keyword.trim().to_ascii_lowercase())
            .filter(|keyword| !keyword.is_empty() && keyword.chars().count() <= MAX_KEYWORD_CHARS)
            .collect::<Vec<_>>();
        keywords.dedup();
        keywords.truncate(MAX_KEYWORDS);

        index.push(IndexEntry {
            names,
            keywords,
            category: data.category.to_ascii_lowercase(),
            order: data.sort_order,
            offset,
            len,
        });

        let mut register = |value: &str| {
            let key = normalize_sequence(value);
            if !key.is_empty() {
                sequences.entry(key).or_insert(position);
            }
        };
        register(&data.unified);
        for variation in data.skin_variations.values() {
            register(&variation.unified);
        }
        if position % 200 == 0 {
            eprintln!("rendered {position}/{}", entries.len());
        }
    }

    let index = Index {
        version: 1,
        size: TILE,
        source: format!(
            "microsoft/fluentui-emoji@{FLUENT_COMMIT} (Color SVG, MIT) and iamcal/emoji-data emoji-datasource@16.0.0 (names, MIT)"
        ),
        emoji: index,
        sequences,
    };
    std::fs::write(output.join("index.json"), serde_json::to_vec(&index)?)?;
    std::fs::write(output.join("emoji.bin"), &blob)?;
    eprintln!(
        "wrote {} entries, {} unique images, {:.1} MiB blob to {}",
        index.emoji.len(),
        rendered.len(),
        blob.len() as f64 / 1048576.0,
        output.display()
    );
    Ok(())
}

fn render(svg: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg, &options)?;
    let size = tree.size();
    let scale = (TILE as f32 / size.width()).min(TILE as f32 / size.height());
    let width = size.width() * scale;
    let height = size.height() * scale;
    let transform = resvg::tiny_skia::Transform::from_translate(
        (TILE as f32 - width) / 2.0,
        (TILE as f32 - height) / 2.0,
    )
    .post_scale(scale, scale);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(TILE, TILE)
        .ok_or_else(|| format!("cannot allocate a {TILE}x{TILE} pixmap"))?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut rgba = Vec::with_capacity((TILE * TILE * 4) as usize);
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut Cursor::new(&mut png),
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(&rgba, TILE, TILE, ExtendedColorType::Rgba8)?;
    Ok(png)
}

fn unicode_keys(value: &str) -> Vec<String> {
    let normalized = normalize_sequence(value);
    if normalized.is_empty() {
        Vec::new()
    } else {
        vec![normalized]
    }
}

fn normalize_sequence(value: &str) -> String {
    value
        .split(['-', ' '])
        .filter_map(|part| u32::from_str_radix(part.trim(), 16).ok())
        .filter(|codepoint| *codepoint != 0xFE0F)
        .map(|codepoint| format!("{codepoint:x}"))
        .collect::<Vec<_>>()
        .join("-")
}

async fn fetch_all(client: &reqwest::Client, cache: &Path, urls: &[String]) -> Vec<Vec<u8>> {
    let mut results = Vec::with_capacity(urls.len());
    let mut stream = stream::iter(urls.iter().cloned())
        .map(|url| async move { fetch(client, cache, &url).await })
        .buffered(FETCH_CONCURRENCY);
    while let Some(result) = stream.next().await {
        match result {
            Ok(bytes) => results.push(bytes),
            Err(error) => {
                eprintln!("fetch failed: {error}");
                results.push(Vec::new());
            }
        }
    }
    results
}

async fn fetch(
    client: &reqwest::Client,
    cache: &Path,
    url: &str,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    let path = cache.join(format!("{:016x}", hasher.finish()));
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok(bytes);
    }
    let response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Err(format!("{url}: HTTP {}", response.status()).into());
    }
    let bytes = response.bytes().await?.to_vec();
    std::fs::write(&path, &bytes)?;
    Ok(bytes)
}

fn percent(value: &str) -> String {
    percent_with_slash(value, false)
}

fn percent_path(value: &str) -> String {
    percent_with_slash(value, true)
}

fn percent_with_slash(value: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~')
            || (keep_slash && byte == b'/');
        if keep {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
