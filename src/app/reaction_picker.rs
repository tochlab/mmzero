use eframe::egui;

use crate::emoji::{self, EmojiEntry, EmojiTextures};
use crate::images::{ImageCache, ImageKey};
use crate::settings::{MIN_REACTION_PICKER_HEIGHT, MIN_REACTION_PICKER_WIDTH};
use crate::state::{Action, CustomEmojiState};

use super::App;

const CELL: f32 = 36.0;
const IMAGE: f32 = 24.0;
const SCREEN_MARGIN: f32 = 32.0;
const RESIZE_ID: &str = "mmzero-emoji-picker-resize";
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
    resized: bool,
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
            resized: false,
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
            if custom.load.loaded {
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
                        let key = (
                            picker.query.clone(),
                            picker.tab,
                            custom.len(),
                            custom.load.generation,
                            custom.load.loaded,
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
            self.persist_settings();
            self.handle_action(Action::ToggleReaction {
                post_id: picker.post_id,
                emoji_name,
                own,
            });
            return;
        }
        if close || modal.should_close() {
            self.persist_settings();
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
    use crate::ui::TestContextExt;

    fn run_picker_resize(
        ctx: &egui::Context,
        screen: egui::Vec2,
        size: &mut egui::Vec2,
        events: Vec<egui::Event>,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
            events,
            ..Default::default()
        };
        ctx.run_test_ui(input, |ui| {
            egui::Modal::new(egui::Id::unique("emoji-picker")).show(ui.ctx(), |ui| {
                egui::Resize::default()
                    .id(egui::Id::unique(RESIZE_ID))
                    .default_size(egui::vec2(400.0, 520.0))
                    .min_size(egui::vec2(
                        MIN_REACTION_PICKER_WIDTH,
                        MIN_REACTION_PICKER_HEIGHT,
                    ))
                    .max_size(egui::vec2(868.0, 668.0))
                    .with_stroke(false)
                    .show(ui, |ui| {
                        *size = ui.max_rect().size();
                        ui.allocate_space(ui.available_size());
                    });
            });
        });
    }

    #[test]
    fn dragging_the_picker_corner_changes_its_size() {
        let ctx = egui::Context::default();
        let screen = egui::vec2(900.0, 700.0);
        let mut size = egui::Vec2::ZERO;
        for _ in 0..8 {
            run_picker_resize(&ctx, screen, &mut size, Vec::new());
        }
        assert_eq!(size, egui::vec2(400.0, 520.0));

        let corner = ctx
            .read_response(egui::Id::unique(RESIZE_ID).with("__resize_corner"))
            .expect("the resize corner must be registered")
            .rect
            .center();
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run_picker_resize(
            &ctx,
            screen,
            &mut size,
            vec![egui::Event::PointerMoved(corner)],
        );
        run_picker_resize(&ctx, screen, &mut size, vec![press(corner, true)]);
        let moved = corner + egui::vec2(40.0, 30.0);
        run_picker_resize(
            &ctx,
            screen,
            &mut size,
            vec![egui::Event::PointerMoved(moved)],
        );
        run_picker_resize(&ctx, screen, &mut size, vec![press(moved, false)]);
        assert!(size.x > 400.0 + 20.0, "{size:?}");
        assert!(size.y > 520.0 + 15.0, "{size:?}");
    }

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
    fn the_picker_size_is_clamped_to_the_screen_and_minimums() {
        let screen = egui::vec2(1_200.0, 800.0);
        assert_eq!(
            clamp_picker_size(egui::vec2(100.0, 100.0), screen),
            egui::vec2(MIN_REACTION_PICKER_WIDTH, MIN_REACTION_PICKER_HEIGHT)
        );
        assert_eq!(
            clamp_picker_size(egui::vec2(5_000.0, 5_000.0), screen),
            egui::vec2(1_200.0 - SCREEN_MARGIN, 800.0 - SCREEN_MARGIN)
        );
        assert_eq!(
            clamp_picker_size(egui::vec2(360.0, 420.0), screen),
            egui::vec2(360.0, 420.0)
        );
        let tiny = egui::vec2(200.0, 200.0);
        assert_eq!(clamp_picker_size(egui::vec2(360.0, 420.0), tiny), tiny);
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
