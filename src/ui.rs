use eframe::egui;

/// Height of the multiline draft field inside [`composer_row`].
const COMPOSER_INPUT_HEIGHT: f32 = 54.0;
/// Padding needed by the panel frame and the send button row.
const COMPOSER_PANEL_EXTRA: f32 = 12.0;
/// Height reserved for the realtime status row drawn above [`composer_row`].
const COMPOSER_STATUS_ROW_HEIGHT: f32 = 18.0;
/// Shared egui state ID for channel and thread composers.
pub const COMPOSER_PANEL_ID: &str = "message-composer";
/// Egui state ID of the login password field. Its state is reset after a
/// successful login so the text editor's undo history does not keep copies of
/// the password.
pub const LOGIN_PASSWORD_ID: &str = "login-password";

/// Resets a text editor's undo state (cursor and undoer) so a secret typed
/// into it is not retained in egui's temporary memory.
pub fn clear_text_edit_state(ctx: &egui::Context, id: egui::Id) {
    egui::TextEdit::store_state(ctx, id, egui::widgets::text_edit::TextEditState::default());
}

/// Initial height for a bottom panel that holds [`composer_row`].
///
/// Panels remember their measured height, but the very first frame uses this
/// value. Making it large enough prevents the draft field from being clipped
/// until the next repaint.
pub fn composer_panel_height(ctx: &egui::Context) -> f32 {
    let style = ctx.style();
    let text_height = ctx.fonts(|fonts| fonts.row_height(&egui::TextStyle::Body.resolve(&style)));
    let button_height = text_height + 2.0 * style.spacing.button_padding.y;
    button_height.max(COMPOSER_INPUT_HEIGHT) + COMPOSER_PANEL_EXTRA + COMPOSER_STATUS_ROW_HEIGHT
}

/// Forget the measured height of a composer panel so it returns to its
/// [`composer_panel_height`] after the draft is cleared.
pub fn reset_composer_panel_height(ctx: &egui::Context, panel_id: egui::Id) {
    let height = composer_panel_height(ctx);
    let width = ctx.screen_rect().width();
    ctx.data_mut(|data| {
        // TopBottomPanel reads this from egui's persisted data map. Removing
        // the temporary entry does not affect that state, so replace it with
        // the baseline geometry explicitly.
        data.insert_persisted(
            panel_id,
            egui::containers::panel::PanelState {
                rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height)),
            },
        );
    });
}

/// True when keyboard shortcuts on this layer are not blocked by a modal.
///
/// egui blocks pointer input behind a [`egui::Modal`], but key presses are
/// shared global state: a background panel that calls `consume_key` would
/// still react to arrows or Enter through the backdrop. Widgets on the modal
/// layer itself (and layers above it) stay interactive.
pub fn keyboard_available(ui: &egui::Ui) -> bool {
    ui.ctx()
        .memory(|memory| memory.is_above_modal_layer(ui.layer_id()))
}

/// Consumes arrow/PageUp/PageDown presses and queues a scroll delta for the
/// next [`egui::ScrollArea`] shown after this call.
///
/// Returns `true` when keys were handled, so the caller can disable smooth
/// scrolling for this frame and apply the step immediately.
pub fn keyboard_scroll(ui: &egui::Ui, page_height: f32) -> bool {
    if !keyboard_available(ui) {
        return false;
    }
    let line = ui.text_style_height(&egui::TextStyle::Body) * 3.0;
    let page = (page_height * 0.85).max(line);
    let typing = ui.ctx().wants_keyboard_input();
    let mut delta = 0.0;
    ui.ctx().input_mut(|input| {
        // Arrow keys belong to the focused text field while the user edits.
        if !typing {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                delta += line;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                delta -= line;
            }
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) {
            delta += page;
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) {
            delta -= page;
        }
    });
    if delta == 0.0 {
        return false;
    }
    ui.scroll_with_delta(egui::vec2(0.0, delta));
    true
}

/// Like [`keyboard_scroll`], but only when the pointer is over `area`.
pub fn keyboard_scroll_in(ui: &egui::Ui, area: egui::Rect, page_height: f32) -> bool {
    if !ui.rect_contains_pointer(area) {
        return false;
    }
    keyboard_scroll(ui, page_height)
}

