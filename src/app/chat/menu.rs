use super::*;

pub(super) fn thread_context_menu(
    ctx: &egui::Context,
    menu: &mut Option<ThreadMenu>,
) -> Option<ThreadMenuAction> {
    let current = menu.as_mut()?;
    let fresh = std::mem::replace(&mut current.fresh, false);
    let open_thread = std::cell::Cell::new(false);
    let edit_message = std::cell::Cell::new(false);
    let add_reaction = std::cell::Cell::new(false);
    let copy_text = std::cell::Cell::new(false);
    let pin = std::cell::Cell::new(false);
    let follow = std::cell::Cell::new(None);
    let mut copy_link = None;
    let mut copy_image = None;
    let area = egui::Area::new(egui::Id::unique("message-context-menu"))
        .kind(egui::UiKind::Menu)
        .order(egui::Order::Foreground)
        .fixed_pos(current.pos)
        .default_size([ctx.global_style().spacing.menu_width, 180.0])
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    if current.can_open_thread && ui.button("Open thread").clicked() {
                        open_thread.set(true);
                    }
                    if current.can_open_thread {
                        let label = if current.followed {
                            "Unfollow thread"
                        } else {
                            "Follow thread"
                        };
                        if ui
                            .add_enabled(!current.follow_pending, egui::Button::new(label))
                            .clicked()
                        {
                            follow.set(Some(!current.followed));
                        }
                    }
                    if current.can_edit && ui.button("Edit message").clicked() {
                        edit_message.set(true);
                    }
                    if ui.button("Add reaction").clicked() {
                        add_reaction.set(true);
                    }
                    let copy_label = if current.copy_text.is_some() {
                        "Copy"
                    } else {
                        "Copy message"
                    };
                    if ui.button(copy_label).clicked() {
                        copy_text.set(true);
                    }
                    if current.links.len() == 1 {
                        if ui.button("Copy link").clicked() {
                            copy_link = current.links.first().cloned();
                        }
                    } else if !current.links.is_empty() {
                        ui.menu_button("Copy link", |ui| {
                            for link in &current.links {
                                if ui.button(menu_label(link)).on_hover_text(link).clicked() {
                                    copy_link = Some(link.clone());
                                    ui.close();
                                }
                            }
                        });
                    }
                    if current.images.len() == 1 {
                        if ui.button("Copy image").clicked() {
                            copy_image = current.images.first().cloned();
                        }
                    } else if !current.images.is_empty() {
                        ui.menu_button("Copy image", |ui| {
                            for image in &current.images {
                                let name = image.display_name();
                                if ui.button(menu_label(name)).on_hover_text(name).clicked() {
                                    copy_image = Some(image.clone());
                                    ui.close();
                                }
                            }
                        });
                    }
                    let pin_label = if current.pinned {
                        "Unpin message"
                    } else {
                        "Pin message"
                    };
                    if ui.button(pin_label).clicked() {
                        pin.set(true);
                    }
                });
            });
        });

    let click_pos = ctx
        .input(|input| {
            input
                .pointer
                .any_click()
                .then(|| input.pointer.interact_pos())
                .flatten()
        })
        .or_else(|| context_secondary_click(ctx));
    let clicked_outside = !fresh && click_pos.is_some_and(|pos| !area.response.rect.contains(pos));
    let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if open_thread.get() {
        return menu
            .take()
            .map(|menu| ThreadMenuAction::OpenThread(menu.post_id));
    }
    if let Some(following) = follow.get() {
        return menu.take().map(|menu| ThreadMenuAction::SetFollowing {
            thread_id: menu.post_id,
            following,
        });
    }
    if edit_message.get() {
        return menu.take().map(|menu| ThreadMenuAction::EditMessage {
            post_id: menu.post_id,
            channel_id: menu.channel_id,
            message: menu.message,
        });
    }
    if add_reaction.get() {
        return menu
            .take()
            .map(|menu| ThreadMenuAction::AddReaction(menu.post_id));
    }
    if pin.get() {
        return menu.take().map(|menu| ThreadMenuAction::SetPinned {
            channel_id: menu.channel_id,
            post_id: menu.post_id,
            pinned: !menu.pinned,
        });
    }
    if let Some(link) = copy_link {
        ctx.copy_text(link);
        *menu = None;
        return None;
    }
    if let Some(file) = copy_image {
        *menu = None;
        return Some(ThreadMenuAction::CopyImage(file));
    }
    if copy_text.get() {
        if let Some(menu) = menu.take() {
            ctx.copy_text(menu.copy_text.unwrap_or(menu.message));
        }
        return None;
    }
    if clicked_outside || escaped {
        *menu = None;
    }
    None
}

fn menu_label(text: &str) -> String {
    const MAX_CHARS: usize = 64;
    if text.chars().count() <= MAX_CHARS {
        return text.to_owned();
    }
    let mut label = text.chars().take(MAX_CHARS - 1).collect::<String>();
    label.push('…');
    label
}
