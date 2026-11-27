use eframe::egui;

use crate::images::{
    DecodedImage, ImageKey, ImageSlot, MAX_CLIPBOARD_IMAGE_SIDE, MAX_ORIGINAL_TEXTURE_SIDE,
    avatar_decode_side, decode_image, emoji_decode_side, fit_attachment_size, preview_decode_side,
};
use crate::mattermost::{ApiClient, ApiError, FileAttachment, FileVariant};
use crate::state::Action;

use super::App;
use super::events::{AppEvent, TaskKind};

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
                    if let Some(viewer) = self
                        .image_viewer
                        .as_mut()
                        .filter(|viewer| viewer.original == key)
                    {
                        viewer.original_state = OriginalState::Failed;
                        viewer.original_texture = None;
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

    pub(super) fn open_image_viewer(&mut self, file: FileAttachment) {
        self.close_image_viewer();

        self.images.cancel_queued();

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

            let image = texture.map(|texture| {
                let natural = texture.size_vec2() / ctx.pixels_per_point().max(1.0);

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
