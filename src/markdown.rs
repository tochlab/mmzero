use eframe::egui;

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

pub fn parse_inline(input: &str) -> Vec<Inline> {
    let mut spans = Vec::new();
    let mut buffer = String::new();
    let mut index = 0;
    while index < input.len() {
        let rest = &input[index..];
        if let Some(stripped) = rest.strip_prefix("**")
            && let Some(end) = stripped.find("**")
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Bold(stripped[..end].to_owned()));
            index += 2 + end + 2;
            continue;
        }
        if let Some(stripped) = rest.strip_prefix("~~")
            && let Some(end) = stripped.find("~~")
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Strike(stripped[..end].to_owned()));
            index += 2 + end + 2;
            continue;
        }
        if let Some(stripped) = rest.strip_prefix('`')
            && let Some(end) = stripped.find('`')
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
        if rest.starts_with('*')
            && !rest.starts_with("**")
            && let Some(stripped) = rest.strip_prefix('*')
            && let Some(end) = stripped.find('*')
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Italic(stripped[..end].to_owned()));
            index += 1 + end + 1;
            continue;
        }
        if rest.starts_with('_')
            && !rest.starts_with("__")
            && let Some(stripped) = rest.strip_prefix('_')
            && let Some(end) = stripped.find('_')
        {
            flush(&mut buffer, &mut spans);
            spans.push(Inline::Italic(stripped[..end].to_owned()));
            index += 1 + end + 1;
            continue;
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
    let close_text = input[1..].find(']')? + 1;
    let after_text = &input[close_text + 1..];
    if !after_text.starts_with('(') {
        return None;
    }
    let close_url = after_text[1..].find(')')? + 1;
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

pub fn render_message(ui: &mut egui::Ui, text: &str) {
    let mut code_block = String::new();
    let mut in_code_block = false;
    for line in text.split('\n') {
        if line.trim_start().starts_with("```") {
            if in_code_block {
                render_code_block(ui, &code_block);
                code_block.clear();
            }
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            code_block.push_str(line);
            code_block.push('\n');
            continue;
        }
        render_line(ui, line);
    }
    if in_code_block {
        render_code_block(ui, &code_block);
    }
}

fn render_line(ui: &mut egui::Ui, line: &str) {
    let trimmed = line.trim_end();
    if trimmed.trim().is_empty() {
        ui.add_space(4.0);
        return;
    }
    if matches!(trimmed.trim(), "---" | "***" | "___") {
        ui.separator();
        return;
    }
    if let Some((level, rest)) = heading(trimmed) {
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
        ui.label(egui::RichText::new(rest).strong().size(size));
        return;
    }
    let trimmed_start = trimmed.trim_start();
    if let Some(rest) = trimmed_start.strip_prefix('>') {
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(
                egui::RichText::new("▏ ")
                    .color(ui.visuals().weak_text_color())
                    .strong(),
            );
            render_spans(
                ui,
                &parse_inline(rest),
                Some(ui.visuals().weak_text_color()),
                false,
            );
        });
        return;
    }
    if let Some(rest) = list_item(trimmed_start) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label("• ");
            render_spans(ui, &parse_inline(rest), None, false);
        });
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        render_spans(ui, &parse_inline(line), None, false);
    });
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

fn render_spans(ui: &mut egui::Ui, spans: &[Inline], color: Option<egui::Color32>, strong: bool) {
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
                ui.hyperlink_to(text, url);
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
}
