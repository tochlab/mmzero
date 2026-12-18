use std::collections::HashMap;

use crate::images::{
    DecodedImage, ImageKey, ImageSlot, MAX_CLIPBOARD_IMAGE_SIDE, MAX_ORIGINAL_TEXTURE_SIDE,
    avatar_decode_side, decode_image, emoji_decode_side, fit_attachment_size, preview_decode_side,
};
use crate::mattermost::{ApiClient, ApiError, FileAttachment, FileVariant};
use crate::state::Action;

use super::App;
use super::events::{AppEvent, TaskKind};

const ZOOM_STEP: f32 = 1.25;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.0;
const WHEEL_ZOOM_RATE: f32 = 0.004;
const MAX_VIEWER_ORIGINALS: usize = 3;

pub(super) enum OriginalEntry {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

pub(super) struct ImageViewer {
    pub(super) files: Vec<FileAttachment>,
    pub(super) index: usize,
    pub(super) preview: ImageKey,
    pub(super) original: ImageKey,
    pub(super) originals: HashMap<String, OriginalEntry>,
    pub(super) zoom: f32,
    pub(super) pan: egui::Vec2,
    pub(super) image_rect: Option<egui::Rect>,
}

impl ImageViewer {
    fn original_texture(&self, file_id: &str) -> Option<egui::TextureHandle> {
        match self.originals.get(file_id) {
            Some(OriginalEntry::Ready(texture)) => Some(texture.clone()),
            _ => None,
        }
    }
}

impl App {
    pub(super) fn start_queued_image_loads(&mut self) {
        let Some(api) = self.state.api.clone() else {
            self.images.cancel_queued();
            return;
        };
        loop {
            let Ok(permit) = self.image_permits.clone().try_acquire_owned() else {
                break;
            };
            let Some(key) = self.images.pop_queued() else {
                break;
            };
            let task_key = key.clone();
            let max_side = match key.variant {
                FileVariant::Preview => preview_decode_side(self.events.ctx.pixels_per_point()),
                FileVariant::Original => MAX_ORIGINAL_TEXTURE_SIDE,
                FileVariant::UserAvatar => avatar_decode_side(self.events.ctx.pixels_per_point()),
                FileVariant::CustomEmoji => emoji_decode_side(self.events.ctx.pixels_per_point()),
            };
            let api = api.clone();
            let events = self.sender();

            let permit = ImagePermit::new(permit, self.events.ctx.clone());
            let handle = self.runtime.spawn(async move {
                let result = load_image(&api, &task_key, permit, max_side).await;
                events.send_app(AppEvent::ImageLoaded {
                    key: task_key,
                    result,
                });
            });
            self.images.loading_started(key, handle.abort_handle());
        }
    }

