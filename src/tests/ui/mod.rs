use super::*;
use crate::ui::TestContextExt;

#[test]
fn composer_row_keeps_resizable_panel_width_stable_with_scaled_font() {
    let ctx = egui::Context::default();
    let mut style = (*ctx.global_style()).clone();
    for font_id in style.text_styles.values_mut() {
        font_id.size *= 1.5;
    }
    ctx.set_global_style(style);

    let mut draft = String::new();
    let mut widths = Vec::new();
    for i in 0..40 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            events: vec![egui::Event::PointerMoved(egui::pos2(
                100.0 + (i % 2) as f32 * 50.0,
                300.0,
            ))],
            ..Default::default()
        };
        let mut width = 0.0;
        ctx.run_test_ui(input, |ui| {
            let panel = egui::Panel::right("thread-panel-test")
                .resizable(true)
                .default_size(380.0)
                .min_size(280.0)
                .show(ui, |ui| {
                    egui::Panel::bottom("thread-composer-test")
                        .default_size(composer_panel_height(ui.ctx()))
                        .show(ui, |ui| {
                            let _ = composer_row(
                                ui,
                                &mut draft,
                                "Reply in thread…",
                                "Reply",
                                true,
                                SendShortcut::CtrlEnter,
                            );
                        });
                });
            width = panel.response.rect.width();
            egui::CentralPanel::default().show(ui, |_ui| {});
        });
        widths.push(width);
    }

    assert!(
        widths.iter().all(|width| (width - widths[0]).abs() < 1.0),
        "panel width changed between frames: {widths:?}"
    );
}

#[test]
fn the_composer_panel_tracks_the_input_height_and_shrinks_again() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));

    let draw = |ctx: &egui::Context, draft: &mut String| -> (f32, f32) {
        let input = || egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut panel_height = 0.0;
        let mut input_height = 0.0;
        for _ in 0..2 {
            let _ = ctx.run_test_ui(input(), |ui| {
                let response = egui::Panel::bottom(COMPOSER_PANEL_ID)
                    .default_size(composer_panel_height(ui.ctx()))
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                let mut mention_state = MentionInputState::default();
                                let outcome = composer_row_with_mentions(
                                    ui,
                                    ComposerRow {
                                        draft,
                                        mention_state: &mut mention_state,
                                        hint: "Write…",
                                        send_label: "Send",
                                        send_enabled: true,
                                        attach_enabled: false,
                                        enabled: true,
                                        show_attach: true,
                                        editor_id: None,
                                        send_shortcut: SendShortcut::CtrlEnter,
                                        users: &[],
                                        loading: false,
                                        error: None,
                                        request_focus: false,
                                        secondary_click: None,
                                        spellcheck_ranges: &[],
                                    },
                                );
                                input_height = outcome.input_height;
                            });
                    });
                panel_height = response.response.rect.height();
            });
        }
        (panel_height, input_height)
    };

    let mut short = "one".to_owned();
    let (default_panel, default_input) = draw(&ctx, &mut short);
    assert!((default_panel - composer_panel_height(&ctx)).abs() < 1.0);

    let mut tall = "line\n".repeat(10);
    let (tall_panel, tall_input) = draw(&ctx, &mut tall);
    assert!(tall_input > default_input);
    assert!(
        (tall_panel - default_panel - (tall_input - default_input)).abs() < 1.0,
        "panel grew {:.1} while the input grew {:.1}",
        tall_panel - default_panel,
        tall_input - default_input
    );

    tall.clear();
    let (cleared_panel, cleared_input) = draw(&ctx, &mut tall);
    assert!((cleared_input - default_input).abs() < 1.0);
    assert!(
        (cleared_panel - default_panel).abs() < 1.0,
        "the panel stayed at {cleared_panel} after the input shrank to {cleared_input}"
    );
}

#[test]
fn channel_and_thread_composers_share_the_same_panel_state() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));
    let mut draft = String::new();

    let draw = |ctx: &egui::Context, hint: &str, draft: &mut String| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut panel_height = 0.0;
        ctx.run_test_ui(input, |ui| {
            let panel = egui::Panel::bottom(COMPOSER_PANEL_ID)
                .default_size(composer_panel_height(ui.ctx()))
                .show(ui, |ui| {
                    let _ = composer_row(ui, draft, hint, "Send", true, SendShortcut::CtrlEnter);
                });
            panel_height = panel.response.rect.height();
        });
        panel_height
    };

    let channel_height = draw(&ctx, "Write…", &mut draft);
    let thread_height = draw(&ctx, "Reply…", &mut draft);

    assert_eq!(channel_height, thread_height);
}

