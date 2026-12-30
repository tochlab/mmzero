use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::mem::size_of;
use std::ops::Range;
use std::rc::Rc;

use egui_commonmark::{AlertBundle, CommonMarkCache, CommonMarkViewer};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::emoji;
use crate::state::CustomEmojiState;

const MAX_MARKDOWN_CACHE_ENTRIES: usize = 4096;

const MAX_MARKDOWN_CACHE_BYTES: usize = 8 * 1024 * 1024;

const MAX_MARKDOWN_MESSAGE_BYTES: usize = 64 * 1024;

const MAX_LINK_BYTES: usize = 4096;

const MAX_LINKS: usize = 32;

const MAX_MARKDOWN_EVENTS: usize = 200_000;

const MAX_TABLE_CELLS: usize = 5_000;

const DARK_MESSAGE_TEXT_COLOR: egui::Color32 = egui::Color32::from_gray(225);

struct PreparedMessage {
    text: String,
    links: Vec<String>,
    plain: bool,
    estimated_bytes: usize,
}

struct MarkdownEntry {
    prepared: Rc<PreparedMessage>,
    last_used: u64,
    estimated_bytes: usize,
}

struct ImageState {
    range: Range<usize>,
    destination: String,
    alt: String,
}

enum Edit {
    Insert { at: usize, text: String },
    Replace { range: Range<usize>, text: String },
}

impl Edit {
    fn start(&self) -> usize {
        match self {
            Self::Insert { at, .. } => *at,
            Self::Replace { range, .. } => range.start,
        }
    }
}

#[derive(Default)]
pub struct MarkdownCache {
    entries: HashMap<u128, MarkdownEntry>,
    estimated_bytes: usize,
    tick: u64,
    commonmark: CommonMarkCache,
}

impl MarkdownCache {
    pub fn render(
        &mut self,
        ui: &mut egui::Ui,
        text: &str,
        custom: &CustomEmojiState,
    ) -> Vec<String> {
        let prepared = self.get_or_prepare(text, custom);
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = ui.text_style_height(&egui::TextStyle::Body);
            if ui.visuals().dark_mode {
                ui.visuals_mut().override_text_color = None;
                ui.visuals_mut().widgets.noninteractive.fg_stroke.color = DARK_MESSAGE_TEXT_COLOR;
            }
            if prepared.plain {
                ui.add(egui::Label::new(prepared.text.as_str()).wrap());
            } else {
                let _ = CommonMarkViewer::new().alerts(AlertBundle::empty()).show(
                    ui,
                    &mut self.commonmark,
                    &prepared.text,
                );
            }
        });
        prepared.links.clone()
    }

    fn get_or_prepare(&mut self, text: &str, custom: &CustomEmojiState) -> Rc<PreparedMessage> {
        let key = prepared_hash(text, custom);
        self.tick = self.tick.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = self.tick;
            return Rc::clone(&entry.prepared);
        }
        let prepared = Rc::new(prepare_message(text, custom));
        let estimated_bytes = prepared.estimated_bytes;
        if estimated_bytes <= MAX_MARKDOWN_CACHE_BYTES {
            while self.entries.len() >= MAX_MARKDOWN_CACHE_ENTRIES
                || self.estimated_bytes.saturating_add(estimated_bytes) > MAX_MARKDOWN_CACHE_BYTES
            {
                let Some(oldest) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_used)
                    .map(|(key, _)| *key)
                else {
                    break;
                };
                if let Some(entry) = self.entries.remove(&oldest) {
                    self.estimated_bytes =
                        self.estimated_bytes.saturating_sub(entry.estimated_bytes);
                }
            }
            self.estimated_bytes = self.estimated_bytes.saturating_add(estimated_bytes);
            self.entries.insert(
                key,
                MarkdownEntry {
                    prepared: Rc::clone(&prepared),
                    last_used: self.tick,
                    estimated_bytes,
                },
            );
        }
        prepared
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.estimated_bytes = 0;
        self.tick = 0;
        self.commonmark.clear_viewers();
        self.commonmark.link_hooks_clear();
    }
}