    pub(super) fn complete_image(&mut self, key: ImageKey, result: Result<DecodedImage, ApiError>) {
        self.images.load_finished(&key);
        match result {
            Ok(decoded) => {
                if key.variant == FileVariant::Original {
                    let belongs = self.image_viewer.as_ref().is_some_and(|viewer| {
                        viewer.files.iter().any(|file| file.id == key.file_id)
                    });
                    if belongs {
                        let texture = self.events.ctx.load_texture(
                            format!("image-original:{}", key.file_id),
                            decoded.into_color_image(),
                            egui::TextureOptions::LINEAR,
                        );
                        if let Some(viewer) = self.image_viewer.as_mut() {
                            viewer
                                .originals
                                .insert(key.file_id.clone(), OriginalEntry::Ready(texture));
                            let current_id = viewer
                                .files
                                .get(viewer.index)
                                .map(|file| file.id.as_str())
                                .unwrap_or("");
                            let ready_count = viewer
                                .originals
                                .values()
                                .filter(|entry| matches!(entry, OriginalEntry::Ready(_)))
                                .count();
                            if ready_count > MAX_VIEWER_ORIGINALS {
                                let evict = viewer
                                    .originals
                                    .iter()
                                    .find(|(id, entry)| {
                                        matches!(entry, OriginalEntry::Ready(_))
                                            && id.as_str() != key.file_id
                                            && id.as_str() != current_id
                                    })
                                    .map(|(id, _)| id.clone());
                                if let Some(evict) = evict {
                                    viewer.originals.remove(&evict);
                                }
                            }
                        }
                    }
                    self.images.forget(&key);
                    return;
                }
                let texture = self.events.ctx.load_texture(
                    key.texture_name(),
                    decoded.into_color_image(),
                    egui::TextureOptions::LINEAR,
                );
                let custom_emoji = key.variant == FileVariant::CustomEmoji;
                self.images.insert(key, texture);
                if custom_emoji {
                    self.heights.clear();
                }
            }
            Err(error) => {
                let unauthorized = error.is_unauthorized();
                if key.variant == FileVariant::Original {
                    self.images.forget(&key);
                    if let Some(viewer) = self.image_viewer.as_mut()
                        && viewer.files.iter().any(|file| file.id == key.file_id)
                    {
                        viewer
                            .originals
                            .insert(key.file_id.clone(), OriginalEntry::Failed);
                    }
                } else if error.is_not_found() {
                    self.images.fail_permanently(key);
                } else {
                    self.images.fail(key);
                }
                if unauthorized {
                    self.handle_action(Action::ExpireSession);
                }
            }
        }
    }

    pub(super) fn start_copy_image(&mut self, file: FileAttachment) {
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let events = self.sender();
        let file_name = file.display_name().to_owned();
        let file_id = file.id.clone();
        self.state.set_status(format!("Copying {file_name}…"));
        self.spawn_tracked_task(TaskKind::CopyImage, async move {
            let result = load_clipboard_image(&api, &file_id).await;
            events.send_app(AppEvent::ImageCopied { file_name, result });
        });
    }

    pub(super) fn complete_image_copy(
        &mut self,
        file_name: String,
        result: Result<DecodedImage, ApiError>,
    ) {
        match result {
            Ok(decoded) => {
                self.events.ctx.copy_image(decoded.into_color_image());
                self.state
                    .set_status(format!("Copied \"{file_name}\" to clipboard"));
            }
            Err(error) if error.is_unauthorized() => {
                self.handle_action(Action::ExpireSession);
            }
            Err(error) => self
                .state
                .set_error_status(format!("Failed to copy \"{file_name}\": {error}")),
        }
    }

    pub(super) fn open_image_viewer(&mut self, files: Vec<FileAttachment>, index: usize) {
        self.close_image_viewer();
        if files.is_empty() {
            return;
        }
        let index = index.min(files.len() - 1);

        self.images.cancel_queued();

        self.events
            .ctx
            .memory_mut(|memory| memory.stop_text_input());
        let preview = ImageKey::preview(&files[index].id);
        let original = ImageKey::original(&files[index].id);
        let mut originals = HashMap::new();
        originals.insert(files[index].id.clone(), OriginalEntry::Loading);
        self.images.retry(&preview);
        self.images.request(preview.clone());
        self.images.retry(&original);
        self.images.request(original.clone());
        self.image_viewer = Some(ImageViewer {
            files,
            index,
            preview,
            original,
            originals,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            image_rect: None,
        });
    }

    pub(super) fn navigate_image_viewer(&mut self, direction: i64) {
        let images = &mut self.images;
        let Some(viewer) = self.image_viewer.as_mut() else {
            return;
        };
        let Some(next) = wrapped_index(viewer.index, viewer.files.len(), direction) else {
            return;
        };
        if next == viewer.index {
            return;
        }
        viewer.index = next;
        viewer.zoom = 1.0;
        viewer.pan = egui::Vec2::ZERO;
        viewer.image_rect = None;
        viewer.preview = ImageKey::preview(&viewer.files[next].id);
        viewer.original = ImageKey::original(&viewer.files[next].id);
        images.retry(&viewer.preview);
        images.request(viewer.preview.clone());
        if !original_is_loaded_or_loading(viewer.originals.get(&viewer.files[next].id)) {
            viewer
                .originals
                .insert(viewer.files[next].id.clone(), OriginalEntry::Loading);
            images.retry(&viewer.original);
            images.request(viewer.original.clone());
        }
        self.events.ctx.request_repaint();
    }