#[test]
fn unfocused_window_does_not_keep_repainting_the_focused_composer() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut draft = String::new();
    let mut draw = |ctx: &egui::Context, focused: bool, request_focus: bool| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            focused,
            ..Default::default()
        };
        let output = ctx.run_test_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut mention_state = MentionInputState::default();
                let _ = composer_row_with_mentions(
                    ui,
                    ComposerRow {
                        draft: &mut draft,
                        mention_state: &mut mention_state,
                        hint: "Write…",
                        send_label: "Send",
                        send_enabled: false,
                        attach_enabled: false,
                        enabled: true,
                        show_attach: true,
                        editor_id: None,
                        send_shortcut: SendShortcut::CtrlEnter,
                        users: &[],
                        loading: false,
                        error: None,
                        request_focus,
                        secondary_click: None,
                        spellcheck_ranges: &[],
                    },
                );
            });
        });
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap_or_default()
    };
    let _ = ctx.run_test_ui(egui::RawInput::default(), |_| {});
    let _ = draw(&ctx, true, true);
    let _ = draw(&ctx, false, false);
    let delay = draw(&ctx, false, false);
    assert!(composer_input_has_focus(&ctx));
    assert!(
        delay >= std::time::Duration::from_millis(100),
        "unfocused composer kept requesting repaint: {delay:?}"
    );
}

#[test]
fn composer_focus_request_targets_the_rendered_input() {
    let ctx = egui::Context::default();
    let mut draft = String::new();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    ctx.run_test_ui(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut mention_state = MentionInputState::default();
            let _ = composer_row_with_mentions(
                ui,
                ComposerRow {
                    draft: &mut draft,
                    mention_state: &mut mention_state,
                    hint: "Write…",
                    send_label: "Send",
                    send_enabled: false,
                    attach_enabled: false,
                    enabled: true,
                    show_attach: true,
                    editor_id: None,
                    send_shortcut: SendShortcut::CtrlEnter,
                    users: &[],
                    loading: false,
                    error: None,
                    request_focus: true,
                    secondary_click: None,
                    spellcheck_ranges: &[],
                },
            );
        });
    });
    assert!(composer_input_has_focus(&ctx));
}

fn enter_event(modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn draw_composer_with_enter(
    ctx: &egui::Context,
    shortcut: SendShortcut,
    modifiers: egui::Modifiers,
    draft: &mut String,
) -> bool {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events: vec![enter_event(modifiers)],
        ..Default::default()
    };
    let editor_id = egui::Id::unique(COMPOSER_INPUT_ID);
    let mut sent = false;
    let _ = ctx.run_test_ui(input, |ctx| {
        ctx.memory_mut(|memory| memory.request_focus(editor_id));
        egui::CentralPanel::default().show(ctx, |ui| {
            sent = composer_row(ui, draft, "Write…", "Send", true, shortcut);
        });
    });
    sent
}

fn send_shortcut_modifiers(shortcut: SendShortcut) -> egui::Modifiers {
    match shortcut {
        SendShortcut::Enter => egui::Modifiers::NONE,
        SendShortcut::CtrlEnter => egui::Modifiers::COMMAND,
        SendShortcut::ShiftEnter => egui::Modifiers::SHIFT,
    }
}

#[test]
fn each_send_shortcut_sends_without_inserting_a_newline() {
    let ctx = egui::Context::default();
    for (shortcut, modifiers) in [
        (SendShortcut::Enter, egui::Modifiers::NONE),
        (
            SendShortcut::CtrlEnter,
            send_shortcut_modifiers(SendShortcut::CtrlEnter),
        ),
        (SendShortcut::ShiftEnter, egui::Modifiers::SHIFT),
    ] {
        let mut draft = "hello".to_owned();
        assert!(draw_composer_with_enter(
            &ctx, shortcut, modifiers, &mut draft
        ));
        assert_eq!(draft, "hello");
    }
}

