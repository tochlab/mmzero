use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

use eframe::egui;
use serde::Deserialize;

const INDEX_JSON: &str = include_str!("../assets/emoji/index.json");
const IMAGE_BLOB: &[u8] = include_bytes!("../assets/emoji/emoji.bin");

pub const EMOJI_SCHEME: &str = "emoji://";
pub const CUSTOM_EMOJI_SCHEME: &str = "emoji-custom://";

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
    #[serde(default)]
    sequences: HashMap<String, u32>,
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
    pub fn id(&self) -> usize {
        self.id
    }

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
    sequences: HashMap<String, u32>,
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
        Some(Self {
            entries,
            by_name,
            sequences: raw.sequences,
        })
    }

    pub fn find(&self, name: &str) -> Option<&EmojiEntry> {
        self.by_name.get(name).map(|id| &self.entries[*id])
    }

    pub fn entry_by_id(&self, id: usize) -> Option<&EmojiEntry> {
        self.entries.get(id)
    }

    pub fn find_sequence(&self, key: &str) -> Option<&EmojiEntry> {
        self.sequences
            .get(key)
            .and_then(|id| self.entries.get(*id as usize))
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

pub fn find_exact(name: &str) -> Option<&'static EmojiEntry> {
    let name = name.trim().trim_matches(':');
    set()?.find(name)
}

pub fn find_display(name: &str) -> Option<&'static EmojiEntry> {
    let name = name.trim().trim_matches(':');
    if let Some(entry) = find_exact(name) {
        return Some(entry);
    }
    let set = set()?;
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

pub fn entry_by_id(id: usize) -> Option<&'static EmojiEntry> {
    set()?.entry_by_id(id)
}

const MAX_SEQUENCE_CHARS: usize = 16;

pub fn is_emoji_char(codepoint: u32) -> bool {
    matches!(
        codepoint,
        0x200D
            | 0xFE0F
            | 0x20E3
            | 0xA9
            | 0xAE
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x23
            | 0x2A
            | 0x30..=0x39
    ) || (0x2000..=0x206F).contains(&codepoint)
        || (0x2190..=0x21FF).contains(&codepoint)
        || (0x2300..=0x23FF).contains(&codepoint)
        || (0x25A0..=0x25FF).contains(&codepoint)
        || (0x2600..=0x27BF).contains(&codepoint)
        || (0x2900..=0x297F).contains(&codepoint)
        || (0x2B00..=0x2BFF).contains(&codepoint)
        || (0x3030..=0x303F).contains(&codepoint)
        || (0x3297..=0x3299).contains(&codepoint)
        || (0x1F000..=0x1FAFF).contains(&codepoint)
}

pub fn match_prefix(text: &str) -> Option<(usize, &'static EmojiEntry)> {
    let set = set()?;
    let mut key = String::new();
    let mut best: Option<(usize, &'static EmojiEntry)> = None;
    let mut count = 0usize;
    for (offset, character) in text.char_indices() {
        let codepoint = character as u32;
        let end = offset + character.len_utf8();
        if codepoint == 0xFE0F {
            if let Some((_, entry)) = best {
                best = Some((end, entry));
            }
            continue;
        }
        if !is_emoji_char(codepoint) {
            break;
        }
        if !key.is_empty() {
            key.push('-');
        }
        key.push_str(&format!("{codepoint:x}"));
        count += 1;
        if let Some(entry) = set.find_sequence(&key) {
            best = Some((end, entry));
        }
        if count >= MAX_SEQUENCE_CHARS {
            break;
        }
    }
    let (length, entry) = best?;
    if text[length..].starts_with('\u{200D}') {
        return None;
    }
    Some((length, entry))
}

pub fn zwj_cluster_len(text: &str) -> Option<usize> {
    const MAX_CLUSTER_CHARS: usize = 64;
    const MAX_LOOKAHEAD: usize = 12;
    let mut end = 0usize;
    let mut has_zwj = false;
    let mut count = 0usize;
    for (offset, character) in text.char_indices() {
        let codepoint = character as u32;
        if !is_emoji_char(codepoint) {
            break;
        }
        end = offset + character.len_utf8();
        if codepoint == 0x200D {
            has_zwj = true;
        }
        count += 1;
        if !has_zwj && count >= MAX_LOOKAHEAD {
            return None;
        }
        if count >= MAX_CLUSTER_CHARS {
            break;
        }
    }
    (has_zwj && end > 0).then_some(end)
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
        assert!(find_exact("thumbsup_dark_skin_tone").is_none());
    }

    #[test]
    fn unicode_sequences_match_the_bundled_images() {
        let (length, entry) = match_prefix("\u{1F44D} rest").unwrap();
        assert_eq!(length, 4);
        assert_eq!(entry.primary_name(), "+1");

        let (length, entry) = match_prefix("\u{1F44D}\u{1F3FD} rest").unwrap();
        assert_eq!(length, 8);
        assert_eq!(entry.primary_name(), "+1");

        let (length, entry) = match_prefix("\u{2764}\u{FE0F} rest").unwrap();
        assert_eq!(length, 6);
        assert_eq!(entry.primary_name(), "heart");

        assert!(match_prefix("\u{1F1FA}\u{1F1F8}").is_none());
        assert!(entry_by_id(0).is_some());
    }

    #[test]
    fn zwj_clusters_are_left_for_the_system_font() {
        assert!(zwj_cluster_len("\u{1F468}\u{200D}\u{1F469}").is_some());
        assert!(zwj_cluster_len("\u{1F600}\u{1F600}").is_none());
        assert!(match_prefix("\u{1F468}\u{200D}\u{1F469} rest").is_none());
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
