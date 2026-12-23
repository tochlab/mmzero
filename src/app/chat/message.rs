use super::*;
use crate::reactions::{ReactionGroup, ReactionReactor};
use crate::state::{PresenceState, ReactorNameStatus, ReactorNamesState};

const REACTION_CHIP_HEIGHT: f32 = 26.0;
const REACTION_CHIP_RADIUS: u8 = 10;
const REACTION_CHIP_PADDING: f32 = 8.0;
const REACTION_EMOJI_SIZE: f32 = 18.0;
const REACTION_EMOJI_GAP: f32 = 5.0;
const REACTION_ROW_SPACING: f32 = 5.0;

pub(super) fn message_card(
    ui: &mut egui::Ui,
    post: &Post,
    can_open_thread: bool,
    is_own: bool,
    context: &mut CardContext<'_, '_>,
) -> MessageAction {
    message_card_view(ui, post, can_open_thread, is_own, context, false)
}

pub(super) fn pinned_message_card(
    ui: &mut egui::Ui,
    post: &Post,
    is_own: bool,
    context: &mut CardContext<'_, '_>,
) -> MessageAction {
    message_card_view(ui, post, false, is_own, context, true)
}

fn message_card_view(
    ui: &mut egui::Ui,
    post: &Post,
    can_open_thread: bool,
    is_own: bool,
    context: &mut CardContext<'_, '_>,
    compact: bool,
) -> MessageAction {
    let current_user_id = context.current_user_id;
    let load_images = context.load_images;
    let presence = &mut *context.presence;
    let reactor_names = &mut *context.reactor_names;
    let caches = &mut *context.caches;
    let images = &mut *caches.images;
    let markdown = &mut *caches.markdown;
    let emoji_textures = &mut *caches.emoji_textures;
    let custom_emoji = caches.custom_emoji;
    let reactions = &mut *caches.reactions;
    let opens_thread = can_open_thread && post.root_id.is_empty();
    let can_edit = can_edit_post(post, is_own);
    let avatar_size = if compact {
        avatar::PINNED_SIZE
    } else {
        avatar::MESSAGE_SIZE
    };

    let secondary_click = ui::keyboard_available(ui)
        .then(|| context_secondary_click(ui.ctx()))
        .flatten();
    let visible_clip = ui.clip_rect();
    let mut action = MessageAction::None;
    let mut profile_request = None;
    let mut context_links = Vec::new();
    ui.push_id(&post.id, |ui| {
        let fill = if is_own {
            ui.visuals().selection.bg_fill.gamma_multiply(0.48)
        } else {
            ui.visuals().faint_bg_color
        };
        let author = if post.username.trim().is_empty() {
            crate::mattermost::UNKNOWN_USER
        } else {
            &post.username
        };
        let card = egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    avatar::user_avatar(
                        ui,
                        &post.user_id,
                        author,
                        avatar_size,
                        images,
                        presence,
                        load_images,
                    );
                    let details_width = ui.available_width().max(0.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(details_width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(details_width);
                            ui.horizontal(|ui| {
                                let author_response = if compact {
                                    ui.add(egui::Label::new(egui::RichText::new(author).strong()))
                                } else {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(author).strong())
                                            .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                };
                                if !compact && !post.user_id.is_empty() && author_response.clicked()
                                {
                                    profile_request = Some((
                                        post.user_id.to_string(),
                                        author_global_rect(&author_response),
                                        author.to_owned(),
                                    ));
                                }
                                ui.small(display::format_full_local(post.create_at));
                                if post.edit_at > 0 {
                                    ui.small("(edited)").on_hover_ui(|ui| {
                                        ui.label(format!(
                                            "Edited {}",
                                            display::format_full_local(post.edit_at)
                                        ));
                                    });
                                }
                                if post.is_pinned && !compact {
                                    ui.small("📌").on_hover_text("Pinned message");
                                }
                            });
                            if compact {
                                let summary = crate::preview::summary(post);
                                let preview =
                                    crate::preview::truncate_with_ellipsis(summary, 2_000);
                                if !preview.is_empty() {
                                    context_links = markdown.render(ui, &preview, custom_emoji);
                                }
                                if !post.metadata.files.is_empty() {
                                    let names = post
                                        .metadata
                                        .files
                                        .iter()
                                        .take(3)
                                        .map(FileAttachment::display_name)
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!("📎 {names}")).weak(),
                                        )
                                        .truncate(),
                                    );
                                }
                                return;
                            }
                            context_links = markdown.render(ui, &post.message, custom_emoji);
                            for attachment in &post.props.attachments {
                                ui.add_space(4.0);
                                for link in
                                    message_attachment_card(ui, attachment, markdown, custom_emoji)
                                {
                                    if context_links.len() >= 32 {
                                        break;
                                    }
                                    if !context_links.contains(&link) {
                                        context_links.push(link);
                                    }
                                }
                            }
                            let mut image_index = 0usize;
                            for file in &post.metadata.files {
                                ui.add_space(4.0);
                                if file.is_displayable_image() {
                                    if image_attachment(ui, file, images, load_images) {
                                        let files = post
                                            .metadata
                                            .files
                                            .iter()
                                            .filter(|file| file.is_displayable_image())
                                            .cloned()
                                            .collect();
                                        action = MessageAction::OpenImage {
                                            files,
                                            index: image_index,
                                        };
                                    }
                                    image_index += 1;
                                } else if attachment_row(ui, file) {
                                    action = MessageAction::DownloadFile(file.clone());
                                }
                            }

                            let reaction_groups = reactions.get_or_compute(
                                &post.id,
                                reaction_hash(post),
                                &post.metadata.reactions,
                                current_user_id,
                            );
                            if let Some(reaction_action) = reaction_row(
                                ui,
                                &post.id,
                                reaction_groups,
                                images,
                                emoji_textures,
                                custom_emoji,
                                reactor_names,
                            ) {
                                action = reaction_action;
                            }

                            if opens_thread
                                && post.reply_count > 0
                                && ui
                                    .button(display::reply_count_label(post.reply_count))
                                    .clicked()
                            {
                                action = MessageAction::OpenThread;
                            }
                        },
                    );
                });
            });
        if !compact
            && let Some(pos) = secondary_click
                .filter(|pos| secondary_click_hits(card.response.rect, visible_clip, *pos))
        {
            let attachments_text = attachment_copy_text(post);
            let copy_source = if post.message.trim().is_empty() {
                attachments_text.clone()
            } else {
                format!("{}\n{}", post.message.as_str(), attachments_text)
            };
            let copy_text =
                context_selection(ui.ctx()).filter(|text| copy_source.contains(text.as_str()));
            let message = if post.message.trim().is_empty() {
                attachments_text
            } else {
                post.message.to_string()
            };
            action = MessageAction::ShowThreadMenu {
                pos,
                copy_text,
                links: context_links,
                images: post
                    .metadata
                    .files
                    .iter()
                    .filter(|file| file.is_displayable_image())
                    .cloned()
                    .collect(),
                message,
                can_open_thread: opens_thread,
                can_edit,
                pinned: post.is_pinned,
            };
        }
    });

    if matches!(action, MessageAction::None)
        && let Some((user_id, anchor, fallback_name)) = profile_request
    {
        action = MessageAction::OpenUserProfile {
            user_id,
            anchor,
            fallback_name,
        };
    }
    action
}