#[test]
fn a_disabled_composer_keeps_the_draft_and_ignores_the_send_key() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut draft = "hello".to_owned();
    let mut mention_state = MentionInputState::default();
    let mut sent = false;
    for events in [
        vec![enter_event(egui::Modifiers::NONE)],
        vec![
            egui::Event::Text(" world".to_owned()),
            key_event(egui::Key::Backspace),
        ],
    ] {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                sent |= composer_row_with_mentions(
                    ui,
                    ComposerRow {
                        draft: &mut draft,
                        mention_state: &mut mention_state,
                        hint: "Write…",
                        send_label: "Send",
                        send_enabled: true,
                        attach_enabled: false,
                        enabled: false,
                        show_attach: true,
                        editor_id: None,
                        send_shortcut: SendShortcut::Enter,
                        users: &[],
                        loading: false,
                        error: None,
                        request_focus: true,
                        secondary_click: None,
                        spellcheck_ranges: &[],
                    },
                )
                .send;
            });
        });
    }
    assert_eq!(draft, "hello");
    assert!(!sent, "a disabled composer must not send");
}

#[test]
fn other_enter_combinations_insert_a_newline() {
    let ctx = egui::Context::default();
    for (shortcut, modifiers) in [
        (SendShortcut::Enter, egui::Modifiers::SHIFT),
        (SendShortcut::CtrlEnter, egui::Modifiers::NONE),
        (SendShortcut::ShiftEnter, egui::Modifiers::NONE),
    ] {
        let mut draft = "hello".to_owned();
        assert!(!draw_composer_with_enter(
            &ctx, shortcut, modifiers, &mut draft
        ));
        assert!(draft.contains('\n'), "draft was {draft:?}");
    }
}

fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn composer_word_boundaries_treat_cyrillic_as_letters() {
    let text = "тест, мир";
    assert_eq!(previous_word_boundary(text, 9), 6);
    assert_eq!(previous_word_boundary(text, 6), 0);
    assert_eq!(next_word_boundary(text, 0), 4);
    assert_eq!(next_word_boundary(text, 4), 9);
}

#[test]
fn ctrl_backspace_deletes_only_the_previous_cyrillic_word() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let editor_id = egui::Id::unique("message-composer-input");
    let mut draft = "Привет, мир".to_owned();
    let draw = |events: Vec<egui::Event>, draft: &mut String| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input, |ctx| {
            ctx.memory_mut(|memory| memory.request_focus(editor_id));
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = composer_row(ui, draft, "Write…", "Send", true, SendShortcut::CtrlEnter);
            });
        });
    };

    draw(Vec::new(), &mut draft);
    let mut state = egui::TextEdit::load_state(&ctx, editor_id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(draft.chars().count()),
        )));
    state.store(&ctx, editor_id);
    draw(
        vec![egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: word_shortcut_pattern(),
        }],
        &mut draft,
    );
    assert_eq!(draft, "Привет, ");
}

#[test]
fn ctrl_arrows_navigate_cyrillic_words_without_deleting_text() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let editor_id = egui::Id::unique("message-composer-input");
    let mut draft = "Привет, мир".to_owned();
    let draw = |events: Vec<egui::Event>, draft: &mut String| {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let _ = ctx.run_test_ui(input, |ctx| {
            ctx.memory_mut(|memory| memory.request_focus(editor_id));
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = composer_row(ui, draft, "Write…", "Send", true, SendShortcut::CtrlEnter);
            });
        });
    };

    draw(Vec::new(), &mut draft);
    let mut state = egui::TextEdit::load_state(&ctx, editor_id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(draft.chars().count()),
        )));
    state.store(&ctx, editor_id);

    draw(
        vec![egui::Event::Key {
            key: egui::Key::ArrowLeft,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: word_shortcut_pattern(),
        }],
        &mut draft,
    );
    let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
    let range = state.cursor.char_range().unwrap();
    assert_eq!(range.primary.index.0, 8);

    draw(
        vec![egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: word_shortcut_pattern(),
        }],
        &mut draft,
    );
    let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
    let range = state.cursor.char_range().unwrap();
    assert_eq!(range.primary.index.0, 11);
    assert_eq!(draft, "Привет, мир");
}