fn prepare_message(text: &str, custom: &CustomEmojiState) -> PreparedMessage {
    if text.len() > MAX_MARKDOWN_MESSAGE_BYTES {
        return PreparedMessage {
            text: text.to_owned(),
            links: Vec::new(),
            plain: true,
            estimated_bytes: size_of::<PreparedMessage>() + text.len() * 2,
        };
    }

    let mut edits = Vec::new();
    let mut links = Vec::new();
    let mut in_code_block = false;
    let mut in_link = 0usize;
    let mut image: Option<ImageState> = None;
    let mut image_depth = 0usize;
    let mut event_count = 0usize;
    let mut table_cells = 0usize;
    let mut over_limit = false;

    for (event, range) in Parser::new_ext(text, parser_options()).into_offset_iter() {
        event_count += 1;
        if let Event::Start(Tag::TableCell) = &event {
            table_cells += 1;
        }
        if event_count > MAX_MARKDOWN_EVENTS || table_cells > MAX_TABLE_CELLS {
            over_limit = true;
            break;
        }
        if image.is_some() {
            let mut finished = false;
            if let Some(state) = image.as_mut() {
                match event {
                    Event::Start(Tag::Image { .. }) => image_depth += 1,
                    Event::Text(value) | Event::Code(value) => state.alt.push_str(&value),
                    Event::SoftBreak | Event::HardBreak => state.alt.push(' '),
                    Event::End(TagEnd::Image) => {
                        image_depth = image_depth.saturating_sub(1);
                        if image_depth == 0 {
                            finished = true;
                        }
                    }
                    _ => {}
                }
            }
            if finished {
                let state = image.take().expect("image state is checked above");
                let replacement = image_replacement(&state, &mut links);
                edits.push(Edit::Replace {
                    range: state.range,
                    text: replacement,
                });
            }
            continue;
        }

        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code_block = true,
            Event::End(TagEnd::CodeBlock) => in_code_block = false,
            Event::Start(Tag::Image { dest_url, .. }) => {
                image_depth = 1;
                image = Some(ImageState {
                    range,
                    destination: dest_url.to_string(),
                    alt: String::new(),
                });
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                in_link += 1;
                push_link(&mut links, &dest_url);
            }
            Event::End(TagEnd::Link) => in_link = in_link.saturating_sub(1),
            Event::SoftBreak if !in_code_block => {
                edits.push(Edit::Insert {
                    at: range.start,
                    text: "  ".to_owned(),
                });
            }
            Event::Text(_) if !in_code_block && in_link == 0 => {
                let value = &text[range.clone()];
                let urls = bare_url_ranges(value);
                for url in &urls {
                    let start = range.start + url.start;
                    if escaped_by_backslash(text, start) {
                        continue;
                    }
                    edits.push(Edit::Insert {
                        at: start,
                        text: "<".to_owned(),
                    });
                    edits.push(Edit::Insert {
                        at: range.start + url.end,
                        text: ">".to_owned(),
                    });
                    push_link(&mut links, &text[start..range.start + url.end]);
                }
                for (span, replacement) in emoji_replacements(value, custom, &urls) {
                    if escaped_by_backslash(text, range.start + span.start) {
                        continue;
                    }
                    edits.push(Edit::Replace {
                        range: range.start + span.start..range.start + span.end,
                        text: replacement,
                    });
                }
            }
            _ => {}
        }
    }

    if over_limit {
        return PreparedMessage {
            text: text.to_owned(),
            links: Vec::new(),
            plain: true,
            estimated_bytes: size_of::<PreparedMessage>() + text.len() * 2,
        };
    }

    let prepared_text = apply_edits(text, edits);
    let links_bytes = links
        .iter()
        .map(|link| link.len() + size_of::<String>())
        .sum::<usize>();
    let estimated_bytes =
        size_of::<PreparedMessage>() + text.len() + prepared_text.len() + links_bytes;
    PreparedMessage {
        text: prepared_text,
        links,
        plain: false,
        estimated_bytes,
    }
}

