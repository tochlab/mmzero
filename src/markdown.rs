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
                    edits.push(Edit::Insert {
                        at: range.start + url.start,
                        text: "<".to_owned(),
                    });
                    edits.push(Edit::Insert {
                        at: range.start + url.end,
                        text: ">".to_owned(),
                    });
                    push_link(
                        &mut links,
                        &text[range.start + url.start..range.start + url.end],
                    );
                }
                for (span, replacement) in emoji_replacements(value, custom, &urls) {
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
    if end == 0 || !rest[end..].starts_with(':') {
        return None;
    }
    Some((end + 2, &rest[..end]))
}

fn emoji_image_uri(name: &str, custom: &CustomEmojiState) -> Option<String> {
    if let Some(entry) = emoji::find_exact(name) {
        return Some(format!("{}{}", emoji::EMOJI_SCHEME, entry.id()));
    }
    custom
        .get(name)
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
mod tests {
    use super::*;
    use crate::ui::TestContextExt;

    fn prepare(text: &str) -> PreparedMessage {
        prepare_message(text, &CustomEmojiState::default())
    }

    #[test]
    fn strikethrough_markup_is_rendered_with_a_struck_text_section() {
        let ctx = egui::Context::default();
        let mut cache = MarkdownCache::default();
        let custom = CustomEmojiState::default();
        let mut struck = false;
        fn collect(shape: &egui::epaint::Shape, struck: &mut bool) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    if text
                        .galley
                        .job
                        .sections
                        .iter()
                        .any(|section| section.format.strikethrough != egui::Stroke::NONE)
                    {
                        *struck = true;
                    }
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, struck);
                    }
                }
                _ => {}
            }
        }
        let output = ctx.run_test_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                ..Default::default()
            },
            |ui| {
                let _ = cache.render(ui, "~~hello~~", &custom);
            },
        );
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut struck);
        }
        assert!(
            struck,
            "the strikethrough text was rendered without a stroke"
        );
    }

    fn text_shape_colors(
        output: &egui::FullOutput,
    ) -> Vec<(String, egui::Color32, Option<egui::Color32>)> {
        fn collect(
            shape: &egui::epaint::Shape,
            texts: &mut Vec<(String, egui::Color32, Option<egui::Color32>)>,
        ) {
            match shape {
                egui::epaint::Shape::Text(text) => texts.push((
                    text.galley.text().to_owned(),
                    text.fallback_color,
                    text.override_text_color,
                )),
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, texts);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut texts);
        }
        texts
    }

    fn rendered_texts(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        fn collect(shape: &egui::epaint::Shape, texts: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(text) => texts.push((
                    text.galley.text().to_owned(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, texts);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn dark_messages_keep_the_hyperlink_color_on_links() {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::Theme::Dark);
        ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.visuals = egui::Visuals::dark();
            style.visuals.hyperlink_color = egui::Color32::from_rgb(38, 130, 190);
        });
        let mut cache = MarkdownCache::default();
        let output = ctx.run_test_ui(egui::RawInput::default(), |ui| {
            cache.render(
                ui,
                "plain [link](https://example.com)",
                &CustomEmojiState::default(),
            );
        });
        let texts = text_shape_colors(&output);

        assert!(
            texts.iter().any(|(text, fallback, override_color)| {
                text.contains("plain")
                    && *fallback == DARK_MESSAGE_TEXT_COLOR
                    && override_color.is_none()
            }),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|(text, fallback, override_color)| {
                text.contains("link")
                    && *fallback == egui::Color32::from_rgb(38, 130, 190)
                    && override_color.is_none()
            }),
            "{texts:?}"
        );
    }

    fn render(cache: &mut MarkdownCache, text: &str) -> (Vec<(String, egui::Rect)>, Vec<String>) {
        let ctx = egui::Context::default();
        let mut links = Vec::new();
        let output = ctx.run_test_ui(egui::RawInput::default(), |ui| {
            links = cache.render(ui, text, &CustomEmojiState::default());
        });
        (rendered_texts(&output), links)
    }

    fn render_frame(
        ctx: &egui::Context,
        cache: &mut MarkdownCache,
        text: &str,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        ctx.run_test_ui(input, |ui| {
            cache.render(ui, text, &CustomEmojiState::default());
            block_disallowed_open_urls(ui.ctx());
        })
    }

    fn open_urls(output: &egui::FullOutput) -> Vec<String> {
        output
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::OpenUrl(url) => Some(url.url.clone()),
                _ => None,
            })
            .collect()
    }

    fn click_link(text: &str, needle: &str) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut cache = MarkdownCache::default();
        let output = render_frame(&ctx, &mut cache, text, Vec::new());
        let rect = text_rect(&rendered_texts(&output), needle);
        let pos = rect.center();
        render_frame(&ctx, &mut cache, text, vec![egui::Event::PointerMoved(pos)]);
        render_frame(
            &ctx,
            &mut cache,
            text,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let output = render_frame(
            &ctx,
            &mut cache,
            text,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        open_urls(&output)
    }

    fn text_rect(texts: &[(String, egui::Rect)], needle: &str) -> egui::Rect {
        texts
            .iter()
            .find(|(text, _)| text == needle)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{needle:?} was not rendered: {texts:?}"))
    }

    #[test]
    fn soft_breaks_become_hard_breaks() {
        let prepared = prepare("line one\nline two");
        assert_eq!(prepared.text, "line one  \nline two");
    }

    #[test]
    fn soft_breaks_inside_code_stay_untouched() {
        let prepared = prepare("```\nline one\nline two\n```");
        assert!(!prepared.text.contains("  \n"));
    }

    #[test]
    fn bare_urls_are_wrapped_outside_code_and_links() {
        let prepared = prepare(
            "see https://example.com/a, http://x.test/(b)\n\n`https://code.test`\n\n```\nhttps://fence.test\n```\n\n[docs](https://docs.test)",
        );
        assert!(prepared.text.contains("<https://example.com/a>"));
        assert!(prepared.text.contains("<http://x.test/(b)>"));
        assert!(!prepared.text.contains("<https://code.test>"));
        assert!(!prepared.text.contains("<https://fence.test>"));
        assert_eq!(
            prepared.links,
            vec![
                "https://example.com/a".to_owned(),
                "http://x.test/(b)".to_owned(),
                "https://docs.test".to_owned(),
            ]
        );
    }

    #[test]
    fn unsafe_link_schemes_are_not_collected() {
        let prepared = prepare("[run](javascript:alert(1)) and [site](https://ok.test)");
        assert_eq!(prepared.links, vec!["https://ok.test".to_owned()]);
    }

    #[test]
    fn multiline_image_alt_keeps_spaces() {
        let prepared = prepare("![alt\nline](https://example.com/y.png)");
        assert_eq!(prepared.text, "alt line");
    }

    #[test]
    fn emphasis_around_a_bare_url_is_not_part_of_the_link() {
        let prepared = prepare("*https://example.com*");
        assert!(prepared.text.contains("<https://example.com>"));
        assert_eq!(prepared.links, vec!["https://example.com".to_owned()]);
    }

    #[test]
    fn uppercase_bare_urls_are_wrapped() {
        let prepared = prepare("see HTTPS://EXAMPLE.COM now");
        assert_eq!(prepared.text, "see <HTTPS://EXAMPLE.COM> now");
        assert_eq!(prepared.links, vec!["HTTPS://EXAMPLE.COM".to_owned()]);
    }

    #[test]
    fn links_with_parentheses_are_collected() {
        let prepared = prepare("[wiki](https://en.wikipedia.org/wiki/Foo_(bar))");
        assert_eq!(
            prepared.links,
            vec!["https://en.wikipedia.org/wiki/Foo_(bar)".to_owned()]
        );
    }

    #[test]
    fn images_become_alt_text() {
        let prepared = prepare("before ![alt *text*](https://example.com/y.png) after");
        assert_eq!(prepared.text, "before alt text after");
        assert!(prepared.links.is_empty());
    }

    #[test]
    fn images_without_alt_become_links() {
        let prepared = prepare("![](https://example.com/y.png)");
        assert_eq!(prepared.text, "<https://example.com/y.png>");
        assert_eq!(prepared.links, vec!["https://example.com/y.png".to_owned()]);
    }

    #[test]
    fn duplicates_are_collected_once() {
        let prepared = prepare("[a](https://example.com) https://example.com");
        assert_eq!(prepared.links, vec!["https://example.com".to_owned()]);
    }

    #[test]
    fn oversized_messages_render_as_plain_text() {
        let text = "x".repeat(MAX_MARKDOWN_MESSAGE_BYTES + 1);
        let prepared = prepare(&text);
        assert!(prepared.plain);
        assert!(prepared.links.is_empty());
    }

    #[test]
    fn oversized_tables_fall_back_to_plain_text() {
        let cells = std::iter::repeat_n("a", MAX_TABLE_CELLS + 1)
            .collect::<Vec<_>>()
            .join("|");
        let delimiters = std::iter::repeat_n("-", MAX_TABLE_CELLS + 1)
            .collect::<Vec<_>>()
            .join("|");
        let text = format!("| {cells} |\n| {delimiters} |\n");
        assert!(text.len() < MAX_MARKDOWN_MESSAGE_BYTES);
        let prepared = prepare(&text);
        assert!(prepared.plain);
        assert!(prepared.links.is_empty());
    }

    #[test]
    fn tables_render_as_columns() {
        let mut cache = MarkdownCache::default();
        let (texts, links) = render(&mut cache, "| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(links.is_empty());
        let a = text_rect(&texts, "a");
        let b = text_rect(&texts, "b");
        let one = text_rect(&texts, "1");
        let two = text_rect(&texts, "2");
        assert!(b.left() > a.left());
        assert!(two.left() > one.left());
        assert!(one.top() > a.top());
    }

    #[test]
    fn table_cells_with_links_are_collected() {
        let mut cache = MarkdownCache::default();
        let (texts, links) = render(
            &mut cache,
            "| site | note |\n|---|---|\n| https://example.com | [docs](https://docs.test) |",
        );
        assert_eq!(
            links,
            vec![
                "https://example.com".to_owned(),
                "https://docs.test".to_owned()
            ]
        );
        assert!(texts.iter().any(|(text, _)| text == "https://example.com"));
        assert!(texts.iter().any(|(text, _)| text == "docs"));
    }

    #[test]
    fn line_breaks_survive_rendering() {
        let mut cache = MarkdownCache::default();
        let (texts, _) = render(&mut cache, "line one\nline two");
        let first = text_rect(&texts, "line one");
        let second = text_rect(&texts, "line two");
        assert!(second.top() > first.top());
    }

    #[test]
    fn nested_formatting_has_no_literal_markers() {
        let mut cache = MarkdownCache::default();
        let (texts, _) = render(&mut cache, "***both*** and **bold `code`**");
        assert!(texts.iter().all(|(text, _)| !text.contains('*')));
        assert!(texts.iter().any(|(text, _)| text == "both"));
    }

    #[test]
    fn explicit_links_are_collected_and_rendered() {
        let mut cache = MarkdownCache::default();
        let (texts, links) = render(&mut cache, "[docs](https://example.com/docs)");
        assert_eq!(links, vec!["https://example.com/docs".to_owned()]);
        assert!(texts.iter().any(|(text, _)| text == "docs"));
    }

    #[test]
    fn allowed_link_clicks_open_in_the_browser() {
        assert_eq!(
            click_link("[x](https://example.com)", "x"),
            vec!["https://example.com".to_owned()]
        );
        assert_eq!(
            click_link("[x](http://example.com)", "x"),
            vec!["http://example.com".to_owned()]
        );
    }

    #[test]
    fn disallowed_link_clicks_do_not_open() {
        assert!(click_link("[x](javascript:alert(1))", "x").is_empty());
        assert!(click_link("[x](file:///etc/passwd)", "x").is_empty());
        assert!(click_link("[x](mailto:a@b.c)", "x").is_empty());
    }

    #[test]
    fn disallowed_open_url_commands_are_removed() {
        let mut commands = vec![
            egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab("javascript:alert(1)")),
            egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab("https://example.com")),
            egui::OutputCommand::CopyText("kept".to_owned()),
        ];
        filter_open_url_commands(&mut commands);
        let urls = commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::OpenUrl(url) => Some(url.url.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(urls, vec!["https://example.com".to_owned()]);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
        );
    }

    #[test]
    fn markdown_cache_reuses_prepared_messages_and_clears_explicitly() {
        let mut cache = MarkdownCache::default();
        let first = cache.get_or_prepare("hello **world**", &CustomEmojiState::default());
        let second = cache.get_or_prepare("hello **world**", &CustomEmojiState::default());
        assert!(Rc::ptr_eq(&first, &second));
        let third = cache.get_or_prepare("different", &CustomEmojiState::default());
        assert!(!Rc::ptr_eq(&first, &third));
        cache.clear();
        assert!(!Rc::ptr_eq(
            &first,
            &cache.get_or_prepare("hello **world**", &CustomEmojiState::default())
        ));
    }

    #[test]
    fn markdown_cache_evicts_lru_entry_without_clearing_recent_entries() {
        let mut cache = MarkdownCache::default();
        let texts = (0..MAX_MARKDOWN_CACHE_ENTRIES)
            .map(|index| format!("message-{index}"))
            .collect::<Vec<_>>();
        let oldest_key = prepared_hash(&texts[0], &CustomEmojiState::default());
        let next_oldest_key = prepared_hash(&texts[1], &CustomEmojiState::default());
        for text in &texts {
            cache.get_or_prepare(text, &CustomEmojiState::default());
        }

        cache.get_or_prepare(&texts[0], &CustomEmojiState::default());
        cache.get_or_prepare("overflow", &CustomEmojiState::default());
        assert!(cache.entries.contains_key(&oldest_key));
        assert!(!cache.entries.contains_key(&next_oldest_key));
        assert!(cache.estimated_bytes <= MAX_MARKDOWN_CACHE_BYTES);
    }
    struct StubLoader;

    impl egui::load::TextureLoader for StubLoader {
        fn id(&self) -> &str {
            "mmzero-test-emoji-stub"
        }

        fn load(
            &self,
            ctx: &egui::Context,
            uri: &str,
            options: egui::TextureOptions,
            _size_hint: egui::load::SizeHint,
        ) -> egui::load::TextureLoadResult {
            if !uri.starts_with("emoji") {
                return Err(egui::load::LoadError::NotSupported);
            }
            let texture = ctx.load_texture(
                uri,
                egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255, 0, 0, 255]),
                options,
            );
            Ok(egui::load::TexturePoll::Ready {
                texture: egui::load::SizedTexture::new(texture.id(), egui::vec2(12.0, 12.0)),
            })
        }

        fn forget(&self, _uri: &str) {}

        fn forget_all(&self) {}

        fn byte_size(&self) -> usize {
            0
        }
    }

    fn textured_rects(output: &egui::FullOutput) -> usize {
        fn collect(shape: &egui::epaint::Shape, images: &mut usize) {
            match shape {
                egui::epaint::Shape::Rect(rect) if rect.brush.is_some() => *images += 1,
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, images);
                    }
                }
                _ => {}
            }
        }
        let mut images = 0;
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut images);
        }
        images
    }

    #[test]
    fn inline_emoji_are_drawn_as_images_between_text() {
        let ctx = egui::Context::default();
        ctx.add_texture_loader(std::sync::Arc::new(StubLoader));
        let mut cache = MarkdownCache::default();
        let custom = CustomEmojiState::default();
        let output = ctx.run_test_ui(egui::RawInput::default(), |ui| {
            cache.render(ui, "left \u{1F600} right", &custom);
        });
        assert!(textured_rects(&output) > 0, "the emoji image was not drawn");
        let texts = rendered_texts(&output);
        assert!(texts.iter().any(|(text, _)| text == "left "));
        assert!(texts.iter().any(|(text, _)| text == " right"));
    }

    fn custom_with(name: &str, id: &str) -> CustomEmojiState {
        let mut custom = CustomEmojiState::default();
        custom.add(crate::mattermost::CustomEmoji {
            id: id.into(),
            name: name.to_owned(),
        });
        custom
    }

    #[test]
    fn unicode_emoji_become_inline_images() {
        let prepared = prepare("hi \u{1F600} and \u{2764}\u{FE0F}!");
        assert!(prepared.text.contains("![](emoji:"), "{}", prepared.text);
        assert!(!prepared.text.contains('\u{1F600}'));
    }

    #[test]
    fn shortcodes_become_images_but_code_stays() {
        let prepared = prepare(":+1: `:smile:`");
        assert!(prepared.text.contains("![](emoji:"), "{}", prepared.text);
        assert!(prepared.text.contains("`:smile:`"));
    }

    #[test]
    fn unknown_shortcodes_stay_literal() {
        let prepared = prepare(":definitely_not_an_emoji:");
        assert_eq!(prepared.text, ":definitely_not_an_emoji:");
    }

    #[test]
    fn custom_shortcodes_use_the_custom_scheme() {
        let custom = custom_with("party_parrot", "emoji-1");
        let prepared = prepare_message(":party_parrot:", &custom);
        assert!(
            prepared.text.contains("![](emoji-custom://emoji-1)"),
            "{}",
            prepared.text
        );
    }

    #[test]
    fn emoji_inside_urls_are_not_replaced() {
        let prepared = prepare("see https://example.com/:+1: now");
        assert!(prepared.text.contains("<https://example.com/:+1>"));
        assert!(!prepared.text.contains("![](emoji:"));
    }

    #[test]
    fn unsupported_clusters_stay_literal() {
        let family = prepare("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}");
        assert!(!family.text.contains("![](emoji:"));
        let flag = prepare("\u{1F1FA}\u{1F1F8}");
        assert!(!flag.text.contains("![](emoji:"));
    }

    #[test]
    fn list_content_stays_aligned_with_its_marker_and_links() {
        fn collect(
            shape: &egui::epaint::Shape,
            text_y: &mut Vec<(String, f32)>,
            marker_y: &mut Option<f32>,
            image_y: &mut Option<f32>,
        ) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    let glyph_y = text
                        .galley
                        .rows
                        .first()
                        .and_then(|row| row.glyphs.first())
                        .map(|glyph| text.pos.y + glyph.pos.y)
                        .unwrap_or(text.pos.y);
                    text_y.push((text.galley.text().to_owned(), glyph_y));
                }
                egui::epaint::Shape::Circle(circle) if marker_y.is_none() => {
                    *marker_y = Some(circle.center.y);
                }
                egui::epaint::Shape::Rect(rect) if rect.brush.is_some() && image_y.is_none() => {
                    *image_y = Some(rect.rect.center().y);
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, text_y, marker_y, image_y);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        ctx.add_texture_loader(std::sync::Arc::new(StubLoader));
        let mut cache = MarkdownCache::default();
        let output = ctx.run_test_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.spacing_mut().interact_size.y = 30.0;
                cache.render(
                    ui,
                    "- \u{1F600} plain [link](https://example.com) tail",
                    &CustomEmojiState::default(),
                );
            },
        );
        let mut texts = Vec::new();
        let mut marker_y = None;
        let mut image_y = None;
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut texts, &mut marker_y, &mut image_y);
        }
        let marker_y = marker_y.unwrap_or_else(|| panic!("no list marker: {texts:?}"));
        let image_y = image_y.unwrap_or_else(|| panic!("no emoji image: {texts:?}"));
        let plain_y = texts
            .iter()
            .find(|(text, _)| text.contains("plain"))
            .map(|(_, y)| *y)
            .unwrap_or_else(|| panic!("no plain text: {texts:?}"));
        let link_y = texts
            .iter()
            .find(|(text, _)| text.contains("link"))
            .map(|(_, y)| *y)
            .unwrap_or_else(|| panic!("no link text: {texts:?}"));
        assert!((plain_y - link_y).abs() <= 1.5, "{texts:?}");
        assert!((marker_y - image_y).abs() <= 1.0, "{texts:?}");
    }

    #[test]
    fn bare_url_before_line_break_stays_a_valid_autolink() {
        let prepared = prepare("https://example.com\nnext line");
        assert_eq!(prepared.text, "<https://example.com>  \nnext line");
        assert_eq!(prepared.links, vec!["https://example.com".to_owned()]);
    }

    #[test]
    fn nested_images_do_not_panic_or_corrupt_markdown() {
        let prepared = prepare("![![x](a.png) ![y](c.png)](https://example.com/outer.png)");
        assert_eq!(prepared.text, "x y");
        let with_url = prepare("![![x](a.png) https://example.com/in-alt](b.png)");
        assert!(with_url.text.contains("x"));
        assert!(with_url.links.is_empty());
    }

    #[test]
    fn custom_shortcodes_reject_unsafe_ids() {
        let custom = custom_with("bad", "id)[click](javascript:alert(1))");
        let prepared = prepare_message(":bad:", &custom);
        assert_eq!(prepared.text, ":bad:");
    }

    #[test]
    fn prepared_cache_key_follows_custom_emoji_changes() {
        let mut cache = MarkdownCache::default();
        let empty = CustomEmojiState::default();
        let first = cache.get_or_prepare(":party_parrot:", &empty);
        let mut custom = CustomEmojiState::default();
        custom.add(crate::mattermost::CustomEmoji {
            id: "emoji-1".into(),
            name: "party_parrot".to_owned(),
        });
        let second = cache.get_or_prepare(":party_parrot:", &custom);
        assert!(!Rc::ptr_eq(&first, &second));
        assert!(second.text.contains("![](emoji-custom://emoji-1)"));
    }
}