#[test]
fn page_and_arrow_keys_scroll_the_hovered_area() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let run = |events: Vec<egui::Event>, pointer: egui::Pos2| -> f32 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input.events.push(egui::Event::PointerMoved(pointer));
        input.events.extend(events);
        let mut offset = 0.0;
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let scrolled = keyboard_scroll_in(ui, area, area.height());
                let output = egui::ScrollArea::vertical()
                    .id_salt("keyboard-scroll-test")
                    .auto_shrink([false, false])
                    .animated(!scrolled)
                    .show(ui, |ui| {
                        for index in 0..200 {
                            ui.label(format!("line {index}"));
                        }
                    });
                offset = output.state.clamped_offset().y;
            });
        });
        offset
    };

    assert_eq!(run(Vec::new(), screen.center()), 0.0);

    let after_page_down = run(vec![key_event(egui::Key::PageDown)], screen.center());
    assert!(after_page_down > 0.0, "PageDown did not scroll");

    let after_arrow = run(vec![key_event(egui::Key::ArrowDown)], screen.center());
    assert!(after_arrow > after_page_down, "ArrowDown did not scroll");

    run(vec![key_event(egui::Key::ArrowUp)], screen.center());
    assert_eq!(
        run(vec![key_event(egui::Key::PageUp)], screen.center()),
        0.0,
        "PageUp did not return to the top"
    );
}

#[test]
fn keys_do_not_scroll_an_area_the_pointer_is_not_over() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let run = |events: Vec<egui::Event>| -> f32 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };

        input
            .events
            .push(egui::Event::PointerMoved(egui::pos2(100.0, 300.0)));
        input.events.extend(events);
        let mut offset = 0.0;
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::Panel::left("keyboard-nav-test")
                .default_size(200.0)
                .show(ctx, |_ui| {});
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = ui.available_rect_before_wrap();
                let scrolled = keyboard_scroll_in(ui, area, area.height());
                let output = egui::ScrollArea::vertical()
                    .id_salt("keyboard-hidden-test")
                    .auto_shrink([false, false])
                    .animated(!scrolled)
                    .show(ui, |ui| {
                        for index in 0..200 {
                            ui.label(format!("line {index}"));
                        }
                    });
                offset = output.state.clamped_offset().y;
            });
        });
        offset
    };

    assert_eq!(
        run(vec![key_event(egui::Key::PageDown)]),
        0.0,
        "PageDown scrolled a non-hovered area"
    );
}

#[test]
fn arrows_are_left_to_the_focused_text_editor_but_page_keys_still_scroll() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let editor_id = egui::Id::unique("keyboard-editor-test");
    let mut draft = String::new();
    let mut run = |events: Vec<egui::Event>| -> f32 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input
            .events
            .push(egui::Event::PointerMoved(egui::pos2(400.0, 500.0)));
        input.events.extend(events);
        let mut offset = 0.0;
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let editor = ui.add(egui::TextEdit::multiline(&mut draft).id(editor_id));
                editor.request_focus();
                let area = ui.available_rect_before_wrap();
                let scrolled = keyboard_scroll_in(ui, area, area.height());
                let output = egui::ScrollArea::vertical()
                    .id_salt("keyboard-editor-scroll")
                    .auto_shrink([false, false])
                    .animated(!scrolled)
                    .show(ui, |ui| {
                        for index in 0..200 {
                            ui.label(format!("line {index}"));
                        }
                    });
                offset = output.state.clamped_offset().y;
            });
        });
        offset
    };

    assert_eq!(
        run(vec![key_event(egui::Key::ArrowDown)]),
        0.0,
        "ArrowDown stole focus from the text editor"
    );
    assert!(
        run(vec![key_event(egui::Key::PageDown)]) > 0.0,
        "PageDown should still scroll while editing"
    );
}

#[test]
fn the_click_that_opens_a_modal_does_not_close_it() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let mut open = false;
    let button_rect = std::cell::Cell::new(egui::Rect::NOTHING);
    let run = |events: Vec<egui::Event>, open: &mut bool| -> bool {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input.events.extend(events);
        let mut backdrop_clicked = false;
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = ui.button("open");
                button_rect.set(response.rect);
                if response.clicked() {
                    *open = true;
                }
            });
            if *open {
                let response =
                    egui::Modal::new(egui::Id::unique("opening-click-test")).show(ctx, |ui| {
                        ui.label("modal");
                    });
                backdrop_clicked = response.backdrop_response.clicked();
            }
        });
        backdrop_clicked
    };
    let pointer = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };

    run(Vec::new(), &mut open);
    let pos = button_rect.get().center();
    run(vec![egui::Event::PointerMoved(pos)], &mut open);
    run(vec![pointer(pos, true)], &mut open);
    let closed = run(vec![pointer(pos, false)], &mut open);
    assert!(open, "the button click did not open the modal");
    assert!(!closed, "the opening click also closed the modal");
}

