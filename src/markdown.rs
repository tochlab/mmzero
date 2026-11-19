use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::mem::size_of;
use std::rc::Rc;

use eframe::egui;

/// Maximum number of parsed messages kept in the render cache.
const MAX_MARKDOWN_CACHE_ENTRIES: usize = 4096;
/// Approximate memory budget for cached parsed messages. This tracks source
/// text bytes plus estimated parsed blocks, not allocator/GPU overhead.
const MAX_MARKDOWN_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// A parsed message, ready to be drawn without re-parsing the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Blank,
    Rule,
    Heading {
        level: usize,
        text: String,
    },
    Quote(Vec<Inline>),
    ListItem(Vec<Inline>),
    Paragraph(Vec<Inline>),
    /// A single over-long line rendered verbatim without inline parsing.
    Plain(String),
    Code(String),
}

/// Parses a message into blocks once, so the UI can draw it every frame
/// without re-running the inline parser.
pub fn parse_message(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut code_block = String::new();
    let mut in_code_block = false;
    for line in text.split('\n') {
        if line.trim_start().starts_with("```") {
            if in_code_block {
                blocks.push(Block::Code(std::mem::take(&mut code_block)));
            }
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            code_block.push_str(line);
            code_block.push('\n');
            continue;
        }
        blocks.push(parse_line_block(line));
    }
    if in_code_block {
        blocks.push(Block::Code(code_block));
    }
    blocks
}

fn parse_line_block(line: &str) -> Block {
    if line.len() > MAX_INLINE_LINE {
        return Block::Plain(line.to_owned());
    }
    let trimmed = line.trim_end();
    if trimmed.trim().is_empty() {
        return Block::Blank;
    }
    if matches!(trimmed.trim(), "---" | "***" | "___") {
        return Block::Rule;
    }
    if let Some((level, rest)) = heading(trimmed) {
        return Block::Heading {
            level,
            text: rest.to_owned(),
        };
    }
    let trimmed_start = trimmed.trim_start();
    if let Some(rest) = trimmed_start.strip_prefix('>') {
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        return Block::Quote(parse_inline(rest));
    }
    if let Some(rest) = list_item(trimmed_start) {
        return Block::ListItem(parse_inline(rest));
    }
    Block::Paragraph(parse_inline(line))
}

/// Draws an already-parsed message.
pub fn render_blocks(
    ui: &mut egui::Ui,
    blocks: &[Block],
    context_click: Option<egui::Pos2>,
) -> Option<String> {
    let mut context_link = None;
    for block in blocks {
        match block {
            Block::Blank => ui.add_space(4.0),
            Block::Rule => {
                ui.separator();
            }
            Block::Heading { level, text } => {
                let base_size = ui
                    .style()
                    .text_styles
                    .get(&egui::TextStyle::Body)
                    .map(|font_id| font_id.size)
                    .unwrap_or(12.0);
                let size = match level {
                    1 => base_size * 1.5,
                    2 => base_size * 4.0 / 3.0,
                    _ => base_size * 7.0 / 6.0,
                };
                ui.label(egui::RichText::new(text).strong().size(size));
            }
            Block::Quote(spans) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(
                        egui::RichText::new("▏ ")
                            .color(ui.visuals().weak_text_color())
                            .strong(),
                    );
                    render_spans(
                        ui,
                        spans,
                        Some(ui.visuals().weak_text_color()),
                        false,
                        context_click,
                        &mut context_link,
                    );
                });
            }
            Block::ListItem(spans) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label("• ");
                    render_spans(ui, spans, None, false, context_click, &mut context_link);
                });
            }
            Block::Paragraph(spans) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    render_spans(ui, spans, None, false, context_click, &mut context_link);
                });
            }
            Block::Plain(text) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(text);
                });
            }
            Block::Code(code) => render_code_block(ui, code),
        }
    }
    context_link
}

struct MarkdownEntry {
    blocks: Rc<Vec<Block>>,
    last_used: u64,
    estimated_bytes: usize,
}

/// Bounded LRU cache of parsed messages keyed by a hash of their text. `Rc`
/// keeps the blocks cheap to share while the UI holds a borrow across a frame.
#[derive(Default)]
pub struct MarkdownCache {
    entries: HashMap<u64, MarkdownEntry>,
    estimated_bytes: usize,
    tick: u64,
}