/// Message composer with the send button pinned to the right and the text
/// field filling the remaining width.
///
/// Measuring the field from the button's real width (instead of subtracting a
/// hard-coded button width from `available_width`) keeps a resizable panel from
/// growing a little on every repaint when the UI font is scaled up.
pub fn composer_row(
    ui: &mut egui::Ui,
    draft: &mut String,
    hint: &str,
    send_label: &str,
    send_enabled: bool,
    ctrl_enter: bool,
) -> bool {
    let mut send_pressed = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let send = ui.add_enabled(send_enabled, egui::Button::new(send_label));
        let response = ui.add_sized(
            [ui.available_width(), COMPOSER_INPUT_HEIGHT],
            egui::TextEdit::multiline(draft)
                .desired_rows(2)
                .hint_text(hint),
        );
        send_pressed = send.clicked() || (response.has_focus() && ctrl_enter && send_enabled);
    });
    send_pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_row_keeps_resizable_panel_width_stable_with_scaled_font() {
        let ctx = egui::Context::default();
        let mut style = (*ctx.style()).clone();
        for font_id in style.text_styles.values_mut() {
            font_id.size *= 1.5;
        }
        ctx.set_style(style);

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
            let _ = ctx.run(input, |ctx| {
                let panel = egui::SidePanel::right("thread-panel-test")
                    .resizable(true)
                    .default_width(380.0)
                    .min_width(280.0)
                    .show(ctx, |ui| {
                        egui::TopBottomPanel::bottom("thread-composer-test")
                            .default_height(composer_panel_height(ui.ctx()))
                            .show_inside(ui, |ui| {
                                let _ = composer_row(
                                    ui,
                                    &mut draft,
                                    "Reply in thread…",
                                    "Reply",
                                    true,
                                    false,
                                );
                            });
                    });
                width = panel.response.rect.width();
                egui::CentralPanel::default().show(ctx, |_ui| {});
            });
            widths.push(width);
        }

        assert!(
            widths.iter().all(|width| (width - widths[0]).abs() < 1.0),
            "panel width changed between frames: {widths:?}"
        );
    }

    #[test]
    fn clearing_a_multiline_composer_resets_its_panel_height() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 650.0));
        let panel_id = egui::Id::new("composer-height-test");
        let mut draft = "line\n".repeat(10);

        let draw = |ctx: &egui::Context, draft: &mut String| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut panel_height = 0.0;
            let _ = ctx.run(input, |ctx| {
                let response = egui::TopBottomPanel::bottom(panel_id)
                    .default_height(composer_panel_height(ctx))
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                let _ = composer_row(ui, draft, "Write…", "Send", true, false);
                            });
                    });
                panel_height = response.response.rect.height();
            });
            panel_height
        };

        let expanded_height = draw(&ctx, &mut draft);
        draft.clear();
        let stale_height = draw(&ctx, &mut draft);
        assert!(expanded_height > composer_panel_height(&ctx));
        assert!(stale_height > composer_panel_height(&ctx));

        reset_composer_panel_height(&ctx, panel_id);
        let reset_height = draw(&ctx, &mut draft);
        assert!(
            (reset_height - composer_panel_height(&ctx)).abs() < 1.0,
            "panel did not return to its default height: expanded={expanded_height}, stale={stale_height}, reset={reset_height}, default={}",
            composer_panel_height(&ctx)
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
            let _ = ctx.run(input, |ctx| {
                let panel = egui::TopBottomPanel::bottom(COMPOSER_PANEL_ID)
                    .default_height(composer_panel_height(ctx))
                    .show(ctx, |ui| {
                        let _ = composer_row(ui, draft, hint, "Send", true, false);
                    });
                panel_height = panel.response.rect.height();
            });
            panel_height
        };

        let channel_height = draw(&ctx, "Write…", &mut draft);
        let thread_height = draw(&ctx, "Reply…", &mut draft);

        assert_eq!(channel_height, thread_height);
        assert_eq!(
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new(COMPOSER_PANEL_ID))
                .unwrap()
                .rect
                .height(),
            thread_height
        );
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
            let _ = ctx.run(input, |ctx| {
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
                    offset = output.state.offset.y;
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
            // Pointer stays over the navigation panel on the left.
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(100.0, 300.0)));
            input.events.extend(events);
            let mut offset = 0.0;
            let _ = ctx.run(input, |ctx| {
                egui::SidePanel::left("keyboard-nav-test")
                    .default_width(200.0)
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
                    offset = output.state.offset.y;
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
        let editor_id = egui::Id::new("keyboard-editor-test");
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
            let _ = ctx.run(input, |ctx| {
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
                    offset = output.state.offset.y;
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

    /// The image viewer is opened by the same click that the backdrop sees.
    /// egui must not count that release as a backdrop click, otherwise every
    /// image would close immediately after opening.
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
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui.button("open");
                    button_rect.set(response.rect);
                    if response.clicked() {
                        *open = true;
                    }
                });
                if *open {
                    let response =
                        egui::Modal::new(egui::Id::new("opening-click-test")).show(ctx, |ui| {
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

    /// The image viewer is an [`egui::Modal`]. Its backdrop blocks the mouse,
    /// but key presses are global: without an explicit check the history
    /// behind the viewer would still scroll, and the conversation list would
    /// still react to Enter and to the search shortcut.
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
            let _ = ctx.run(input, |ctx| {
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
                    offset = output.state.offset.y;
                });
                if modal {
                    egui::Modal::new(egui::Id::new("keyboard-modal-test")).show(ctx, |ui| {
                        ui.label("modal");
                    });
                }
            });
            (offset, available)
        };

        // The modal layer is published at the end of the pass, so the first
        // frame only opens it; the key arrives on the next one.
        run(Vec::new(), true);
        let (offset, available) = run(vec![key_event(egui::Key::PageDown)], true);
        assert!(!available, "the background layer was not blocked");
        assert_eq!(offset, 0.0, "PageDown scrolled the screen behind a modal");

        // One frame without the modal lets egui clear the published layer.
        run(Vec::new(), false);
        let (offset, available) = run(vec![key_event(egui::Key::PageDown)], false);
        assert!(available, "the background layer stayed blocked");
        assert!(offset > 0.0, "keys did not work after the modal closed");
    }
}