    pub(super) fn close_image_viewer(&mut self) {
        if let Some(viewer) = self.image_viewer.take() {
            for file in &viewer.files {
                self.images.forget(&ImageKey::original(&file.id));
            }
            if let Some(edit) = self.edit_post.as_mut() {
                edit.request_focus();
            } else {
                self.focus_composer = true;
            }
            self.events.ctx.request_repaint();
        }
    }

    pub(super) fn show_image_viewer(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let mut close = false;
        let mut download = None;
        let mut copy = None;
        let mut navigate = 0i64;
        {
            let images = &mut self.images;
            let Some(viewer) = self.image_viewer.as_mut() else {
                return;
            };

            let total = viewer.files.len();
            let current = viewer.index;
            let current_id = viewer.files[current].id.clone();

            ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Plus)
                    || input.consume_key(egui::Modifiers::NONE, egui::Key::Equals)
                    || input.consume_key(egui::Modifiers::SHIFT, egui::Key::Equals)
                {
                    let (zoom, pan) = zoom_about_center(viewer.zoom, viewer.pan, ZOOM_STEP);
                    viewer.zoom = zoom;
                    viewer.pan = pan;
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Minus) {
                    let (zoom, pan) = zoom_about_center(viewer.zoom, viewer.pan, 1.0 / ZOOM_STEP);
                    viewer.zoom = zoom;
                    viewer.pan = pan;
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Num0) {
                    viewer.zoom = 1.0;
                    viewer.pan = egui::Vec2::ZERO;
                }
            });

            let original_needs_retry =
                matches!(
                    viewer.originals.get(&current_id),
                    Some(OriginalEntry::Loading)
                ) && matches!(images.peek(&viewer.original), ImageSlot::Missing);
            if original_needs_retry {
                images.request(viewer.original.clone());
            }
            if matches!(images.peek(&viewer.preview), ImageSlot::Missing) {
                images.request(viewer.preview.clone());
            }

            let (preview_texture, placeholder) = match images.slot(&viewer.preview) {
                ImageSlot::Ready(texture) => (Some(texture), None),
                ImageSlot::Failed => (None, Some("Failed to load preview")),
                ImageSlot::Loading | ImageSlot::Missing => (None, Some("Loading image…")),
            };
            let texture = viewer
                .original_texture(&current_id)
                .or_else(|| preview_texture.cloned());

            let available = screen.size() - egui::vec2(160.0, 260.0);
            let available = egui::vec2(available.x.max(160.0), available.y.max(120.0));