impl MarkdownCache {
    pub fn get_or_parse(&mut self, text: &str) -> Rc<Vec<Block>> {
        let key = message_hash(text);
        self.tick = self.tick.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = self.tick;
            return Rc::clone(&entry.blocks);
        }
        let blocks = Rc::new(parse_message(text));
        let estimated_bytes = estimate_markdown_bytes(text, &blocks);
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
                    blocks: Rc::clone(&blocks),
                    last_used: self.tick,
                    estimated_bytes,
                },
            );
        }
        blocks
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.estimated_bytes = 0;
        self.tick = 0;
    }
}

fn estimate_markdown_bytes(text: &str, blocks: &[Block]) -> usize {
    fn inline_bytes(spans: &[Inline]) -> usize {
        spans
            .iter()
            .map(|span| match span {
                Inline::Text(text)
                | Inline::Bold(text)
                | Inline::Italic(text)
                | Inline::Strike(text)
                | Inline::Code(text) => text.len() + size_of::<Inline>(),
                Inline::Link { text, url } => text.len() + url.len() + size_of::<Inline>(),
            })
            .sum()
    }

    text.len()
        + blocks
            .iter()
            .map(|block| match block {
                Block::Blank | Block::Rule => size_of::<Block>(),
                Block::Heading { text, .. } | Block::Plain(text) | Block::Code(text) => {
                    size_of::<Block>() + text.len()
                }
                Block::Quote(spans) | Block::ListItem(spans) | Block::Paragraph(spans) => {
                    size_of::<Block>() + inline_bytes(spans)
                }
            })
            .sum::<usize>()
}

/// Stable hash of a message text, shared by the markdown cache and the UI
/// height cache so both can detect edits cheaply.
pub(crate) fn message_hash(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// A deliberately small Markdown subset: the constructs that appear most often
/// in chat messages. Nested inline formatting is not supported; unmatched
/// markers are rendered literally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Code(String),
    Link { text: String, url: String },
}

/// Longest inline span the parser will match. A closer searched beyond this
/// many bytes is treated as absent, so a pathological message (a wall of `[` or
/// `_`) cannot trigger repeated scans to the end of the line.
const MAX_INLINE_SPAN: usize = 2048;
/// Lines longer than this are rendered without inline parsing.
const MAX_INLINE_LINE: usize = 20_000;

/// Finds `needle` in the first `limit` bytes of `haystack`, cutting at a char
/// boundary so the slice is always valid UTF-8.
fn find_within(haystack: &str, needle: &str, limit: usize) -> Option<usize> {
    let mut end = haystack.len().min(limit);
    while !haystack.is_char_boundary(end) {
        end -= 1;
    }
    haystack[..end].find(needle)
}

pub fn parse_inline(input: &str) -> Vec<Inline> {
    let mut spans = Vec::new();
    let mut buffer = String::new();
    let mut index = 0;
    while index < input.len() {
        let rest = &input[index..];
        let prev = input[..index].chars().next_back();

        // Bold: content must be non-empty so `****` renders literally.
        if let Some(stripped) = rest.strip_prefix("**")
            && let Some(end) = find_within(stripped, "**", MAX_INLINE_SPAN)
            && !stripped[..end].is_empty()
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Bold(stripped[..end].to_owned()));
            index += 2 + end + 2;
            continue;
        }
        if let Some(stripped) = rest.strip_prefix("~~")
            && let Some(end) = find_within(stripped, "~~", MAX_INLINE_SPAN)
            && !stripped[..end].is_empty()
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Strike(stripped[..end].to_owned()));
            index += 2 + end + 2;
            continue;
        }
        if let Some(stripped) = rest.strip_prefix('`')
            && let Some(end) = find_within(stripped, "`", MAX_INLINE_SPAN)
            && !stripped[..end].is_empty()
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Code(stripped[..end].to_owned()));
            index += 1 + end + 1;
            continue;
        }
        if rest.starts_with('[')
            && let Some((text, url, consumed)) = parse_link(rest)
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Link { text, url });
            index += consumed;
            continue;
        }
        if rest.starts_with("https://") {
            let (url, consumed) = parse_bare_url(rest);
            if consumed > 0 {
                flush(&mut buffer, &mut spans);
                spans.push(Inline::Link {
                    text: url.clone(),
                    url,
                });
                index += consumed;
                continue;
            }
        }
        // Italic with `*`: the opener must not precede whitespace and the closer
        // must not follow it, so `2 * 3 * 4` stays literal.
        if rest.starts_with('*')
            && !rest.starts_with("**")
            && let Some(stripped) = rest.strip_prefix('*')
            && let Some(end) = find_within(stripped, "*", MAX_INLINE_SPAN)
        {
            let content = &stripped[..end];
            let starts_ws = content.chars().next().is_some_and(char::is_whitespace);
            let ends_ws = content.chars().next_back().is_some_and(char::is_whitespace);
            if !content.is_empty() && !starts_ws && !ends_ws {
                flush(&mut buffer, &mut spans);
                spans.push(Inline::Italic(content.to_owned()));
                index += 1 + end + 1;
                continue;
            }
        }
        // Italic with `_`: only at word boundaries, so `my_file_name` and
        // `snake_case_word` stay single text spans.
        if rest.starts_with('_')
            && !rest.starts_with("__")
            && let Some(stripped) = rest.strip_prefix('_')
            && let Some(end) = find_within(stripped, "_", MAX_INLINE_SPAN)
        {
            let content = &stripped[..end];
            let starts_ws = content.chars().next().is_some_and(char::is_whitespace);
            let ends_ws = content.chars().next_back().is_some_and(char::is_whitespace);
            let prev_is_word = prev.is_some_and(|ch| ch.is_alphanumeric());
            let next_is_word = stripped[end..]
                .chars()
                .next()
                .is_some_and(|ch| ch.is_alphanumeric());
            if !content.is_empty() && !starts_ws && !ends_ws && !prev_is_word && !next_is_word {
                flush(&mut buffer, &mut spans);
                spans.push(Inline::Italic(content.to_owned()));
                index += 1 + end + 1;
                continue;
            }
        }

        // Unmatched or ordinary text: copy one character and keep scanning.
        let Some(character) = rest.chars().next() else {
            break;
        };
        buffer.push(character);
        index += character.len_utf8();
    }
    flush(&mut buffer, &mut spans);
    spans
}

