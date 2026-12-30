use crate::emoji::{self, EmojiEntry, EmojiTextures};
use crate::images::{ImageCache, ImageKey};
use crate::settings::{MIN_REACTION_PICKER_HEIGHT, MIN_REACTION_PICKER_WIDTH};
use crate::state::{Action, CustomEmojiState};

use super::App;

pub(super) const CELL: f32 = 36.0;
const IMAGE: f32 = 24.0;
const SCREEN_MARGIN: f32 = 32.0;
const RESIZE_ID: &str = "mmzero-emoji-picker-resize";
const POPULAR_EMOJI_ROW: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PickerTab {
    System,
    Custom,
}

#[derive(Clone)]
pub(super) enum PickerChoice {
    System(&'static EmojiEntry),
    Custom(String),
}

impl PickerChoice {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::System(entry) => entry.primary_name(),
            Self::Custom(name) => name,
        }
    }
}

pub(super) fn initial_picker_choices() -> Vec<PickerChoice> {
    emoji::search("")
        .into_iter()
        .map(PickerChoice::System)
        .collect()
}

pub(super) fn picker_choices(
    query: &str,
    tab: PickerTab,
    custom: &CustomEmojiState,
) -> Vec<PickerChoice> {
    let mut results = Vec::new();
    let query = query.trim();
    if query.is_empty() {
        match tab {
            PickerTab::System => {
                results.extend(emoji::search("").into_iter().map(PickerChoice::System));
            }
            PickerTab::Custom => {
                results.extend(custom.names().iter().cloned().map(PickerChoice::Custom));
            }
        }
    } else {
        results.extend(emoji::search(query).into_iter().map(PickerChoice::System));
        if custom.load.loaded {
            results.extend(
                custom
                    .search(query)
                    .into_iter()
                    .map(|name| PickerChoice::Custom(name.to_owned())),
            );
        }
    }
    results
}

pub(super) fn picker_built_key(
    query: &str,
    tab: PickerTab,
    custom: &CustomEmojiState,
) -> (String, PickerTab, usize, u64, bool) {
    (
        query.to_owned(),
        tab,
        custom.len(),
        custom.load.generation,
        custom.load.loaded,
    )
}

pub(super) struct EmojiPicker {
    post_id: String,
    query: String,
    tab: PickerTab,
    results: Vec<PickerChoice>,
    built: (String, PickerTab, usize, u64, bool),
    focus: bool,
    resized: bool,
}

impl EmojiPicker {
    pub(super) fn new(post_id: String) -> Self {
        Self {
            post_id,
            query: String::new(),
            tab: PickerTab::System,
            results: initial_picker_choices(),
            built: (String::new(), PickerTab::System, 0, 0, false),
            focus: true,
            resized: false,
        }
    }

    fn rebuild(&mut self, custom: &CustomEmojiState) {
        self.results = picker_choices(&self.query, self.tab, custom);
    }
}

impl App {
    pub(super) fn open_emoji_picker(&mut self, post_id: String) {
        self.overlays.emoji_picker = Some(EmojiPicker::new(post_id));
        self.overlays.thread_menu = None;
        if !self.state.custom_emoji.load.loaded && !self.state.custom_emoji.load.loading {
            self.load_custom_emoji();
        }
    }

