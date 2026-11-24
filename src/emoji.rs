use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

use eframe::egui;
use serde::Deserialize;

const INDEX_JSON: &str = include_str!("../assets/emoji/index.json");
const IMAGE_BLOB: &[u8] = include_bytes!("../assets/emoji/emoji.bin");

const MAX_TEXTURES: usize = 256;

const SKIN_TONE_SUFFIXES: [&str; 5] = [
    "_light_skin_tone",
    "_medium_light_skin_tone",
    "_medium_skin_tone",
    "_medium_dark_skin_tone",
    "_dark_skin_tone",
];

#[derive(Deserialize)]
struct RawIndex {
    emoji: Vec<RawEntry>,
}

#[derive(Deserialize)]
struct RawEntry {
    names: Vec<String>,
    keywords: Vec<String>,
    order: i64,
    offset: usize,
    len: usize,
}

pub struct EmojiEntry {
    id: usize,
    names: Vec<String>,
    order: i64,
    offset: usize,
    len: usize,
    haystack: String,
}

impl EmojiEntry {
    pub fn primary_name(&self) -> &str {
        self.names.first().map(String::as_str).unwrap_or_default()
    }

    fn png(&self) -> Option<&'static [u8]> {
        self.len
            .checked_add(self.offset)
            .and_then(|end| IMAGE_BLOB.get(self.offset..end))
    }
}

pub struct EmojiSet {
    entries: Vec<EmojiEntry>,
    by_name: HashMap<String, usize>,
}

impl EmojiSet {
    fn parse(json: &str) -> Option<Self> {
        let raw: RawIndex = serde_json::from_str(json).ok()?;
        let mut entries = Vec::with_capacity(raw.emoji.len());
        let mut by_name = HashMap::with_capacity(raw.emoji.len() * 2);
        for (id, entry) in raw.emoji.into_iter().enumerate() {
            let mut haystack = entry.names.join(" ");
            haystack.push(' ');
            haystack.push_str(&entry.keywords.join(" "));
            for name in &entry.names {
                by_name.entry(name.clone()).or_insert(id);
            }
            entries.push(EmojiEntry {
                id,
                names: entry.names,
                order: entry.order,
                offset: entry.offset,
                len: entry.len,
                haystack,
            });
        }
        Some(Self { entries, by_name })
    }

    pub fn find(&self, name: &str) -> Option<&EmojiEntry> {
        self.by_name.get(name).map(|id| &self.entries[*id])
    }

    #[cfg(test)]
    fn entries(&self) -> &[EmojiEntry] {
        &self.entries
    }

    pub fn search(&self, query: &str) -> Vec<&EmojiEntry> {
        let query = query.trim().trim_matches(':').to_ascii_lowercase();
        if query.is_empty() {
            return self.entries.iter().collect();
        }
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        let mut matches = self
            .entries
            .iter()
            .filter(|entry| tokens.iter().all(|token| entry.haystack.contains(token)))
            .collect::<Vec<_>>();
        matches.sort_by_key(|entry| {
            let rank = if entry.names.contains(&query) {
                0
            } else if entry.names.iter().any(|name| name.starts_with(&query)) {
                1
            } else {
                2
            };
            (rank, entry.order, entry.id)
        });
        matches
    }
}

pub fn set() -> Option<&'static EmojiSet> {
    static SET: OnceLock<Option<EmojiSet>> = OnceLock::new();
    SET.get_or_init(|| EmojiSet::parse(INDEX_JSON)).as_ref()
}

pub fn find_display(name: &str) -> Option<&'static EmojiEntry> {
    let name = name.trim().trim_matches(':');
    let set = set()?;
    if let Some(entry) = set.find(name) {
        return Some(entry);
    }
    let base = name.split("::skin-tone-").next().unwrap_or(name);
    let base = SKIN_TONE_SUFFIXES
        .iter()
        .find_map(|suffix| base.strip_suffix(suffix))
        .unwrap_or(base);
    if base.is_empty() || base == name {
        return None;
    }
    set.find(base)
}

pub fn png(entry: &EmojiEntry) -> Option<&'static [u8]> {
    entry.png()
}

pub fn search(query: &str) -> Vec<&'static EmojiEntry> {
    set().map(|set| set.search(query)).unwrap_or_default()
}

#[derive(Default)]
pub struct EmojiTextures {
    textures: HashMap<usize, egui::TextureHandle>,
    order: VecDeque<usize>,
}

impl EmojiTextures {
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        entry: &EmojiEntry,
    ) -> Option<egui::TextureHandle> {
        if let Some(texture) = self.textures.get(&entry.id) {
            let texture = texture.clone();
            self.touch(entry.id);
            return Some(texture);
        }
        let bytes = png(entry)?;
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
        let image = image.to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let texture = ctx.load_texture(
            format!("emoji:{}", entry.id),
            color,
            egui::TextureOptions::LINEAR,
        );
        self.textures.insert(entry.id, texture.clone());
        self.order.push_back(entry.id);
        while self.order.len() > MAX_TEXTURES {
            if let Some(oldest) = self.order.pop_front() {
                self.textures.remove(&oldest);
            }
        }
        Some(texture)
    }

    pub fn clear(&mut self) {
        self.textures.clear();
        self.order.clear();
    }

    fn touch(&mut self, id: usize) {
        if let Some(index) = self.order.iter().position(|entry| *entry == id) {
            self.order.remove(index);
        }
        self.order.push_back(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_set_loads_and_has_images() {
        let set = set().expect("bundled emoji index parses");
        assert!(set.entries().len() > 1000);
        for entry in set.entries() {
            assert!(!entry.names.is_empty());
            let png = png(entry).expect("image is within the blob");
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        }
    }

    fn find(name: &str) -> Option<&'static EmojiEntry> {
        set().expect("bundled emoji index parses").find(name)
    }

    #[test]
    fn names_and_aliases_resolve() {
        assert_eq!(find("+1").map(EmojiEntry::primary_name), Some("+1"));
        assert_eq!(find("thumbsup").map(EmojiEntry::primary_name), Some("+1"));
        assert_eq!(
            find_display(":smile:").map(EmojiEntry::primary_name),
            Some("smile")
        );
        assert!(find("definitely_not_an_emoji").is_none());
    }

    #[test]
    fn skin_tone_names_fall_back_to_the_base_emoji() {
        let base = find("thumbsup").unwrap();
        assert_eq!(find_display("thumbsup_dark_skin_tone").unwrap().id, base.id);
        assert_eq!(find_display("thumbsup::skin-tone-4").unwrap().id, base.id);
        assert!(find_display("unknown_skin_tone").is_none());
    }

    #[test]
    fn search_matches_names_and_prefers_prefixes() {
        let results = search("thumbs");
        assert!(results.iter().any(|entry| entry.primary_name() == "+1"));
        assert_eq!(
            search("+1").first().map(|entry| entry.primary_name()),
            Some("+1")
        );
        assert!(search("").len() > 1000);
        assert!(search("zzzzz").is_empty());
    }
}