fn prepared_hash(text: &str, custom: &CustomEmojiState) -> u128 {
    let mut first = DefaultHasher::new();
    first.write_u8(2);
    text.hash(&mut first);
    custom.load.generation.hash(&mut first);
    custom.len().hash(&mut first);
    let mut second = DefaultHasher::new();
    second.write_u8(3);
    text.hash(&mut second);
    custom.load.generation.hash(&mut second);
    custom.len().hash(&mut second);
    ((first.finish() as u128) << 64) | second.finish() as u128
}

fn emoji_replacements(
    text: &str,
    custom: &CustomEmojiState,
    skip: &[Range<usize>],
) -> Vec<(Range<usize>, String)> {
    let mut replacements = Vec::new();
    let mut index = 0;
    while index < text.len() {
        if skip.iter().any(|range| range.contains(&index)) {
            index += char_len(text, index);
            continue;
        }
        let rest = &text[index..];
        let Some(character) = rest.chars().next() else {
            break;
        };
        if character == ':' {
            if let Some((length, name)) = shortcode(rest)
                && let Some(uri) = emoji_image_uri(name, custom)
            {
                replacements.push((index..index + length, format!("![]({uri})")));
                index += length;
                continue;
            }
        } else if emoji::is_emoji_char(character as u32) {
            if let Some(cluster) = emoji::zwj_cluster_len(rest) {
                if let Some((length, entry)) = emoji::match_prefix(rest)
                    && length == cluster
                {
                    replacements.push((index..index + length, image_markup(entry)));
                    index += length;
                } else {
                    index += cluster;
                }
                continue;
            }
            if let Some((length, entry)) = emoji::match_prefix(rest) {
                replacements.push((index..index + length, image_markup(entry)));
                index += length;
                continue;
            }
        }
        index += character.len_utf8();
    }
    replacements
}

fn char_len(text: &str, index: usize) -> usize {
    text[index..]
        .chars()
        .next()
        .map(char::len_utf8)
        .unwrap_or(1)
}

fn escaped_by_backslash(text: &str, position: usize) -> bool {
    if position > text.len() || !text.is_char_boundary(position) {
        return false;
    }
    let mut backslashes = 0usize;
    for character in text[..position].chars().rev() {
        if character == '\\' {
            backslashes += 1;
        } else {
            break;
        }
    }
    backslashes % 2 == 1
}

fn shortcode(text: &str) -> Option<(usize, &str)> {
    let rest = text.strip_prefix(':')?;
    let mut end = 0;
    for (offset, character) in rest.char_indices() {
        if !(character.is_ascii_alphanumeric() || matches!(character, '_' | '+' | '-')) {
            break;
        }
        end = offset + character.len_utf8();
        if end > 64 {
            return None;
        }
    }
    if end == 0 {
        return None;
    }
    const SKIN_TONE_PREFIX: &str = "::skin-tone-";
    if let Some(after_prefix) = rest[end..].strip_prefix(SKIN_TONE_PREFIX) {
        let digits = after_prefix.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0
            && after_prefix[digits..].starts_with(':')
            && end + SKIN_TONE_PREFIX.len() + digits <= 64
        {
            let name_end = end + SKIN_TONE_PREFIX.len() + digits;
            return Some((name_end + 2, &rest[..name_end]));
        }
    }
    if !rest[end..].starts_with(':') {
        return None;
    }
    Some((end + 2, &rest[..end]))
}

fn emoji_image_uri(name: &str, custom: &CustomEmojiState) -> Option<String> {
    if let Some(entry) = emoji::find_display(name) {
        return Some(format!("{}{}", emoji::EMOJI_SCHEME, entry.id()));
    }
    custom
        .get_or_request(name)
        .filter(|emoji| is_safe_custom_emoji_id(emoji.id.as_str()))
        .map(|emoji| format!("{}{}", emoji::CUSTOM_EMOJI_SCHEME, emoji.id.as_str()))
}

fn is_safe_custom_emoji_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn image_markup(entry: &emoji::EmojiEntry) -> String {
    format!("![]({}{})", emoji::EMOJI_SCHEME, entry.id())
}

