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
fn escaped_backslash_does_not_break_emoji_or_url_markup() {
    let shortcode = prepare(r"\:smile:");
    assert!(!shortcode.text.contains("![](emoji:"));
    let unicode = prepare("C:\\😀");
    assert!(!unicode.text.contains("![]("));
    let url = prepare(r"\https://example.com");
    assert!(!url.text.contains("<https://"));
}

#[test]
fn skin_tone_shortcodes_use_the_base_images() {
    let prepared = prepare(":thumbsup_dark_skin_tone: :thumbsup::skin-tone-4:");
    assert_eq!(prepared.text.matches("![](emoji:").count(), 2);
    assert!(!prepared.text.contains("skin-tone"));
    assert!(!prepared.text.contains("thumbsup"));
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
