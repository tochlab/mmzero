use eframe::egui;

use crate::emoji::{self, EmojiEntry, EmojiTextures};
use crate::images::{ImageCache, ImageKey};
use crate::state::{Action, CustomEmojiState};

use super::App;

const CELL: f32 = 36.0;
const IMAGE: f32 = 24.0;
const GRID_HEIGHT: f32 = 360.0;
const GRID_MIN_ROWS: f32 = 3.0;
const MODAL_CHROME_HEIGHT: f32 = 200.0;
const POPULAR_EMOJI_ROW: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerTab {
    System,
    Custom,
}

#[derive(Clone)]
enum PickerChoice {
    System(&'static EmojiEntry),
    Custom(String),
}

impl PickerChoice {
    fn name(&self) -> &str {
        match self {
            Self::System(entry) => entry.primary_name(),
            Self::Custom(name) => name,
        }
    }
}

pub(super) struct EmojiPicker {
    post_id: String,
    query: String,
    tab: PickerTab,
    results: Vec<PickerChoice>,
    built: (String, PickerTab, usize, u64, bool),
    focus: bool,
}

impl EmojiPicker {
    pub(super) fn new(post_id: String) -> Self {
        let results = emoji::search("")
            .into_iter()
            .map(PickerChoice::System)
            .collect();
        Self {
            post_id,
            query: String::new(),
            tab: PickerTab::System,
            results,
            built: (String::new(), PickerTab::System, 0, 0, false),
            focus: true,
        }
    }

    fn rebuild(&mut self, custom: &CustomEmojiState) {
        let mut results = Vec::new();
        let query = self.query.trim();
        if query.is_empty() {
            match self.tab {
                PickerTab::System => {
                    results.extend(emoji::search("").into_iter().map(PickerChoice::System));
                }
                PickerTab::Custom => {
                    results.extend(custom.names().iter().cloned().map(PickerChoice::Custom));
                }
            }
        } else {
            results.extend(emoji::search(query).into_iter().map(PickerChoice::System));
            if custom.loaded {
                results.extend(
                    custom
                        .search(query)
                        .into_iter()
                        .map(|name| PickerChoice::Custom(name.to_owned())),
                );
            }
        }
        self.results = results;
    }
}

impl App {
    pub(super) fn open_emoji_picker(&mut self, post_id: String) {
        self.emoji_picker = Some(EmojiPicker::new(post_id));
        self.thread_menu = None;
        if !self.state.custom_emoji.loaded && !self.state.custom_emoji.loading {
            self.load_custom_emoji();
        }
    }

    pub(super) fn show_emoji_picker(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.emoji_picker.take() else {
            return;
        };
        let mut chosen = None;
        let mut close = false;
        let modal = {
            let images = &mut self.images;
            let textures = &mut self.emoji_textures;
            let custom = &self.state.custom_emoji;
            let recent = &self.state.recent_emoji;
            egui::Modal::new(egui::Id::unique("emoji-picker")).show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.set_max_width(400.0);
                ui.horizontal(|ui| {
                    ui.strong("Add reaction");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            close = true;
                        }
                    });
                });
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
                    ui.horizontal(|ui| {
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
                            let Some(response) = emoji_cell(ui, images, textures, custom, &choice)
                            else {
                                continue;
                            };
                            let accessible = format!(":{}:", choice.name());
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    ui.is_enabled(),
                                    accessible.clone(),
                                )
                            });
                            let response = response.on_hover_text(accessible);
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
                        let label = if custom.loaded {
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
                let key = (
                    picker.query.clone(),
                    picker.tab,
                    custom.len(),
                    custom.generation,
                    custom.loaded,
                );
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
                        (true, PickerTab::Custom) if !custom.loaded && custom.loading => {
                            "Loading custom emoji…"
                        }
                        (true, PickerTab::Custom) if !custom.loaded => {
                            "Custom emoji could not be loaded"
                        }
                        (true, PickerTab::Custom) => "No custom emoji on this server",
                        _ => "No matching emoji",
                    };
                    ui.weak(message);
                    return;
                }
                if enter && let Some(choice) = picker.results.first() {
                    chosen = Some(choice.clone());
                    return;
                }
                let spacing = ui.spacing().item_spacing.x;
                let columns =
                    (((ui.available_width() + spacing) / (CELL + spacing)).floor() as usize).max(1);
                let rows = picker.results.len().div_ceil(columns);
                let row_height = CELL + ui.spacing().item_spacing.y;
                let grid_height =
                    picker_grid_height(ui.ctx().content_rect().height(), row_height, rows);
                egui::ScrollArea::vertical()
                    .id_salt("emoji-picker-scroll")
                    .max_height(grid_height)
                    .auto_shrink([false, false])
                    .show_rows(ui, CELL, rows, |ui, row_range| {
                        for row in row_range {
                            ui.horizontal(|ui| {
                                for column in 0..columns {
                                    let Some(choice) = picker.results.get(row * columns + column)
                                    else {
                                        break;
                                    };
                                    let Some(response) =
                                        emoji_cell(ui, images, textures, custom, choice)
                                    else {
                                        ui.allocate_space(egui::vec2(CELL, CELL));
                                        continue;
                                    };
                                    let accessible = format!(":{}:", choice.name());
                                    response.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            ui.is_enabled(),
                                            accessible.clone(),
                                        )
                                    });
                                    let response = response.on_hover_text(accessible);
                                    if response.clicked() {
                                        chosen = Some(choice.clone());
                                    }
                                }
                            });
                        }
                    });
            })
        };

        if let Some(choice) = chosen {
            let emoji_name = choice.name().to_owned();
            let own = self.state.has_own_reaction(&picker.post_id, &emoji_name);
            self.handle_action(Action::ToggleReaction {
                post_id: picker.post_id,
                emoji_name,
                own,
            });
            return;
        }
        if close || modal.should_close() {
            return;
        }
        self.emoji_picker = Some(picker);
    }
}