fn parser_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
}

fn image_replacement(image: &ImageState, links: &mut Vec<String>) -> String {
    let alt = image.alt.replace('\n', " ");
    if !alt.trim().is_empty() {
        return escape_markdown(&alt);
    }
    if is_allowed_link(&image.destination) {
        push_link(links, &image.destination);
        return format!("<{}>", image.destination);
    }
    escape_markdown(&image.destination)
}

fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii_punctuation() {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn push_link(links: &mut Vec<String>, url: &str) {
    if links.len() >= MAX_LINKS || !is_allowed_link(url) {
        return;
    }
    if !links.iter().any(|existing| existing == url) {
        links.push(url.to_owned());
    }
}

pub(crate) fn is_allowed_link(url: &str) -> bool {
    if url.len() > MAX_LINK_BYTES {
        return false;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|host| !host.is_empty())
}

pub(crate) fn block_disallowed_open_urls(ctx: &egui::Context) {
    ctx.output_mut(|output| filter_open_url_commands(&mut output.commands));
}

fn filter_open_url_commands(commands: &mut Vec<egui::OutputCommand>) {
    commands.retain(|command| match command {
        egui::OutputCommand::OpenUrl(url) => is_allowed_link(&url.url),
        _ => true,
    });
}

fn apply_edits(text: &str, mut edits: Vec<Edit>) -> String {
    edits.reverse();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.start()));
    let mut result = text.to_owned();
    let mut last_start = text.len();
    for edit in edits {
        match edit {
            Edit::Insert { at, text } => {
                if at <= last_start && result.is_char_boundary(at) {
                    result.insert_str(at, &text);
                    last_start = at;
                }
            }
            Edit::Replace { range, text } => {
                if range.start <= range.end
                    && range.end <= last_start
                    && result.is_char_boundary(range.start)
                    && result.is_char_boundary(range.end)
                {
                    result.replace_range(range.clone(), &text);
                    last_start = range.start;
                }
            }
        }
    }
    result
}

fn bare_url_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut search_from = 0;
    while search_from < text.len() {
        let Some(offset) = find_scheme(&text[search_from..]) else {
            break;
        };
        let start = search_from + offset;
        if start > 0 {
            let previous = text[..start].chars().next_back();
            if previous.is_some_and(|character| {
                character.is_alphanumeric()
                    || matches!(character, '_' | '/' | '\\' | ':' | '@' | '<')
            }) {
                search_from = start + 4;
                continue;
            }
        }
        let end = url_end(&text[start..]);
        let mut url = &text[start..start + end];
        while url.ends_with(['.', ',', ';', ':', '!', '?', '\'', '*', '_']) {
            url = &url[..url.len() - 1];
        }
        if is_allowed_link(url) {
            ranges.push(start..start + url.len());
            search_from = start + url.len();
        } else {
            search_from = start + 4;
        }
    }
    ranges
}

fn find_scheme(text: &str) -> Option<usize> {
    for (index, _) in text.char_indices() {
        let rest = &text[index..];
        if rest.len() >= 8 && rest.as_bytes()[..8].eq_ignore_ascii_case(b"https://") {
            return Some(index);
        }
        if rest.len() >= 7 && rest.as_bytes()[..7].eq_ignore_ascii_case(b"http://") {
            return Some(index);
        }
    }
    None
}

fn url_end(text: &str) -> usize {
    let mut end = 0;
    let mut parentheses = 0i32;
    for (index, character) in text.char_indices() {
        if index == 0 {
            end = character.len_utf8();
            continue;
        }
        if character.is_whitespace()
            || matches!(
                character,
                '<' | '>' | '"' | '\'' | '`' | '[' | ']' | '{' | '}' | '|'
            )
        {
            break;
        }
        if character == '(' {
            parentheses += 1;
        }
        if character == ')' {
            if parentheses == 0 {
                break;
            }
            parentheses -= 1;
        }
        end = index + character.len_utf8();
    }
    end
}

#[cfg(test)]
#[path = "tests/markdown.rs"]
mod tests;