fn flush(buffer: &mut String, spans: &mut Vec<Inline>) {
    if !buffer.is_empty() {
        spans.push(Inline::Text(std::mem::take(buffer)));
    }
}

fn parse_link(input: &str) -> Option<(String, String, usize)> {
    let close_text = find_within(&input[1..], "]", MAX_INLINE_SPAN)? + 1;
    let after_text = &input[close_text + 1..];
    if !after_text.starts_with('(') {
        return None;
    }
    let close_url = find_within(&after_text[1..], ")", MAX_INLINE_SPAN)? + 1;
    let text = &input[1..close_text];
    let url = &after_text[1..close_url];
    if text.is_empty() || !is_safe_link(url) {
        return None;
    }
    Some((
        text.to_owned(),
        url.to_owned(),
        close_text + 1 + close_url + 1,
    ))
}

fn is_safe_link(url: &str) -> bool {
    url.starts_with("https://")
}

fn parse_bare_url(input: &str) -> (String, usize) {
    let end = input
        .char_indices()
        .find(|(_, character)| {
            character.is_whitespace()
                || matches!(character, ')' | ']' | '}' | '"' | '\'' | '<' | '>' | ',')
        })
        .map(|(index, _)| index)
        .unwrap_or(input.len());
    let mut candidate = &input[..end];
    while candidate.ends_with(['.', ';', ':', '!', '?']) {
        candidate = &candidate[..candidate.len() - 1];
    }
    (candidate.to_owned(), candidate.len())
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line
        .chars()
        .take_while(|character| *character == '#')
        .count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = line[level..].strip_prefix(' ')?;
    Some((level, rest))
}

fn list_item(line: &str) -> Option<&str> {
    for prefix in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return Some(rest);
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        return Some(&line[digits + 2..]);
    }
    None
}

fn render_spans(
    ui: &mut egui::Ui,
    spans: &[Inline],
    color: Option<egui::Color32>,
    strong: bool,
    context_click: Option<egui::Pos2>,
    context_link: &mut Option<String>,
) {
    for span in spans {
        match span {
            Inline::Text(text) => {
                let mut rich = egui::RichText::new(text);
                if strong {
                    rich = rich.strong();
                }
                if let Some(color) = color {
                    rich = rich.color(color);
                }
                ui.label(rich);
            }
            Inline::Bold(text) => {
                let mut rich = egui::RichText::new(text).strong();
                if let Some(color) = color {
                    rich = rich.color(color);
                }
                ui.label(rich);
            }
            Inline::Italic(text) => {
                let mut rich = egui::RichText::new(text).italics();
                if let Some(color) = color {
                    rich = rich.color(color);
                }
                ui.label(rich);
            }
            Inline::Strike(text) => {
                let mut rich = egui::RichText::new(text).strikethrough();
                if let Some(color) = color {
                    rich = rich.color(color);
                }
                ui.label(rich);
            }
            Inline::Code(text) => {
                ui.label(egui::RichText::new(text).code());
            }
            Inline::Link { text, url } => {
                let response = ui.add(egui::Hyperlink::from_label_and_url(text, url));
                if context_click.is_some_and(|pos| response.rect.contains(pos)) {
                    *context_link = Some(url.clone());
                }
            }
        }
    }
}