fn reaction_row(
    ui: &mut egui::Ui,
    post_id: &str,
    groups: &[ReactionGroup],
    images: &mut ImageCache,
    textures: &mut EmojiTextures,
    custom_emoji: &CustomEmojiState,
    reactor_names: &mut ReactorNamesState,
) -> Option<MessageAction> {
    if groups.is_empty() {
        return None;
    }
    let mut action = None;
    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = REACTION_ROW_SPACING;
        for group in groups {
            let emoji_name = group.emoji_name.to_owned();
            let count = if group.count > 1 {
                group.count.to_string()
            } else {
                String::new()
            };
            let texture: Option<egui::TextureHandle> = match emoji::find_display(&emoji_name) {
                Some(entry) => textures.texture(ui.ctx(), entry),
                None => custom_emoji.get_or_request(&emoji_name).and_then(|custom| {
                    let key = ImageKey::custom_emoji(custom.id.as_str());
                    images.ready_or_request(&key)
                }),
            };
            let response = match &texture {
                Some(texture) => reaction_chip(ui, texture, &count, group.own),
                None => {
                    let label = if group.count > 1 {
                        format!(":{emoji_name}: {}", group.count)
                    } else {
                        format!(":{emoji_name}:")
                    };
                    ui.add(
                        egui::Button::new(label)
                            .small()
                            .min_size(egui::vec2(0.0, REACTION_CHIP_HEIGHT)),
                    )
                }
            };
            let tooltip_id = response.id.with(("reaction-tooltip", emoji_name.as_str()));
            let ctx = ui.ctx();
            let chip_hovered = response.hovered() && ui.rect_contains_pointer(response.rect);
            let pointer_in_tooltip_region = ctx
                .data(|d| d.get_temp::<egui::Rect>(tooltip_id))
                .is_some_and(|tooltip_rect| {
                    ctx.pointer_interact_pos()
                        .is_some_and(|pos| response.rect.union(tooltip_rect).contains(pos))
                });
            if chip_hovered || pointer_in_tooltip_region {
                for reactor in &group.reactors {
                    reactor_names.mark_visible(reactor.user_id.as_str());
                }
                let names: &ReactorNamesState = reactor_names;
                let shown = egui::Tooltip::always_open(
                    ctx.clone(),
                    response.layer_id,
                    tooltip_id,
                    response.rect,
                )
                .show(|ui| {
                    reaction_hover_panel(ui, group, names, texture.as_ref(), &emoji_name);
                });
                if let Some(shown) = shown {
                    ctx.data_mut(|d| d.insert_temp(tooltip_id, shown.response.rect));
                }
            } else {
                ctx.data_mut(|d| d.remove::<egui::Rect>(tooltip_id));
            }
            if response.clicked() {
                action = Some(MessageAction::ToggleReaction {
                    post_id: post_id.to_owned(),
                    emoji_name,
                    own: group.own,
                });
            }
            if action.is_some() {
                break;
            }
        }
        if action.is_none()
            && ui
                .add(
                    egui::Button::new("+")
                        .small()
                        .min_size(egui::vec2(REACTION_CHIP_HEIGHT, REACTION_CHIP_HEIGHT)),
                )
                .on_hover_text("Add reaction")
                .clicked()
        {
            action = Some(MessageAction::OpenReactionPicker {
                post_id: post_id.to_owned(),
            });
        }
    });
    action
}

