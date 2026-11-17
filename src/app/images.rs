//! Image loading and the full-screen image viewer.
//!
//! Downloads run on the Tokio runtime under a small dedicated semaphore so a
//! channel full of photos cannot occupy every HTTP slot or decode slot. The UI
//! only ever receives decoded RGBA data and uploads a texture on its own
//! thread.

use eframe::egui;

use crate::images::{
    DecodedImage, ImageKey, ImageSlot, MAX_ORIGINAL_TEXTURE_SIDE, decode_image,
    fit_attachment_size, preview_decode_side,
};
use crate::mattermost::{ApiClient, ApiError, FileAttachment, FileVariant};
use crate::state::{Action, SESSION_EXPIRED_MESSAGE, UiEvent};

use super::App;

/// State of the original file shown in the overlay. The preview is visible
/// immediately; the original is requested in the background.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OriginalState {
    Loading,
    Ready,
    Failed,
}

pub(super) struct ImageViewer {
    pub(super) file: FileAttachment,
    pub(super) preview: ImageKey,
    pub(super) original: ImageKey,
    pub(super) original_texture: Option<egui::TextureHandle>,
    pub(super) original_state: OriginalState,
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
            };
            let api = api.clone();
            let events = self.sender();
            // Build the permit guard before spawning so even a task canceled
            // before its first poll still wakes the UI when it releases the
            // permit.
            let permit = ImagePermit::new(permit, self.events.ctx.clone());
            let handle = self.runtime.spawn(async move {
                let result = load_image(&api, &task_key, permit, max_side).await;
                events.send(UiEvent::ImageLoaded {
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
                    let viewing = self
                        .image_viewer
                        .as_ref()
                        .is_some_and(|viewer| viewer.original == key);
                    if viewing {
                        let texture = self.events.ctx.load_texture(
                            format!("image-original:{}", key.file_id),
                            decoded.into_color_image(),
                            egui::TextureOptions::LINEAR,
                        );
                        if let Some(viewer) = self.image_viewer.as_mut() {
                            viewer.original_texture = Some(texture);
                            viewer.original_state = OriginalState::Ready;
                        }
                    }
                    self.images.forget(&key);
                    return;
                }
                let texture = self.events.ctx.load_texture(
                    format!("image-preview:{}", key.file_id),
                    decoded.into_color_image(),
                    egui::TextureOptions::LINEAR,
                );
                self.images.insert(key, texture);
            }
            Err(error) => {
                let unauthorized = error.is_unauthorized();
                if key.variant == FileVariant::Original {
                    self.images.forget(&key);
                    if let Some(viewer) = self
                        .image_viewer
                        .as_mut()
                        .filter(|viewer| viewer.original == key)
                    {
                        viewer.original_state = OriginalState::Failed;
                        viewer.original_texture = None;
                    }
                } else {
                    self.images.fail(key);
                }
                if unauthorized {
                    self.state.reset_session();
                    self.state.set_error_status(SESSION_EXPIRED_MESSAGE);
                    self.handle_action(Action::ExpireSession);
                }
            }
        }
    }

    pub(super) fn open_image_viewer(&mut self, file: FileAttachment) {
        self.close_image_viewer();
        // The modal covers the conversation. Queued card previews are no
        // longer visible, and leaving them ahead of the original in the queue
        // only delays what the user is actually waiting for.
        self.images.cancel_queued();
        // Do not let typing continue in the composer hidden behind the modal.
        self.events
            .ctx
            .memory_mut(|memory| memory.stop_text_input());
        let preview = ImageKey::preview(&file.id);
        if matches!(
            self.images.slot(&preview),
            ImageSlot::Missing | ImageSlot::Failed
        ) {
            self.images.retry(&preview);
            self.images.request(preview.clone());
        }
        let original = ImageKey::original(&file.id);
        self.images.retry(&original);
        self.images.request(original.clone());
        self.image_viewer = Some(ImageViewer {
            file,
            preview,
            original,
            original_texture: None,
            original_state: OriginalState::Loading,
        });
    }

    pub(super) fn close_image_viewer(&mut self) {
        if let Some(viewer) = self.image_viewer.take() {
            self.images.forget(&viewer.original);
        }
    }

    pub(super) fn show_image_viewer(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let mut close = false;
        let mut download = None;
        {
            let images = &mut self.images;
            let Some(viewer) = self.image_viewer.as_mut() else {
                return;
            };

            // Channel and thread switches discard queued work. The overlay
            // owns its requests, so put them back if that happened while it
            // is open; otherwise it would wait forever for an image nobody is
            // loading anymore.
            if viewer.original_state == OriginalState::Loading {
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
            let texture = viewer.original_texture.as_ref().or(preview_texture);
            let original_status = match (viewer.original_texture.is_some(), viewer.original_state) {
                (true, _) | (false, OriginalState::Ready) => None,
                (false, OriginalState::Loading) => Some("Loading original…"),
                (false, OriginalState::Failed) => Some("Original unavailable; showing preview"),
            };
            // Fit the image to the screen once, before the modal lays out its
            // contents. The width is needed both for the image widget and for
            // centering it inside the dialog.
            let image = texture.map(|texture| {
                let natural = texture.size_vec2() / ctx.pixels_per_point().max(1.0);
                // Leave room for the modal frame, the header and the status
                // line; the image must never force the modal outside the
                // window.
                let available = screen.size() - egui::vec2(160.0, 220.0);
                let available = egui::vec2(available.x.max(160.0), available.y.max(120.0));
                let scale = (available.x / natural.x)
                    .min(available.y / natural.y)
                    .min(3.0);
                (texture.id(), natural * scale)
            });

            let response = egui::Modal::new(egui::Id::unique("image-viewer"))
                .backdrop_color(egui::Color32::from_black_alpha(200))
                .show(&ctx, |ui| {
                    // A modal Area is not width-constrained by default. Without
                    // this bound a long filename would widen the dialog past the
                    // screen and push the close button out of reach.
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
                                download = Some(viewer.file.clone());
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(viewer.file.display_name())
                                                .heading(),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(viewer.file.display_name());
                                },
                            );
                        });
                    });
                    if let Some((texture_id, size)) = image {
                        center_image(ui, texture_id, size);
                    } else if let Some(placeholder) = placeholder {
                        ui.add_space(24.0);
                        ui.weak(placeholder);
                    }
                    if let Some(status) = original_status {
                        ui.weak(status);
                    }
                });
            if response.backdrop_response.clicked() {
                close = true;
            }
        }
        if close {
            self.close_image_viewer();
        }
        if let Some(file) = download {
            self.start_download(file);
        }
    }
}