#[test]
fn a_modal_blocks_keyboard_scrolling_of_the_screen_behind_it() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let run = |events: Vec<egui::Event>, modal: bool| -> (f32, bool) {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        input
            .events
            .push(egui::Event::PointerMoved(screen.center()));
        input.events.extend(events);
        let mut offset = 0.0;
        let mut available = false;
        let _ = ctx.run_test_ui(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                available = keyboard_available(ui);
                let area = ui.available_rect_before_wrap();
                let scrolled = keyboard_scroll(ui, area.height());
                let output = egui::ScrollArea::vertical()
                    .id_salt("keyboard-modal-test")
                    .auto_shrink([false, false])
                    .animated(!scrolled)
                    .show(ui, |ui| {
                        for index in 0..200 {
                            ui.label(format!("line {index}"));
                        }
                    });
                offset = output.state.clamped_offset().y;
            });
            if modal {
                egui::Modal::new(egui::Id::unique("keyboard-modal-test")).show(ctx, |ui| {
                    ui.label("modal");
                });
            }
        });
        (offset, available)
    };

    run(Vec::new(), true);
    let (offset, available) = run(vec![key_event(egui::Key::PageDown)], true);
    assert!(!available, "the background layer was not blocked");
    assert_eq!(offset, 0.0, "PageDown scrolled the screen behind a modal");

    run(Vec::new(), false);
    let (offset, available) = run(vec![key_event(egui::Key::PageDown)], false);
    assert!(available, "the background layer stayed blocked");
    assert!(offset > 0.0, "keys did not work after the modal closed");
}

#[test]
fn the_attach_button_uses_the_bundled_paperclip_image() {
    let ctx = egui::Context::default();
    let texture = attach_icon_texture(&ctx).expect("paperclip asset must be available");
    let [width, height] = texture.size();
    assert!(width > 0 && height > 0);
    assert!(
        ctx.data(
            |data| data.get_temp::<egui::TextureHandle>(egui::Id::unique("mmzero-attach-icon"))
        )
        .is_some(),
        "the decoded icon must be cached in the context"
    );
}

fn draw_composer_with_click(
    ctx: &egui::Context,
    draft: &mut String,
    click: Option<egui::Pos2>,
) -> ComposerOutcome {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let mut outcome = None;
    ctx.run_test_ui(input, |ctx| {
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique(COMPOSER_INPUT_ID)));
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut mention_state = MentionInputState::default();
            outcome = Some(composer_row_with_mentions(
                ui,
                ComposerRow {
                    draft: &mut *draft,
                    mention_state: &mut mention_state,
                    hint: "Write…",
                    send_label: "Send",
                    send_enabled: true,
                    attach_enabled: false,
                    enabled: true,
                    show_attach: true,
                    editor_id: None,
                    send_shortcut: SendShortcut::CtrlEnter,
                    users: &[],
                    loading: false,
                    error: None,
                    request_focus: false,
                    secondary_click: click,
                    spellcheck_ranges: &[],
                },
            ));
        });
    });
    outcome.expect("the composer row draws")
}

#[test]
fn right_click_moves_the_composer_caret_to_the_clicked_spot() {
    let ctx = egui::Context::default();
    let editor_id = egui::Id::unique(COMPOSER_INPUT_ID);
    let mut draft = "hello".to_owned();
    let first = draw_composer_with_click(&ctx, &mut draft, None);
    set_text_selection(&ctx, editor_id, 5..5);

    let click = first.editor_rect.left_top() + egui::vec2(2.0, 2.0);
    let outcome = draw_composer_with_click(&ctx, &mut draft, Some(click));

    assert_eq!(outcome.secondary_click, Some(click));
    let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
    let range = state.cursor.char_range().unwrap();
    assert_eq!(range.primary.index.0, 0);
}

#[test]
fn right_click_inside_a_selection_keeps_it() {
    let ctx = egui::Context::default();
    let editor_id = egui::Id::unique(COMPOSER_INPUT_ID);
    let mut draft = "hello".to_owned();
    let first = draw_composer_with_click(&ctx, &mut draft, None);
    set_text_selection(&ctx, editor_id, 0..5);

    let click = first.editor_rect.center();
    draw_composer_with_click(&ctx, &mut draft, Some(click));

    let state = egui::TextEdit::load_state(&ctx, editor_id).unwrap();
    let [start, end] = state.cursor.char_range().unwrap().sorted_cursors();
    assert!(start.index.0 < end.index.0, "the selection was cleared");
}