fn reaction_hover_panel(
    ui: &mut egui::Ui,
    group: &ReactionGroup,
    reactor_names: &ReactorNamesState,
    texture: Option<&egui::TextureHandle>,
    emoji_name: &str,
) {
    let mut reactors: Vec<&ReactionReactor> = group.reactors.iter().collect();
    reactors.sort_by(|a, b| {
        b.create_at
            .cmp(&a.create_at)
            .then_with(|| a.user_id.cmp(&b.user_id))
    });

    ui.horizontal(|ui| {
        match texture {
            Some(texture) => {
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::new(
                        texture.id(),
                        egui::vec2(16.0, 16.0),
                    ))
                    .sense(egui::Sense::hover()),
                );
            }
            None => {
                ui.label(format!(":{emoji_name}:"));
            }
        }
        ui.label(if group.count == 1 {
            "1 reaction".to_owned()
        } else {
            format!("{} reactions", group.count)
        });
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .max_height(240.0)
        .show(ui, |ui| {
            for reactor in reactors {
                let name = match reactor_names.status(reactor.user_id.as_str()) {
                    ReactorNameStatus::Resolved(name) => name.to_owned(),
                    ReactorNameStatus::Loading => "Loading\u{2026}".to_owned(),
                    ReactorNameStatus::Unavailable => crate::mattermost::UNKNOWN_USER.to_owned(),
                };
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.weak(display::format_full_local(reactor.create_at));
                });
            }
        });
}