/// Draws the image centered relative to the widest part of the dialog
/// (usually the header). Equal spacers on both sides keep the modal itself
/// symmetric.
fn center_image(
    ui: &mut egui::Ui,
    texture_id: egui::TextureId,
    size: egui::Vec2,
) -> egui::Response {
    let content_width = ui.min_rect().width().max(size.x);
    let side = ((content_width - size.x) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(side);
        let response = ui.add(
            egui::Image::new(egui::load::SizedTexture::new(texture_id, size))
                .corner_radius(egui::CornerRadius::same(6)),
        );
        ui.add_space(side);
        response
    })
    .inner
}

async fn load_image(
    api: &ApiClient,
    key: &ImageKey,
    permit: ImagePermit,
    max_side: u32,
) -> Result<DecodedImage, ApiError> {
    // The permit is released by a guard that also wakes the UI. An aborted
    // task can drop its future on a runtime worker after the current frame has
    // finished, so without the repaint queued images would wait for unrelated
    // input before starting.
    let bytes = match key.variant {
        FileVariant::Preview => {
            match api.file_bytes(&key.file_id, FileVariant::Preview).await {
                Ok(bytes) => bytes,
                // Some files (SVG, very old uploads) have no generated preview.
                // The original may still be a decodable raster image.
                Err(error) if error.is_preview_unavailable() => {
                    api.file_bytes(&key.file_id, FileVariant::Original).await?
                }
                Err(error) => return Err(error),
            }
        }
        FileVariant::Original => api.file_bytes(&key.file_id, FileVariant::Original).await?,
    };
    // Aborting the async wrapper cannot stop `spawn_blocking`. Keeping the
    // permit inside the blocking task bounds the number of decoders that keep
    // running after the viewer or channel was closed; otherwise rapid
    // open/close cycles could pile up large decodes beyond the semaphore.
    tokio::task::spawn_blocking(move || {
        let result = decode_image(&bytes, max_side);
        // Dropping the guard releases the permit and requests a repaint even
        // when the wrapper was aborted while the decode was still running.
        drop(permit);
        result
    })
    .await
    .map_err(|error| ApiError::Decode(format!("image decoding task failed: {error}")))?
}

/// Owns an image semaphore permit and wakes the UI when it is released.
///
/// The async image task may be aborted while waiting for HTTP or while a
/// blocking decode is still running. In both cases the permit can be dropped
/// after the current frame, so an explicit repaint is required to let the
/// queue start the next image.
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

/// Sizing helper shared with message cards. Kept here so the attachment widget
/// and the image viewer use the same DPI rules.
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
    use crate::ui::TestContextExt;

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
    fn image_is_centered_in_the_dialog_width() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "centering-test",
            egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]),
            egui::TextureOptions::LINEAR,
        );
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut image_center = None;
        let mut content_center = None;
        ctx.run_test_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.set_width(400.0);
                ui.label("a header wider than the image");
                let response = center_image(ui, texture.id(), egui::vec2(100.0, 60.0));
                image_center = Some(response.rect.center().x);
                content_center = Some(ui.min_rect().center().x);
            });
        });
        let image_center = image_center.expect("image was drawn");
        let content_center = content_center.expect("content was laid out");
        assert!(
            (image_center - content_center).abs() < 0.5,
            "image center {image_center} != content center {content_center}"
        );
    }

    #[test]
    fn releasing_an_image_permit_wakes_the_ui() {
        // A task can be aborted after the current frame; the repaint is what
        // lets the next queued image start without waiting for user input.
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