fn picker_grid_height(screen_height: f32, row_height: f32, rows: usize) -> f32 {
    let min_grid_height = row_height * GRID_MIN_ROWS;
    let content_height = row_height * rows as f32;
    let desired = content_height.clamp(min_grid_height, GRID_HEIGHT);
    let available_height = (screen_height - MODAL_CHROME_HEIGHT).max(min_grid_height);
    desired.min(available_height).max(min_grid_height)
}

fn emoji_cell(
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
mod tests {
    use super::*;
    use crate::mattermost::CustomEmoji;

    fn custom_state(names: &[(&str, &str)]) -> CustomEmojiState {
        let mut state = CustomEmojiState::default();
        let generation = state.begin_load().unwrap();
        state.loaded(
            generation,
            names
                .iter()
                .map(|(id, name)| CustomEmoji {
                    id: (*id).into(),
                    name: (*name).to_owned(),
                })
                .collect(),
        );
        state
    }

    #[test]
    fn the_grid_is_tall_enough_for_three_rows_and_adapts_to_the_screen() {
        let row_height = 44.0;
        let min = row_height * GRID_MIN_ROWS;
        assert_eq!(picker_grid_height(1_000.0, row_height, 100), GRID_HEIGHT);
        assert_eq!(
            picker_grid_height(1_000.0, row_height, 2),
            min,
            "few results still reserve three rows"
        );
        assert_eq!(picker_grid_height(1_000.0, row_height, 3), min);
        assert!(picker_grid_height(500.0, row_height, 100) < GRID_HEIGHT);
        assert!(picker_grid_height(500.0, row_height, 100) >= min);
        assert!(
            picker_grid_height(100.0, row_height, 100) >= min,
            "even a tiny screen must fit the minimum number of rows"
        );
    }

    #[test]
    fn custom_tab_lists_loaded_names() {
        let custom = custom_state(&[("1", "parrot"), ("2", "zebra")]);
        let mut picker = EmojiPicker::new("post".to_owned());
        picker.tab = PickerTab::Custom;
        picker.rebuild(&custom);
        let names = picker
            .results
            .iter()
            .map(PickerChoice::name)
            .collect::<Vec<_>>();
        assert_eq!(names, ["parrot", "zebra"]);
    }

    #[test]
    fn searching_combines_system_and_custom_results() {
        let custom = custom_state(&[("1", "parrot")]);
        let mut picker = EmojiPicker::new("post".to_owned());
        picker.query = "parrot".to_owned();
        picker.rebuild(&custom);
        assert!(
            picker
                .results
                .iter()
                .any(|choice| matches!(choice, PickerChoice::Custom(name) if name == "parrot"))
        );

        picker.query = "smile".to_owned();
        picker.rebuild(&custom);
        assert!(
            picker
                .results
                .iter()
                .any(|choice| matches!(choice, PickerChoice::System(_)))
        );
        assert!(
            !picker
                .results
                .iter()
                .any(|choice| matches!(choice, PickerChoice::Custom(_)))
        );

        picker.query = "no-such-emoji-anywhere".to_owned();
        picker.rebuild(&custom);
        assert!(picker.results.is_empty());
    }
}