fn reaction_chip(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    count: &str,
    own: bool,
) -> egui::Response {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(count.to_owned(), font, color);
    let content_width = REACTION_EMOJI_SIZE
        + if count.is_empty() {
            0.0
        } else {
            REACTION_EMOJI_GAP + galley.size().x
        };
    let size = egui::vec2(
        content_width + REACTION_CHIP_PADDING * 2.0,
        REACTION_CHIP_HEIGHT,
    );
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if own {
        ui.visuals().selection.bg_fill.gamma_multiply(0.6)
    } else if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        ui.visuals().faint_bg_color
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(REACTION_CHIP_RADIUS), fill);
    let natural = texture.size_vec2();
    let scale =
        (REACTION_EMOJI_SIZE / natural.x.max(1.0)).min(REACTION_EMOJI_SIZE / natural.y.max(1.0));
    let image_size = egui::vec2((natural.x * scale).max(1.0), (natural.y * scale).max(1.0));
    let image_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.left() + REACTION_CHIP_PADDING + REACTION_EMOJI_SIZE / 2.0,
            rect.center().y,
        ),
        image_size,
    );
    painter.image(
        texture.id(),
        image_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    if !count.is_empty() {
        let text_pos = egui::pos2(
            rect.left() + REACTION_CHIP_PADDING + REACTION_EMOJI_SIZE + REACTION_EMOJI_GAP,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, color);
    }
    if response.hovered() {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub(super) fn secondary_click_hits(card: egui::Rect, clip: egui::Rect, pos: egui::Pos2) -> bool {
    card.contains(pos) && clip.contains(pos)
}

pub(super) fn can_edit_post(post: &Post, is_own: bool) -> bool {
    is_own && !post.is_system_post()
}

fn message_attachment_card(
    ui: &mut egui::Ui,
    attachment: &crate::mattermost::MessageAttachment,
    markdown: &mut MarkdownCache,
    custom_emoji: &CustomEmojiState,
) -> Vec<String> {
    let mut links = Vec::new();
    let has_body = !attachment.pretext.trim().is_empty()
        || !attachment.author_name.trim().is_empty()
        || !attachment.title.trim().is_empty()
        || !attachment.text.trim().is_empty()
        || attachment
            .fields
            .iter()
            .any(|field| !field.title.trim().is_empty() || !field.value.trim().is_empty())
        || !attachment.footer.trim().is_empty()
        || attachment.ts.is_some();
    if !has_body && attachment.fallback.trim().is_empty() {
        return Vec::new();
    }
    let color = attachment_color(&attachment.color);
    let inner = egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .show(ui, |ui| {
            if !attachment.pretext.trim().is_empty() {
                ui.add(egui::Label::new(attachment.pretext.as_str()).wrap());
            }
            if !attachment.author_name.trim().is_empty() {
                attachment_heading(
                    ui,
                    attachment.author_name.as_str(),
                    &attachment.author_link,
                    &mut links,
                );
            }
            if !attachment.title.trim().is_empty() {
                attachment_heading(
                    ui,
                    attachment.title.as_str(),
                    &attachment.title_link,
                    &mut links,
                );
            }
            if !attachment.text.trim().is_empty() {
                links.extend(markdown.render(ui, &attachment.text, custom_emoji));
            }
            for field in &attachment.fields {
                if field.title.trim().is_empty() && field.value.trim().is_empty() {
                    continue;
                }
                ui.add_space(2.0);
                if !field.title.trim().is_empty() {
                    ui.small(egui::RichText::new(field.title.as_str()).strong());
                }
                if !field.value.trim().is_empty() {
                    links.extend(markdown.render(ui, &field.value, custom_emoji));
                }
            }
            if !has_body && !attachment.fallback.trim().is_empty() {
                links.extend(markdown.render(ui, &attachment.fallback, custom_emoji));
            }
            let mut footer = attachment.footer.trim().to_owned();
            if let Some(ts) = attachment.ts.filter(|ts| ts.is_finite() && *ts > 0.0) {
                let millis = (ts * 1000.0) as i64;
                if millis > 0 {
                    if !footer.is_empty() {
                        footer.push_str(" · ");
                    }
                    footer.push_str(&display::format_timestamp_local(millis));
                }
            }
            if !footer.is_empty() {
                ui.add_space(2.0);
                ui.small(footer);
            }
        });
    if let Some(color) = color {
        let rect = inner.response.rect;
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height()));
        ui.painter()
            .rect_filled(bar, egui::CornerRadius::same(2), color);
    }
    links
}

fn attachment_heading(ui: &mut egui::Ui, text: &str, link: &str, links: &mut Vec<String>) {
    let label = egui::RichText::new(text).strong();
    if let Some(url) = allowed_link(link) {
        ui.hyperlink_to(label, url);
        links.push(url.to_owned());
    } else {
        ui.label(label);
    }
}

