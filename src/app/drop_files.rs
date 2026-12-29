use std::path::PathBuf;

use super::App;
use super::chat;

const DROP_OVERLAY_TEXT: &str = "Drop files to attach to the message";

pub(super) fn drop_target_available(
    signed_in: bool,
    editing: bool,
    modal_open: bool,
    sending: bool,
    has_composer: bool,
) -> bool {
    signed_in && !editing && !modal_open && !sending && has_composer
}

pub(super) fn paste_target_available(
    signed_in: bool,
    editing: bool,
    modal_open: bool,
    sending: bool,
    has_composer: bool,
    composer_focused: bool,
) -> bool {
    composer_focused && drop_target_available(signed_in, editing, modal_open, sending, has_composer)
}

fn take_dropped_paths(ctx: &egui::Context) -> Vec<PathBuf> {
    ctx.input_mut(|input| {
        std::mem::take(&mut input.raw.dropped_files)
            .into_iter()
            .map(|file| file.path().to_path_buf())
            .collect()
    })
}

fn files_hovered(ctx: &egui::Context) -> bool {
    ctx.input(|input| !input.raw.hovered_files.is_empty())
}

fn paint_drop_overlay(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    let style = ctx.global_style();
    let visuals = &style.visuals;
    let accent = visuals.selection.stroke.color;
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("file-drop-overlay"),
    ));
    painter.rect_filled(
        rect,
        egui::CornerRadius::ZERO,
        egui::Color32::from_black_alpha(110),
    );
    painter.rect_stroke(
        rect.shrink(4.0),
        egui::CornerRadius::same(6),
        egui::Stroke::new(2.0, accent),
        egui::StrokeKind::Inside,
    );
    let font = egui::TextStyle::Heading.resolve(&style);
    let text_color = visuals.strong_text_color();
    let galley = painter.layout_no_wrap(DROP_OVERLAY_TEXT.to_owned(), font, text_color);
    let card = egui::Rect::from_center_size(rect.center(), galley.size() + egui::vec2(36.0, 24.0));
    painter.rect_filled(card, egui::CornerRadius::same(10), visuals.window_fill);
    painter.rect_stroke(
        card,
        egui::CornerRadius::same(10),
        egui::Stroke::new(1.5, accent),
        egui::StrokeKind::Inside,
    );
    painter.galley(card.center() - galley.size() / 2.0, galley, text_color);
}

impl App {
    fn can_accept_file_drop(&self) -> bool {
        drop_target_available(
            self.state.api.is_some(),
            self.edit_post.is_some(),
            self.has_modal(),
            self.state.sending(),
            self.current_composer_key().is_some(),
        )
    }

    pub(super) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let paths = take_dropped_paths(ctx);
        if paths.is_empty() || !self.can_accept_file_drop() {
            return;
        }
        let Some(composer_key) = self.current_composer_key() else {
            return;
        };
        let (added, skipped) = chat::attach_paths(&mut self.attachments, &composer_key, &paths);
        if let Some(status) = chat::skipped_attachment_status(added, skipped) {
            self.state.set_status(status);
        }
    }

    pub(crate) fn queue_pasted_files(&mut self, paths: Vec<PathBuf>) {
        self.pasted_files.extend(paths);
    }

    pub(super) fn handle_pasted_files(&mut self, ctx: &egui::Context) {
        let paths = std::mem::take(&mut self.pasted_files);
        if paths.is_empty()
            || !paste_target_available(
                self.state.api.is_some(),
                self.edit_post.is_some(),
                self.has_modal(),
                self.state.sending(),
                self.current_composer_key().is_some(),
                crate::ui::composer_input_has_focus(ctx),
            )
        {
            return;
        }
        let Some(composer_key) = self.current_composer_key() else {
            return;
        };
        let (added, skipped) = chat::attach_paths(&mut self.attachments, &composer_key, &paths);
        if let Some(status) = chat::skipped_attachment_status(added, skipped) {
            self.state.set_status(status);
        }
    }

    pub(super) fn show_file_drop_overlay(&self, ctx: &egui::Context) {
        if self.can_accept_file_drop() && files_hovered(ctx) {
            paint_drop_overlay(ctx);
        }
    }
}

#[cfg(test)]
#[path = "../tests/app/drop_files.rs"]
mod tests;
