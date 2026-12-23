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