fn formatted(
    text: &str,
    range: std::ops::Range<usize>,
    format: ComposerFormat,
) -> Option<(String, std::ops::Range<usize>)> {
    let mut text = text.to_owned();
    let selection = apply_composer_format(&mut text, range, format)?;
    Some((text, selection))
}

#[test]
fn inline_formats_wrap_and_unwrap_the_selection() {
    for (format, wrapped) in [
        (ComposerFormat::Bold, "**world**"),
        (ComposerFormat::Italic, "*world*"),
        (ComposerFormat::Strikethrough, "~~world~~"),
    ] {
        let (text, selection) = formatted("hello world", 6..11, format).unwrap();
        assert_eq!(text, format!("hello {wrapped}"));
        let (text, selection) = formatted(&text, selection, format).unwrap();
        assert_eq!(text, "hello world");
        assert_eq!(selection, 6..11);
    }
}

#[test]
fn italic_nests_with_bold_instead_of_removing_it() {
    let (text, selection) = formatted("**world**", 0..9, ComposerFormat::Italic).unwrap();
    assert_eq!(text, "***world***");
    let (text, selection) = formatted(&text, selection, ComposerFormat::Italic).unwrap();
    assert_eq!(text, "**world**");
    assert_eq!(selection, 0..9);

    let (text, selection) = formatted("***world***", 0..11, ComposerFormat::Bold).unwrap();
    assert_eq!(text, "*world*");
    assert_eq!(selection, 0..7);
}

#[test]
fn formatting_inside_existing_markers_nests_instead_of_duplicating() {
    let (text, _) = formatted("**world**", 2..7, ComposerFormat::Italic).unwrap();
    assert_eq!(text, "***world***");

    let (text, _) = formatted("**world**", 2..7, ComposerFormat::Bold).unwrap();
    assert_eq!(text, "world");

    let (text, _) = formatted("***world***", 3..8, ComposerFormat::Italic).unwrap();
    assert_eq!(text, "**world**");
}

#[test]
fn marker_only_selections_never_panic() {
    for (text, range, format) in [
        ("*", 0..1, ComposerFormat::Italic),
        ("**", 0..2, ComposerFormat::Bold),
        ("~~", 0..2, ComposerFormat::Strikethrough),
        ("**", 0..2, ComposerFormat::Italic),
        ("***", 0..3, ComposerFormat::Bold),
    ] {
        let mut value = text.to_owned();
        let result = apply_composer_format(&mut value, range, format);
        assert!(result.is_some() || value == text);
    }
}

#[test]
fn formatting_normalizes_a_mixed_selection() {
    let (text, _) = formatted("**one**\ntwo", 0..11, ComposerFormat::Bold).unwrap();
    assert_eq!(text, "**one**\n**two**");

    let (text, _) = formatted("### one\ntwo", 0..11, ComposerFormat::Heading).unwrap();
    assert_eq!(text, "### one\n### two");
}

#[test]
fn inline_formats_wrap_each_non_empty_line_and_keep_outer_spaces() {
    let text = "one\n  two three  \n\nfour";
    let count = text.chars().count();
    let (wrapped, selection) = formatted(text, 0..count, ComposerFormat::Strikethrough).unwrap();
    assert_eq!(wrapped, "~~one~~\n  ~~two three~~  \n\n~~four~~");
    let (unwrapped, _) = formatted(&wrapped, selection, ComposerFormat::Strikethrough).unwrap();
    assert_eq!(unwrapped, text);
}

#[test]
fn inline_formats_handle_cyrillic() {
    let (text, selection) = formatted("привет мир", 7..10, ComposerFormat::Bold).unwrap();
    assert_eq!(text, "привет **мир**");
    assert_eq!(text_in_char_range(&text, selection), "**мир**");
}

#[test]
fn heading_prefixes_the_selected_lines_and_toggles_back() {
    let (text, selection) = formatted("one\ntwo\nthree", 0..7, ComposerFormat::Heading).unwrap();
    assert_eq!(text, "### one\n### two\nthree");
    let (text, selection) = formatted(&text, selection, ComposerFormat::Heading).unwrap();
    assert_eq!(text, "one\ntwo\nthree");
    assert_eq!(selection, 0..7);
}

