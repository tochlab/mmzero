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