fn attachment_copy_text(post: &Post) -> String {
    let mut parts = Vec::new();
    for attachment in &post.props.attachments {
        let start = parts.len();
        for text in [
            attachment.pretext.as_str(),
            attachment.author_name.as_str(),
            attachment.title.as_str(),
            attachment.text.as_str(),
            attachment.footer.as_str(),
        ] {
            if !text.trim().is_empty() {
                parts.push(text.trim());
            }
        }
        for field in &attachment.fields {
            if !field.title.trim().is_empty() && !field.value.trim().is_empty() {
                parts.push(&field.title);
                parts.push(&field.value);
            } else if !field.title.trim().is_empty() {
                parts.push(&field.title);
            } else if !field.value.trim().is_empty() {
                parts.push(&field.value);
            }
        }
        if parts.len() == start && !attachment.fallback.trim().is_empty() {
            parts.push(attachment.fallback.trim());
        }
    }
    parts.join("\n")
}

fn allowed_link(url: &str) -> Option<&str> {
    let url = url.trim();
    crate::markdown::is_allowed_link(url).then_some(url)
}

fn attachment_color(value: &str) -> Option<egui::Color32> {
    let hex = value.trim().strip_prefix('#')?;
    let channel = |part: &str| u8::from_str_radix(part, 16).ok();
    let (red, green, blue) = match hex.len() {
        6 => (
            channel(hex.get(0..2)?)?,
            channel(hex.get(2..4)?)?,
            channel(hex.get(4..6)?)?,
        ),
        3 => (
            channel(hex.get(0..1)?)? * 17,
            channel(hex.get(1..2)?)? * 17,
            channel(hex.get(2..3)?)? * 17,
        ),
        _ => return None,
    };
    Some(egui::Color32::from_rgb(red, green, blue))
}

pub(super) fn reaction_hash(post: &Post) -> u128 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for reaction in &post.metadata.reactions {
        reaction.user_id.as_str().hash(&mut hasher);
        reaction.emoji_name.hash(&mut hasher);
        reaction.create_at.hash(&mut hasher);
    }
    u128::from(hasher.finish())
}

fn layout_hash(post: &Post) -> u128 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    post.message.hash(&mut hasher);
    post.edit_at.hash(&mut hasher);
    post.reply_count.hash(&mut hasher);
    post.is_pinned.hash(&mut hasher);
    post.username.hash(&mut hasher);
    post.metadata.reactions.len().hash(&mut hasher);
    for reaction in &post.metadata.reactions {
        reaction.user_id.as_str().hash(&mut hasher);
        reaction.emoji_name.hash(&mut hasher);
    }
    post.metadata.files.len().hash(&mut hasher);
    for file in &post.metadata.files {
        file.id.hash(&mut hasher);
        file.name.hash(&mut hasher);
        file.extension.hash(&mut hasher);
        file.size.hash(&mut hasher);
        file.width.hash(&mut hasher);
        file.height.hash(&mut hasher);
    }
    post.props.attachments.len().hash(&mut hasher);
    for attachment in &post.props.attachments {
        attachment.fallback.hash(&mut hasher);
        attachment.pretext.hash(&mut hasher);
        attachment.author_name.hash(&mut hasher);
        attachment.title.hash(&mut hasher);
        attachment.text.hash(&mut hasher);
        attachment.footer.hash(&mut hasher);
        attachment.ts.is_some().hash(&mut hasher);
        attachment.fields.len().hash(&mut hasher);
        for field in &attachment.fields {
            field.title.hash(&mut hasher);
            field.value.hash(&mut hasher);
        }
    }
    u128::from(hasher.finish())
}

fn author_global_rect(response: &egui::Response) -> egui::Rect {
    response
        .ctx
        .layer_transform_to_global(response.layer_id)
        .map(|transform| transform * response.rect)
        .unwrap_or(response.rect)
}
pub(super) struct CardCaches<'a> {
    pub(super) images: &'a mut ImageCache,
    pub(super) markdown: &'a mut MarkdownCache,
    pub(super) emoji_textures: &'a mut EmojiTextures,
    pub(super) custom_emoji: &'a CustomEmojiState,
    pub(super) heights: &'a mut HeightCache,
    pub(super) reactions: &'a mut ReactionCache,
}

pub(super) struct CardContext<'a, 'b> {
    pub(super) current_user_id: Option<&'a str>,
    pub(super) caches: &'b mut CardCaches<'a>,
    pub(super) presence: &'b mut PresenceState,
    pub(super) reactor_names: &'b mut ReactorNamesState,
    pub(super) load_images: bool,
}