fn render_code_block(ui: &mut egui::Ui, code: &str) {
    let code = code.trim_end_matches('\n');
    egui::Frame::group(ui.style())
        .fill(ui.visuals().code_bg_color)
        .show(ui, |ui| {
            ui.label(egui::RichText::new(code).monospace());
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_a_single_span() {
        assert_eq!(
            parse_inline("hello world"),
            vec![Inline::Text("hello world".to_owned())]
        );
    }

    #[test]
    fn parses_bold_italic_strike_and_code() {
        assert_eq!(
            parse_inline("a **b** c *d* e ~~f~~ g `h`"),
            vec![
                Inline::Text("a ".to_owned()),
                Inline::Bold("b".to_owned()),
                Inline::Text(" c ".to_owned()),
                Inline::Italic("d".to_owned()),
                Inline::Text(" e ".to_owned()),
                Inline::Strike("f".to_owned()),
                Inline::Text(" g ".to_owned()),
                Inline::Code("h".to_owned()),
            ]
        );
    }

    #[test]
    fn parses_links_and_bare_urls() {
        assert_eq!(
            parse_inline("see https://example.org/a, and [docs](https://docs.example)"),
            vec![
                Inline::Text("see ".to_owned()),
                Inline::Link {
                    text: "https://example.org/a".to_owned(),
                    url: "https://example.org/a".to_owned()
                },
                Inline::Text(", and ".to_owned()),
                Inline::Link {
                    text: "docs".to_owned(),
                    url: "https://docs.example".to_owned()
                },
            ]
        );
    }

    #[test]
    fn rejects_unsafe_link_schemes() {
        assert_eq!(
            parse_inline("[run](javascript:alert(1))"),
            vec![Inline::Text("[run](javascript:alert(1))".to_owned())]
        );
    }

    #[test]
    fn rejects_plain_http_and_mailto_links() {
        assert_eq!(
            parse_inline("[site](http://example.org) and [mail](mailto:a@b.c)"),
            vec![Inline::Text(
                "[site](http://example.org) and [mail](mailto:a@b.c)".to_owned()
            )]
        );
    }

    #[test]
    fn bare_http_urls_are_not_rendered_as_links() {
        assert_eq!(
            parse_inline("see http://example.org"),
            vec![Inline::Text("see http://example.org".to_owned())]
        );
    }

    #[test]
    fn unmatched_markers_stay_literal() {
        assert_eq!(
            parse_inline("**unclosed and `code"),
            vec![Inline::Text("**unclosed and `code".to_owned())]
        );
    }

    #[test]
    fn unicode_text_survives_parsing() {
        assert_eq!(
            parse_inline("привет **мир** 👋"),
            vec![
                Inline::Text("привет ".to_owned()),
                Inline::Bold("мир".to_owned()),
                Inline::Text(" 👋".to_owned()),
            ]
        );
    }

    #[test]
    fn detects_headings_and_list_items() {
        assert_eq!(heading("## Заголовок"), Some((2, "Заголовок")));
        assert_eq!(heading("#nospace"), None);
        assert_eq!(list_item("- item"), Some("item"));
        assert_eq!(list_item("12. item"), Some("item"));
        assert_eq!(list_item("plain"), None);
    }

    #[test]
    fn intraword_underscores_are_not_emphasis() {
        assert_eq!(
            parse_inline("see my_file_name.txt now"),
            vec![Inline::Text("see my_file_name.txt now".to_owned())]
        );
        assert_eq!(
            parse_inline("snake_case_word"),
            vec![Inline::Text("snake_case_word".to_owned())]
        );
    }

    #[test]
    fn underscore_emphasis_still_works_at_word_boundaries() {
        assert_eq!(
            parse_inline("_italic_ and a _b_ c and (_b_)"),
            vec![
                Inline::Italic("italic".to_owned()),
                Inline::Text(" and a ".to_owned()),
                Inline::Italic("b".to_owned()),
                Inline::Text(" c and (".to_owned()),
                Inline::Italic("b".to_owned()),
                Inline::Text(")".to_owned()),
            ]
        );
    }

    #[test]
    fn asterisks_around_whitespace_stay_literal() {
        assert_eq!(
            parse_inline("2 * 3 * 4"),
            vec![Inline::Text("2 * 3 * 4".to_owned())]
        );
        assert_eq!(
            parse_inline("*a* and *a b*"),
            vec![
                Inline::Italic("a".to_owned()),
                Inline::Text(" and ".to_owned()),
                Inline::Italic("a b".to_owned()),
            ]
        );
    }

    #[test]
    fn empty_markers_render_literally() {
        assert_eq!(
            parse_inline("**** and ~~~~ and ``"),
            vec![Inline::Text("**** and ~~~~ and ``".to_owned())]
        );
    }

    #[test]
    fn pathological_marker_walls_parse_quickly() {
        let cases: &[String] = &[
            "[".repeat(100_000),
            "*".repeat(100_000),
            "_".repeat(100_000),
            "**".repeat(50_000),
        ];
        for input in cases {
            let started = std::time::Instant::now();
            let _ = parse_inline(input);
            assert!(
                started.elapsed() < std::time::Duration::from_secs(2),
                "parse_inline took too long for {} bytes",
                input.len()
            );
        }
    }

    #[test]
    fn oversized_lines_are_not_inline_parsed() {
        // The guard in `render_line` relies on the byte-length check; verify
        // the bound is sane and that `find_within` caps its search window so a
        // long line cannot trigger a full scan per marker.
        let line = "x".repeat(MAX_INLINE_LINE + 1);
        assert!(line.len() > MAX_INLINE_LINE);
        assert_eq!(find_within("abcdef", "f", 4), None);
        assert_eq!(find_within("abcdef", "c", 4), Some(2));
    }

    #[test]
    fn parse_message_splits_into_blocks() {
        assert_eq!(
            parse_message("# Title\n\n- item\n> quote\n```\ncode\n```\nplain"),
            vec![
                Block::Heading {
                    level: 1,
                    text: "Title".to_owned()
                },
                Block::Blank,
                Block::ListItem(vec![Inline::Text("item".to_owned())]),
                Block::Quote(vec![Inline::Text("quote".to_owned())]),
                Block::Code("code\n".to_owned()),
                Block::Paragraph(vec![Inline::Text("plain".to_owned())]),
            ]
        );
    }

    #[test]
    fn an_unterminated_fence_is_still_a_code_block() {
        assert_eq!(
            parse_message("```\nleft open"),
            vec![Block::Code("left open\n".to_owned())]
        );
    }

    #[test]
    fn oversized_lines_become_plain_blocks() {
        let line = "x".repeat(MAX_INLINE_LINE + 1);
        assert_eq!(parse_message(&line), vec![Block::Plain(line)]);
    }

    #[test]
    fn markdown_cache_reuses_parsed_blocks_and_clears_explicitly() {
        let mut cache = MarkdownCache::default();
        let first = cache.get_or_parse("hello **world**");
        let second = cache.get_or_parse("hello **world**");
        assert!(Rc::ptr_eq(&first, &second));
        let third = cache.get_or_parse("different");
        assert!(!Rc::ptr_eq(&first, &third));
        cache.clear();
        assert!(!Rc::ptr_eq(&first, &cache.get_or_parse("hello **world**")));
    }

    #[test]
    fn markdown_cache_evicts_lru_entry_without_clearing_recent_entries() {
        let mut cache = MarkdownCache::default();
        let texts = (0..MAX_MARKDOWN_CACHE_ENTRIES)
            .map(|index| format!("message-{index}"))
            .collect::<Vec<_>>();
        let oldest_key = message_hash(&texts[0]);
        let next_oldest_key = message_hash(&texts[1]);
        for text in &texts {
            cache.get_or_parse(text);
        }
        // Touch the oldest so the second one becomes least recently used.
        cache.get_or_parse(&texts[0]);
        cache.get_or_parse("overflow");
        assert!(cache.entries.contains_key(&oldest_key));
        assert!(!cache.entries.contains_key(&next_oldest_key));
        assert!(cache.estimated_bytes <= MAX_MARKDOWN_CACHE_BYTES);
    }

    #[test]
    fn oversized_markdown_is_rendered_but_not_cached() {
        let mut cache = MarkdownCache::default();
        let huge = "x".repeat(MAX_MARKDOWN_CACHE_BYTES + 1);
        let parsed = cache.get_or_parse(&huge);
        assert!(!parsed.is_empty());
        assert!(cache.entries.is_empty());
        assert_eq!(cache.estimated_bytes, 0);
    }
}