            let response = egui::Modal::new(egui::Id::unique("image-viewer"))
                .backdrop_color(egui::Color32::from_black_alpha(200))
                .show(&ctx, |ui| {
                    ui.set_max_width((screen.width() - 80.0).max(200.0));
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Close").clicked() {
                                close = true;
                            }
                            if ui
                                .button("Download")
                                .on_hover_text("Save the original to the downloads folder")
                                .clicked()
                            {
                                download = Some(viewer.files[current].clone());
                            }
                            if ui
                                .button("Copy")
                                .on_hover_text("Copy the original image to the clipboard")
                                .clicked()
                            {
                                copy = Some(viewer.files[current].clone());
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let name = viewer.files[current].display_name();
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(name).heading())
                                            .truncate(),
                                    )
                                    .on_hover_text(name);
                                },
                            );
                        });
                    });
                    if texture.is_some()
                        && viewer
                            .image_rect
                            .is_some_and(|rect| ui.rect_contains_pointer(rect))
                    {
                        let delta = ui.input(|input| input.smooth_scroll_delta().y);
                        if delta != 0.0 {
                            let (zoom, pan) = zoom_about_center(
                                viewer.zoom,
                                viewer.pan,
                                (delta * WHEEL_ZOOM_RATE).exp(),
                            );
                            viewer.zoom = zoom;
                            viewer.pan = pan;
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(viewer.zoom > MIN_ZOOM, egui::Button::new("−"))
                            .on_hover_text("Zoom out")
                            .clicked()
                        {
                            let (zoom, pan) =
                                zoom_about_center(viewer.zoom, viewer.pan, 1.0 / ZOOM_STEP);
                            viewer.zoom = zoom;
                            viewer.pan = pan;
                        }
                        ui.add_sized(
                            [52.0, ui.spacing().interact_size.y],
                            egui::Label::new(
                                egui::RichText::new(format!("{:.0}%", viewer.zoom * 100.0))
                                    .strong(),
                            ),
                        )
                        .on_hover_text("Zoom relative to the fitted size");
                        if ui
                            .add_enabled(viewer.zoom < MAX_ZOOM, egui::Button::new("+"))
                            .on_hover_text("Zoom in")
                            .clicked()
                        {
                            let (zoom, pan) = zoom_about_center(viewer.zoom, viewer.pan, ZOOM_STEP);
                            viewer.zoom = zoom;
                            viewer.pan = pan;
                        }
                        if ui
                            .add_enabled(
                                (viewer.zoom - 1.0).abs() > f32::EPSILON,
                                egui::Button::new("Fit"),
                            )
                            .on_hover_text("Fit the image to the window")
                            .clicked()
                        {
                            viewer.zoom = 1.0;
                            viewer.pan = egui::Vec2::ZERO;
                        }
                    });
                    ui.add_space(4.0);
                    if total > 1 {
                        ui.vertical_centered(|ui| {
                            ui.label(format!("{} / {}", current + 1, total));
                        });
                    }
                    if let Some(texture) = texture.as_ref() {
                        let natural = texture.size_vec2() / ctx.pixels_per_point().max(1.0);
                        let layout = image_layout(natural, available, viewer.zoom, viewer.pan);
                        viewer.pan = layout.pan;

                        let content_width = ui.min_rect().width().max(layout.viewport.x);
                        let side = ((content_width - layout.viewport.x) * 0.5).max(0.0);
                        let (rect, response) = ui
                            .horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.add_space(side);
                                ui.allocate_exact_size(
                                    layout.viewport,
                                    egui::Sense::click_and_drag(),
                                )
                            })
                            .inner;
                        if response.double_clicked() {
                            if (viewer.zoom - 1.0).abs() > 0.01 {
                                viewer.zoom = 1.0;
                                viewer.pan = egui::Vec2::ZERO;
                            } else {
                                viewer.zoom = 2.0;
                                viewer.pan = egui::Vec2::ZERO;
                            }
                        }
                        let drag = response.drag_delta();
                        if drag != egui::Vec2::ZERO {
                            viewer.pan = clamp_pan(viewer.pan + drag, layout.size, layout.viewport);
                        }
                        if response.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                        response.on_hover_cursor(egui::CursorIcon::Grab);
                        viewer.image_rect = Some(rect);

                        let image_rect = egui::Rect::from_min_size(
                            rect.min + layout.offset(viewer.pan),
                            layout.size,
                        );
                        let clip = ui.clip_rect();
                        ui.set_clip_rect(clip.intersect(rect));
                        egui::Image::new(egui::load::SizedTexture::new(texture.id(), layout.size))
                            .corner_radius(egui::CornerRadius::same(6))
                            .paint_at(ui, image_rect);
                        ui.set_clip_rect(clip);
                        if total > 1 {
                            navigate = image_nav_buttons(ui, screen);
                        }
                    } else if let Some(placeholder) = placeholder {
                        ui.add_space(24.0);
                        ui.weak(placeholder);
                        if total > 1 {
                            navigate = image_nav_buttons(ui, screen);
                        }
                    }
                });
            if response.backdrop_response.clicked() {
                close = true;
            }
        }
        if close {
            self.close_image_viewer();
        } else if navigate != 0 {
            self.navigate_image_viewer(navigate);
        }
        if let Some(file) = download {
            self.start_download(file);
        }
        if let Some(file) = copy {
            self.start_copy_image(file);
        }
    }
}

