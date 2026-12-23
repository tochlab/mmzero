pub(super) struct SidePanelConfig<'a> {
    pub id: &'a str,
    pub width: f32,
    pub title: &'a str,
    pub loading: bool,
    pub failed: bool,
    pub empty: bool,
    pub loading_text: &'a str,
    pub error_text: &'a str,
    pub empty_text: &'a str,
}

#[derive(Default)]
pub(super) struct SidePanelOutcome {
    pub close: bool,
    pub retry: bool,
}

pub(super) fn show_side_panel(
    ui: &mut egui::Ui,
    config: SidePanelConfig<'_>,
    header_extra: impl FnOnce(&mut egui::Ui),
    content: impl FnOnce(&mut egui::Ui),
) -> SidePanelOutcome {
    let mut outcome = SidePanelOutcome::default();
    egui::Panel::right(config.id)
        .resizable(false)
        .default_size(config.width)
        .min_size(config.width)
        .max_size(config.width)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(config.title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        outcome.close = true;
                    }
                    header_extra(ui);
                });
            });
            ui.separator();
            if config.loading && config.empty {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak(config.loading_text);
                });
                return;
            }
            if config.failed {
                ui.colored_label(ui.visuals().error_fg_color, config.error_text);
                if ui.button("Retry").clicked() {
                    outcome.retry = true;
                }
                if config.empty {
                    return;
                }
            }
            if config.empty {
                ui.weak(config.empty_text);
                return;
            }
            content(ui);
        });
    outcome
}