pub(super) fn draw_focus_border(ui: &egui::Ui, rect: egui::Rect) {
    let stroke = ui.visuals().selection.stroke;
    ui.painter().rect_stroke(
        rect.expand(1.5),
        egui::CornerRadius::same(11),
        egui::Stroke::new(stroke.width.max(2.0), stroke.color),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn draw_or_cull_card(
    ui: &mut egui::Ui,
    post: &Post,
    can_open_thread: bool,
    own: bool,
    context: &mut CardContext<'_, '_>,
    focused: bool,
    scroll_anchor: bool,
) -> (MessageAction, Option<egui::Rect>) {
    let has_image = post
        .metadata
        .files
        .iter()
        .any(FileAttachment::is_displayable_image);
    let hash = layout_hash(post);
    if !has_image
        && !scroll_anchor
        && let Some(height) = context.caches.heights.get(&post.id, hash)
    {
        let clip = ui.clip_rect().expand(ui.clip_rect().height());
        let top = ui.next_widget_position().y;
        if top > clip.max.y || top + height < clip.min.y {
            #[cfg(test)]
            crate::app::chat::cull_stats::culled_add();
            ui.allocate_space(egui::vec2(ui.available_width(), height));
            return (MessageAction::None, None);
        }
    }
    let rendered = ui.scope(|ui| message_card(ui, post, can_open_thread, own, context));
    #[cfg(test)]
    crate::app::chat::cull_stats::drawn_add();
    if focused {
        draw_focus_border(ui, rendered.response.rect);
    }
    context
        .caches
        .heights
        .insert(post.id.to_string(), hash, rendered.response.rect.height());
    if scroll_anchor {
        rendered
            .response
            .scroll_to_me_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    (rendered.inner, Some(rendered.response.rect))
}

fn image_attachment(
    ui: &mut egui::Ui,
    file: &FileAttachment,
    images: &mut ImageCache,
    load_images: bool,
) -> bool {
    let key = ImageKey::preview(&file.id);
    let available_width = ui.available_width();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let placeholder_size = attachment_size(file, available_width, pixels_per_point);

    let placeholder_rect = egui::Rect::from_min_size(ui.next_widget_position(), placeholder_size);
    let visible = load_images && ui.clip_rect().intersects(placeholder_rect.expand(160.0));
    let mut request = false;
    let mut retry = false;
    let open;
    let slot = if visible {
        images.slot(&key)
    } else {
        images.peek(&key)
    };
    match slot {
        ImageSlot::Ready(texture) => {
            let [width, height] = texture.size();
            let size = fit_attachment_size(
                (width as u32, height as u32),
                available_width,
                pixels_per_point,
            );
            return ui
                .add(
                    egui::Image::new(egui::load::SizedTexture::new(texture.id(), size))
                        .corner_radius(egui::CornerRadius::same(8))
                        .sense(egui::Sense::click()),
                )
                .on_hover_text(file.display_name())
                .clicked();
        }
        ImageSlot::Failed => {
            open = image_placeholder(ui, placeholder_size, "Failed to load image")
                .on_hover_text(file.display_name())
                .clicked();
            retry = open;
        }
        ImageSlot::Loading => {
            open = image_placeholder(ui, placeholder_size, "Loading image…")
                .on_hover_text(file.display_name())
                .clicked();
        }
        ImageSlot::Missing => {
            let (rect, response) = ui.allocate_exact_size(placeholder_size, egui::Sense::click());
            draw_image_placeholder(ui, rect, "Image");
            open = response.on_hover_text(file.display_name()).clicked();
            request = visible;
        }
    }
    if retry {
        images.retry(&key);
        images.request(key);
    } else if request {
        images.request(key);
    }
    open
}

fn attachment_row(ui: &mut egui::Ui, file: &FileAttachment) -> bool {
    let mut download = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            download = ui
                .small_button("Download")
                .on_hover_text("Save the file to the downloads folder")
                .clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new("Attachment:").weak());
                let name = if file.name.trim().is_empty() {
                    "Unnamed"
                } else {
                    file.name.trim()
                };
                let size = display::format_file_size(file.size);
                let text = if size.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name} · {size}")
                };
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(name);
            });
        });
    });
    download
}

fn image_placeholder(ui: &mut egui::Ui, size: egui::Vec2, text: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    draw_image_placeholder(ui, rect, text);
    response
}

fn draw_image_placeholder(ui: &egui::Ui, rect: egui::Rect, text: &str) {
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(8),
        ui.visuals().faint_bg_color,
    );
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(8),
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(12.0),
        ui.visuals().weak_text_color(),
    );
}