#[test]
fn quote_prefixes_the_selected_lines_and_toggles_back() {
    let (text, selection) = formatted("one\ntwo\nthree", 0..7, ComposerFormat::Quote).unwrap();
    assert_eq!(text, "> one\n> two\nthree");
    let (text, _) = formatted(&text, selection, ComposerFormat::Quote).unwrap();
    assert_eq!(text, "one\ntwo\nthree");
}

#[test]
fn code_uses_inline_markup_for_one_line_and_a_block_for_several() {
    let (text, selection) = formatted("hello", 0..5, ComposerFormat::Code).unwrap();
    assert_eq!(text, "`hello`");
    let (text, _) = formatted(&text, selection, ComposerFormat::Code).unwrap();
    assert_eq!(text, "hello");

    let (text, selection) = formatted("one\ntwo", 0..7, ComposerFormat::Code).unwrap();
    assert_eq!(text, "```\none\ntwo\n```");
    assert_eq!(text_in_char_range(&text, selection.clone()), "one\ntwo");
    let (text, _) = formatted(&text, selection, ComposerFormat::Code).unwrap();
    assert_eq!(text, "one\ntwo");
}

#[test]
fn formatting_ignores_empty_and_whitespace_only_selections() {
    for format in [
        ComposerFormat::Bold,
        ComposerFormat::Italic,
        ComposerFormat::Strikethrough,
        ComposerFormat::Heading,
        ComposerFormat::Code,
        ComposerFormat::Quote,
    ] {
        let mut text = "hello".to_owned();
        assert!(apply_composer_format(&mut text, 2..2, format).is_none());
        assert_eq!(text, "hello");

        let mut spaces = "hello   ".to_owned();
        assert!(apply_composer_format(&mut spaces, 5..8, format).is_none());
        assert_eq!(spaces, "hello   ");
    }
}

#[test]
fn formatting_is_available_only_for_a_non_empty_selection() {
    let text = "hello   world";
    assert!(!selection_has_formattable_text(text, None));
    assert!(!selection_has_formattable_text(text, Some(2..2)));
    assert!(!selection_has_formattable_text(text, Some(5..8)));
    assert!(selection_has_formattable_text(text, Some(8..13)));
    assert!(selection_has_formattable_text(text, Some(0..8)));
}

#[test]
fn deleting_a_char_range_handles_unicode() {
    let mut text = "é@фи".to_owned();
    assert_eq!(delete_char_range(&mut text, 1..3), 1);
    assert_eq!(text, "éи");
}

#[test]
fn spellcheck_ranges_paint_red_wavy_underlines() {
    let ctx = egui::Context::default();
    let mut draft = "heloo wrld".to_owned();
    let mut mention_state = MentionInputState::default();
    let range = 0..5;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let output = ctx.run_test_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = composer_row_with_mentions(
                ui,
                ComposerRow {
                    draft: &mut draft,
                    mention_state: &mut mention_state,
                    hint: "Write…",
                    send_label: "Send",
                    send_enabled: true,
                    attach_enabled: false,
                    enabled: true,
                    show_attach: true,
                    editor_id: None,
                    send_shortcut: SendShortcut::CtrlEnter,
                    users: &[],
                    loading: false,
                    error: None,
                    request_focus: false,
                    secondary_click: None,
                    spellcheck_ranges: std::slice::from_ref(&range),
                },
            );
        });
    });
    let color = ctx.global_style().visuals.error_fg_color;
    fn contains_underline(shape: &egui::Shape, color: egui::Color32) -> bool {
        match shape {
            egui::Shape::Path(path) => {
                path.points.len() >= 3
                    && path.stroke.color == egui::epaint::ColorMode::Solid(color)
                    && path
                        .points
                        .windows(2)
                        .any(|pair| (pair[0].y - pair[1].y).abs() > 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| contains_underline(shape, color)),
            _ => false,
        }
    }
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| contains_underline(&clipped.shape, color)),
        "the composer should paint a wavy underline for the flagged range"
    );
    let points = wavy_underline_points(egui::pos2(0.0, 10.0), 12.0, 1.2);
    assert!(points.len() >= 4);
    assert!(points.windows(2).all(|pair| pair[1].x > pair[0].x));
    assert!(points.iter().any(|point| point.y < 10.0));
    assert!(points.iter().any(|point| point.y > 10.0));
}