    pub(super) fn show_emoji_picker(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.overlays.emoji_picker.take() else {
            return;
        };
        let mut chosen = None;
        let mut close = false;
        let screen = ctx.content_rect().size();
        let (min_size, max_size) = picker_size_limits(screen);
        let initial_size = clamp_picker_size(
            egui::vec2(
                self.settings.reaction_picker_width,
                self.settings.reaction_picker_height,
            ),
            screen,
        );
        let mut resized = initial_size;
        let modal = {
            let images = &mut self.images;
            let textures = &mut self.emoji_textures;
            let custom = &self.state.custom_emoji;
            let recent = &self.state.recent_emoji;
            egui::Modal::new(egui::Id::unique("emoji-picker")).show(ctx, |ui| {
                egui::Resize::default()
                    .id(egui::Id::unique(RESIZE_ID))
                    .default_size(initial_size)
                    .min_size(min_size)
                    .max_size(max_size)
                    .with_stroke(false)
                    .show(ui, |ui| {
                        resized = ui.max_rect().size();
                        if crate::ui::modal_header(ui, "Add reaction") {
                            close = true;
                        }
                        let search = ui.add(
                            egui::TextEdit::singleline(&mut picker.query)
                                .hint_text("Search emoji")
                                .desired_width(f32::INFINITY),
                        );
                        if picker.focus {
                            search.request_focus();
                            picker.focus = false;
                        }
                        let popular = recent.popular(POPULAR_EMOJI_ROW);
                        if picker.query.trim().is_empty() && !popular.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                for name in popular {
                                    let choice = if let Some(entry) = emoji::find_exact(name) {
                                        Some(PickerChoice::System(entry))
                                    } else if custom.get(name).is_some() {
                                        Some(PickerChoice::Custom(name.to_owned()))
                                    } else {
                                        None
                                    };
                                    let Some(choice) = choice else {
                                        continue;
                                    };
                                    let Some(response) =
                                        emoji_cell(ui, images, textures, custom, &choice)
                                    else {
                                        continue;
                                    };
                                    let label = format!(":{}:", choice.name());
                                    let response = response.on_hover_text(label);
                                    if response.clicked() {
                                        chosen = Some(choice);
                                    }
                                }
                            });
                            ui.add_space(2.0);
                            ui.separator();
                        }
                        if picker.query.trim().is_empty() {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(picker.tab == PickerTab::System, "System")
                                    .clicked()
                                {
                                    picker.tab = PickerTab::System;
                                }
                                let label = if custom.load.loaded {
                                    format!("Custom ({})", custom.len())
                                } else {
                                    "Custom".to_owned()
                                };
                                if ui
                                    .selectable_label(picker.tab == PickerTab::Custom, label)
                                    .clicked()
                                {
                                    picker.tab = PickerTab::Custom;
                                }
                            });
                        }
                        let key = picker_built_key(&picker.query, picker.tab, custom);
                        if picker.built != key {
                            picker.rebuild(custom);
                            picker.built = key;
                        }
                        let enter = !picker.query.trim().is_empty()
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
                        ui.add_space(4.0);
                        if picker.results.is_empty() {
                            let message = match (picker.query.trim().is_empty(), picker.tab) {
                                (true, PickerTab::Custom)
                                    if !custom.load.loaded && custom.load.loading =>
                                {
                                    "Loading custom emoji…"
                                }
                                (true, PickerTab::Custom) if !custom.load.loaded => {
                                    "Custom emoji could not be loaded"
                                }
                                (true, PickerTab::Custom) => "No custom emoji on this server",
                                _ => "No matching emoji",
                            };
                            ui.weak(message);
                        } else if enter && let Some(choice) = picker.results.first() {
                            chosen = Some(choice.clone());
                        } else {
                            let spacing = ui.spacing().item_spacing.x;
                            let columns = (((ui.available_width() + spacing) / (CELL + spacing))
                                .floor() as usize)
                                .max(1);
                            let rows = picker.results.len().div_ceil(columns);
                            let grid_height = ui.available_height();
                            egui::ScrollArea::vertical()
                                .id_salt("emoji-picker-scroll")
                                .max_height(grid_height)
                                .auto_shrink([false, false])
                                .show_rows(ui, CELL, rows, |ui, row_range| {
                                    for row in row_range {
                                        ui.horizontal(|ui| {
                                            for column in 0..columns {
                                                let Some(choice) =
                                                    picker.results.get(row * columns + column)
                                                else {
                                                    break;
                                                };
                                                let Some(response) = emoji_cell(
                                                    ui, images, textures, custom, choice,
                                                ) else {
                                                    ui.allocate_space(egui::vec2(CELL, CELL));
                                                    continue;
                                                };
                                                let label = format!(":{}:", choice.name());
                                                let response = response.on_hover_text(label);
                                                if response.clicked() {
                                                    chosen = Some(choice.clone());
                                                }
                                            }
                                        });
                                    }
                                });
                        }
                    });
            })
        };

        let corner = ctx.read_response(egui::Id::unique(RESIZE_ID).with("__resize_corner"));
        if corner
            .as_ref()
            .is_some_and(|response| response.dragged() || response.drag_stopped())
        {
            picker.resized = true;
        }
        if picker.resized {
            let resized = clamp_picker_size(resized, screen);
            self.settings.reaction_picker_width = resized.x;
            self.settings.reaction_picker_height = resized.y;
        }
        if corner.is_some_and(|response| response.drag_stopped()) {
            self.persist_settings();
        }

        if let Some(choice) = chosen {
            let emoji_name = choice.name().to_owned();
            let own = self.state.has_own_reaction(&picker.post_id, &emoji_name);
            if picker.resized {
                self.persist_settings();
            }
            self.handle_action(Action::ToggleReaction {
                post_id: picker.post_id,
                emoji_name,
                own,
            });
            return;
        }
        if close || modal.should_close() {
            if picker.resized {
                self.persist_settings();
            }
            return;
        }
        self.overlays.emoji_picker = Some(picker);
    }
}

fn picker_size_limits(screen: egui::Vec2) -> (egui::Vec2, egui::Vec2) {
    let min = egui::vec2(
        MIN_REACTION_PICKER_WIDTH.min(screen.x),
        MIN_REACTION_PICKER_HEIGHT.min(screen.y),
    );
    let max = egui::vec2(
        (screen.x - SCREEN_MARGIN).max(min.x),
        (screen.y - SCREEN_MARGIN).max(min.y),
    );
    (min, max)
}

fn clamp_picker_size(size: egui::Vec2, screen: egui::Vec2) -> egui::Vec2 {
    let (min, max) = picker_size_limits(screen);
    size.clamp(min, max)
}

pub(super) fn emoji_cell(
    ui: &mut egui::Ui,
    images: &mut ImageCache,
    textures: &mut EmojiTextures,
    custom: &CustomEmojiState,
    choice: &PickerChoice,
) -> Option<egui::Response> {
    match choice {
        PickerChoice::System(entry) => textures
            .texture(ui.ctx(), entry)
            .map(|texture| image_button(ui, &texture)),
        PickerChoice::Custom(name) => {
            let ready = custom.get(name).and_then(|emoji| {
                images.ready_or_request(&ImageKey::custom_emoji(emoji.id.as_str()))
            });
            Some(match ready {
                Some(texture) => image_button(ui, &texture),
                None => ui.add_sized([CELL, CELL], egui::Button::new("…")),
            })
        }
    }
}

fn image_button(ui: &mut egui::Ui, texture: &egui::TextureHandle) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(CELL, CELL), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(6),
            ui.visuals().widgets.hovered.bg_fill,
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let natural = texture.size_vec2();
    let scale = (IMAGE / natural.x.max(1.0)).min(IMAGE / natural.y.max(1.0));
    let size = egui::vec2((natural.x * scale).max(1.0), (natural.y * scale).max(1.0));
    let image_rect = egui::Rect::from_center_size(rect.center(), size);
    ui.painter().image(
        texture.id(),
        image_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    response
}

#[cfg(test)]
#[path = "../tests/app/reaction_picker.rs"]
mod tests;