fn image_nav_buttons(ui: &mut egui::Ui, window: egui::Rect) -> i64 {
    let (left, right) = image_nav_positions(window);
    let mut direction = 0;
    if ui
        .put(left, egui::Button::new(egui::RichText::new("‹").size(24.0)))
        .on_hover_text("Previous image")
        .clicked()
    {
        direction = -1;
    }
    if ui
        .put(
            right,
            egui::Button::new(egui::RichText::new("›").size(24.0)),
        )
        .on_hover_text("Next image")
        .clicked()
    {
        direction = 1;
    }
    direction
}

fn image_nav_positions(window: egui::Rect) -> (egui::Rect, egui::Rect) {
    let size = egui::vec2(34.0, 52.0);
    let margin = 16.0;
    let center_y = window.center().y;
    (
        egui::Rect::from_center_size(
            egui::pos2(window.left() + margin + size.x * 0.5, center_y),
            size,
        ),
        egui::Rect::from_center_size(
            egui::pos2(window.right() - margin - size.x * 0.5, center_y),
            size,
        ),
    )
}

fn original_is_loaded_or_loading(entry: Option<&OriginalEntry>) -> bool {
    matches!(
        entry,
        Some(OriginalEntry::Loading | OriginalEntry::Ready(_))
    )
}

fn wrapped_index(index: usize, count: usize, direction: i64) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some((index as i64 + direction).rem_euclid(count as i64) as usize)
}

fn fit_scale(natural: egui::Vec2, available: egui::Vec2) -> f32 {
    (available.x / natural.x)
        .min(available.y / natural.y)
        .min(3.0)
}

struct ImageLayout {
    size: egui::Vec2,
    viewport: egui::Vec2,
    pan: egui::Vec2,
}

impl ImageLayout {
    fn offset(&self, pan: egui::Vec2) -> egui::Vec2 {
        (self.viewport - self.size) * 0.5 + pan
    }
}

fn image_layout(
    natural: egui::Vec2,
    available: egui::Vec2,
    zoom: f32,
    pan: egui::Vec2,
) -> ImageLayout {
    let size = natural * (fit_scale(natural, available) * zoom);
    let viewport = egui::vec2(size.x.min(available.x), size.y.min(available.y));
    ImageLayout {
        size,
        viewport,
        pan: clamp_pan(pan, size, viewport),
    }
}

fn clamp_pan(pan: egui::Vec2, size: egui::Vec2, viewport: egui::Vec2) -> egui::Vec2 {
    let slack = ((size - viewport) * 0.5).max(egui::Vec2::ZERO);
    pan.clamp(-slack, slack)
}

