use super::side_panel::{SidePanelConfig, show_side_panel};
use super::*;

impl App {
    pub(in crate::app) fn show_pinned_panel(&mut self, ui: &mut egui::Ui) {
        if !self.state.pinned.open {
            return;
        }
        let Some(channel_id) = self.state.selected_channel.clone() else {
            self.state.reset_pinned();
            return;
        };
        let width = side_panel_width(ui.ctx().content_rect().width());
        let focus_post_id = self.state.posts.focus_post_id.clone();
        let mut jump = None;
        let mut unpin = None;
        let load_images = self.image_viewer.is_none();
        let current_user_id = self.state.current_user_id().map(str::to_owned);
        let outcome = {
            let pinned = &self.state.pinned;
            let custom_emoji = &self.state.custom_emoji;
            let markdown = &mut self.markdown;
            let images = &mut self.images;
            let emoji_textures = &mut self.emoji_textures;
            let heights = &mut self.heights;
            let reactions = &mut self.reactions;
            let mut presence = std::mem::take(&mut self.state.presence);
            let mut reactor_names = std::mem::take(&mut self.state.reactor_names);
            let mut caches = CardCaches {
                images,
                markdown,
                emoji_textures,
                custom_emoji,
                heights,
                reactions,
            };
            let mut card_context = CardContext {
                current_user_id: current_user_id.as_deref(),
                caches: &mut caches,
                presence: &mut presence,
                reactor_names: &mut reactor_names,
                load_images,
            };
            let outcome = show_side_panel(
                ui,
                SidePanelConfig {
                    id: "pinned-messages",
                    width,
                    title: "Pinned messages",
                    loading: pinned.loading,
                    failed: pinned.failed,
                    empty: pinned.posts.is_empty(),
                    loading_text: "Loading pinned messages…",
                    error_text: "Could not load pinned messages",
                    empty_text: "No pinned messages",
                },
                |_| {},
                |ui| {
                    let area = ui.available_rect_before_wrap();
                    let key_scrolled = ui::keyboard_scroll_in(ui, area, area.height());
                    egui::ScrollArea::vertical()
                        .id_salt(("pinned-messages", channel_id.as_str()))
                        .auto_shrink([false, false])
                        .animated(!key_scrolled)
                        .show(ui, |ui| {
                            for post in &pinned.posts {
                                let focused = focus_post_id.as_deref() == Some(post.id.as_str());
                                let own = current_user_id.as_deref() == Some(post.user_id.as_str());
                                let card = ui
                                    .scope(|ui| {
                                        pinned_message_card(ui, post, own, &mut card_context)
                                    })
                                    .response;
                                if focused {
                                    draw_focus_border(ui, card.rect);
                                }
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Unpin").clicked() {
                                                unpin = Some(post.id.to_string());
                                            }
                                            if ui
                                                .small_button("Jump")
                                                .on_hover_text("Jump to this message")
                                                .clicked()
                                            {
                                                jump = Some(post.id.to_string());
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                            }
                        });
                },
            );
            self.state.presence = presence;
            self.state.reactor_names = reactor_names;
            outcome
        };
        if outcome.close {
            self.state.hide_pinned();
            return;
        }
        if outcome.retry {
            self.handle_action(Action::LoadPinned { channel_id });
            return;
        }
        if let Some(post_id) = jump {
            self.handle_action(Action::JumpToPost {
                channel_id,
                post_id,
            });
            return;
        }
        if let Some(post_id) = unpin {
            self.handle_action(Action::SetPostPinned {
                channel_id,
                post_id,
                pinned: false,
            });
        }
    }
}
