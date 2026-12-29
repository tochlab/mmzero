use super::*;
use crate::ui::TestContextExt;

fn assert_size(actual: egui::Vec2, expected: egui::Vec2) {
    assert!(
        (actual.x - expected.x).abs() < 0.01 && (actual.y - expected.y).abs() < 0.01,
        "expected {expected:?}, got {actual:?}"
    );
}

type RenderedText = (String, egui::Pos2, egui::Vec2);

fn raw_input(events: Vec<egui::Event>) -> egui::RawInput {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(360.0, 220.0),
        )),
        ..Default::default()
    };
    input.events.extend(events);
    input
}

fn collect_texts(shape: &egui::epaint::Shape, texts: &mut Vec<RenderedText>) {
    match shape {
        egui::epaint::Shape::Text(text) => {
            texts.push((text.galley.text().to_owned(), text.pos, text.galley.size()))
        }
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, texts);
            }
        }
        _ => {}
    }
}

fn menu_frame(
    ctx: &egui::Context,
    menu: &mut Option<ImageViewerMenu>,
    events: Vec<egui::Event>,
) -> (Vec<RenderedText>, bool) {
    let mut copied = false;
    let output = ctx.run_test_ui(raw_input(events), |ctx| {
        copied = image_viewer_context_menu(ctx, menu);
    });
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_texts(&clipped.shape, &mut texts);
    }
    (texts, copied)
}

fn text_rect(texts: &[RenderedText], needle: &str) -> egui::Rect {
    texts
        .iter()
        .find(|(text, _, _)| text == needle)
        .map(|(_, pos, size)| egui::Rect::from_min_size(*pos, *size))
        .unwrap_or_else(|| panic!("{needle:?} was not rendered: {texts:?}"))
}

fn primary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn viewer_menu() -> Option<ImageViewerMenu> {
    Some(ImageViewerMenu {
        pos: egui::pos2(40.0, 40.0),
        fresh: true,
    })
}

#[test]
fn viewer_menu_opens_only_over_the_image() {
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(100.0, 80.0));
    let inside = egui::pos2(50.0, 50.0);
    let outside = egui::pos2(5.0, 5.0);
    assert_eq!(viewer_menu_trigger(Some(inside), rect), Some(inside));
    assert_eq!(viewer_menu_trigger(Some(outside), rect), None);
    assert_eq!(viewer_menu_trigger(None, rect), None);
}

#[test]
fn viewer_menu_copies_the_image() {
    let ctx = egui::Context::default();
    let mut menu = viewer_menu();
    menu_frame(&ctx, &mut menu, Vec::new());
    let (texts, _) = menu_frame(&ctx, &mut menu, Vec::new());
    let center = text_rect(&texts, "Copy image").center();
    menu_frame(&ctx, &mut menu, vec![egui::Event::PointerMoved(center)]);
    menu_frame(&ctx, &mut menu, vec![primary(center, true)]);
    let (_, copied) = menu_frame(&ctx, &mut menu, vec![primary(center, false)]);
    assert!(copied);
    assert!(menu.is_none(), "the menu must close after the click");
}

#[test]
fn viewer_menu_closes_on_escape() {
    let ctx = egui::Context::default();
    let mut menu = viewer_menu();
    menu_frame(&ctx, &mut menu, Vec::new());
    let (_, copied) = menu_frame(
        &ctx,
        &mut menu,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(!copied);
    assert!(menu.is_none(), "Escape must close the menu");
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