fn zoom_about_center(zoom: f32, pan: egui::Vec2, factor: f32) -> (f32, egui::Vec2) {
    let next = (zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    (next, pan * (next / zoom))
}

async fn load_clipboard_image(api: &ApiClient, file_id: &str) -> Result<DecodedImage, ApiError> {
    let bytes = api.file_bytes(file_id, FileVariant::Original).await?;

    tokio::task::spawn_blocking(move || decode_image(&bytes, MAX_CLIPBOARD_IMAGE_SIDE))
        .await
        .map_err(|error| ApiError::Decode(format!("image decoding task failed: {error}")))?
}

async fn load_image(
    api: &ApiClient,
    key: &ImageKey,
    permit: ImagePermit,
    max_side: u32,
) -> Result<DecodedImage, ApiError> {
    let bytes = match key.variant {
        FileVariant::Preview => match api.file_bytes(&key.file_id, FileVariant::Preview).await {
            Ok(bytes) => bytes,

            Err(error) if error.is_preview_unavailable() => {
                api.file_bytes(&key.file_id, FileVariant::Original).await?
            }
            Err(error) => return Err(error),
        },
        FileVariant::Original => api.file_bytes(&key.file_id, FileVariant::Original).await?,
        FileVariant::UserAvatar => match api.user_avatar_bytes(&key.file_id).await? {
            Some(bytes) => bytes,
            None => {
                return Err(ApiError::Server {
                    status: reqwest::StatusCode::NOT_FOUND,
                    message: "no custom profile image".to_owned(),
                });
            }
        },
        FileVariant::CustomEmoji => {
            api.file_bytes(&key.file_id, FileVariant::CustomEmoji)
                .await?
        }
    };

    tokio::task::spawn_blocking(move || {
        let result = decode_image(&bytes, max_side);

        drop(permit);
        result
    })
    .await
    .map_err(|error| ApiError::Decode(format!("image decoding task failed: {error}")))?
}

struct ImagePermit {
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
    ctx: egui::Context,
}

impl ImagePermit {
    fn new(permit: tokio::sync::OwnedSemaphorePermit, ctx: egui::Context) -> Self {
        Self {
            permit: Some(permit),
            ctx,
        }
    }
}

impl Drop for ImagePermit {
    fn drop(&mut self) {
        drop(self.permit.take());
        self.ctx.request_repaint();
    }
}

pub(super) fn attachment_size(
    file: &FileAttachment,
    available_width: f32,
    pixels_per_point: f32,
) -> egui::Vec2 {
    fit_attachment_size(
        (file.width.max(0) as u32, file.height.max(0) as u32),
        available_width,
        pixels_per_point,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_size(actual: egui::Vec2, expected: egui::Vec2) {
        assert!(
            (actual.x - expected.x).abs() < 0.01 && (actual.y - expected.y).abs() < 0.01,
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn attachment_size_uses_file_metadata() {
        let file = FileAttachment {
            width: 800,
            height: 400,
            ..FileAttachment::default()
        };
        assert_size(
            attachment_size(&file, 1000.0, 1.0),
            egui::vec2(480.0, 240.0),
        );
    }

    #[test]
    fn attachment_size_handles_missing_metadata() {
        let file = FileAttachment::default();
        assert_size(
            attachment_size(&file, 1000.0, 1.0),
            egui::vec2(240.0, 160.0),
        );
    }

    #[test]
    fn zoom_keeps_the_image_centered_in_the_viewport() {
        let natural = egui::vec2(1000.0, 500.0);
        let available = egui::vec2(400.0, 400.0);
        let layout = image_layout(natural, available, 2.0, egui::Vec2::ZERO);
        assert_size(layout.size, egui::vec2(800.0, 400.0));
        assert_size(layout.viewport, egui::vec2(400.0, 400.0));
        assert_size(layout.offset(layout.pan), egui::vec2(-200.0, 0.0));
        assert_size(
            layout.offset(layout.pan) + layout.size * 0.5,
            layout.viewport * 0.5,
        );
    }

    #[test]
    fn images_that_fit_are_centered_without_pan() {
        let natural = egui::vec2(100.0, 60.0);
        let available = egui::vec2(400.0, 400.0);
        let layout = image_layout(natural, available, 1.0, egui::vec2(30.0, 40.0));
        assert_size(layout.viewport, layout.size);
        assert_size(layout.pan, egui::Vec2::ZERO);
        assert_size(layout.offset(layout.pan), egui::Vec2::ZERO);
    }

    #[test]
    fn pan_is_clamped_to_the_image_edges() {
        let size = egui::vec2(800.0, 600.0);
        let viewport = egui::vec2(400.0, 400.0);
        assert_size(
            clamp_pan(egui::vec2(1000.0, -1000.0), size, viewport),
            egui::vec2(200.0, -100.0),
        );
        assert_size(
            clamp_pan(egui::vec2(0.0, 0.0), egui::vec2(300.0, 200.0), viewport),
            egui::Vec2::ZERO,
        );
    }

    #[test]
    fn zoom_about_center_scales_the_pan_and_respects_limits() {
        let (zoom, pan) = zoom_about_center(1.0, egui::vec2(20.0, -10.0), 2.0);
        assert!((zoom - 2.0).abs() < 0.001);
        assert_size(pan, egui::vec2(40.0, -20.0));
        assert_eq!(
            zoom_about_center(MAX_ZOOM, egui::Vec2::ZERO, 10.0).0,
            MAX_ZOOM
        );
        assert_eq!(
            zoom_about_center(MIN_ZOOM, egui::Vec2::ZERO, 0.1).0,
            MIN_ZOOM
        );
    }

    #[test]
    fn zoomed_size_is_relative_to_the_fitted_size() {
        let natural = egui::vec2(1000.0, 500.0);
        let available = egui::vec2(400.0, 400.0);
        let fit = fit_scale(natural, available);
        assert!((fit - 0.4).abs() < 0.001);
        assert_size(natural * (fit * 1.0), egui::vec2(400.0, 200.0));
        assert_size(natural * (fit * 2.0), egui::vec2(800.0, 400.0));
    }

    #[test]
    fn fit_scale_does_not_upscale_past_three_times() {
        let natural = egui::vec2(10.0, 10.0);
        let scale = fit_scale(natural, egui::vec2(400.0, 400.0));
        assert!((scale - 3.0).abs() < 0.001);
    }

    #[test]
    fn loaded_and_loading_originals_are_not_requested_again() {
        assert!(!original_is_loaded_or_loading(None));
        assert!(original_is_loaded_or_loading(Some(&OriginalEntry::Loading)));
        assert!(!original_is_loaded_or_loading(Some(&OriginalEntry::Failed)));
    }

    #[test]
    fn navigation_buttons_are_anchored_to_the_window_edges() {
        let window = egui::Rect::from_min_size(egui::pos2(30.0, 20.0), egui::vec2(900.0, 600.0));
        let (left, right) = image_nav_positions(window);
        assert!((left.min.x - (window.left() + 16.0)).abs() < 0.01);
        assert!((right.max.x - (window.right() - 16.0)).abs() < 0.01);
        assert!((left.center().y - window.center().y).abs() < 0.01);
        assert!((right.center().y - window.center().y).abs() < 0.01);
        assert_eq!(left.size(), egui::vec2(34.0, 52.0));
        assert_eq!(right.size(), egui::vec2(34.0, 52.0));
    }

    #[test]
    fn the_carousel_wraps_at_both_ends() {
        assert_eq!(wrapped_index(0, 5, -1), Some(4));
        assert_eq!(wrapped_index(4, 5, 1), Some(0));
        assert_eq!(wrapped_index(2, 5, 1), Some(3));
        assert_eq!(wrapped_index(2, 5, -1), Some(1));
    }

    #[test]
    fn a_gallery_without_images_has_no_target() {
        assert_eq!(wrapped_index(0, 0, 1), None);
        assert_eq!(wrapped_index(3, 1, 1), Some(0));
    }

    #[test]
    fn releasing_an_image_permit_wakes_the_ui() {
        let ctx = egui::Context::default();
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let permit = permits.clone().try_acquire_owned().unwrap();
        let requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = requests.clone();
        ctx.set_repaint_observer(move |_| {
            observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let before = requests.load(std::sync::atomic::Ordering::Relaxed);
        drop(ImagePermit::new(permit, ctx.clone()));
        assert!(requests.load(std::sync::atomic::Ordering::Relaxed) > before);
        assert!(permits.try_acquire_owned().is_ok());
    }
}
