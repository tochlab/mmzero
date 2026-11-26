use eframe::egui;

use crate::ui;

use super::App;

const AFFILIATION_NOTICE: &str = "mmzero is an independent, unofficial client and is not a Mattermost product. It is not affiliated with, endorsed by, or sponsored by Mattermost, Inc. Mattermost is a trademark of Mattermost, Inc. and is used only to describe compatibility.";

impl App {
    pub(super) fn show_about(&mut self, ctx: &egui::Context) {
        if !self.overlays.about_open {
            return;
        }
        let mut open = true;
        let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 480.0);
        let modal = egui::Modal::new(egui::Id::unique("about-modal")).show(ctx, |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            if ui::modal_header(ui, "About mmzero") {
                open = false;
            }
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.add_space(8.0);
            ui.label(AFFILIATION_NOTICE);
            ui.add_space(8.0);
            ui.label("mmzero is free software distributed under the MIT License.");
            ui.label(
                "Third-party components and their licenses are listed in \
                 THIRD-PARTY-NOTICES.txt, which is shipped with release packages.",
            );
            ui.add_space(8.0);
            ui.small("The window and tray icons are original designs, not the Mattermost logo.");
        });
        if !open || modal.should_close() {
            open = false;
        }
        self.overlays.about_open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affiliation_notice_disclaims_connection_to_the_vendor() {
        assert!(AFFILIATION_NOTICE.contains("independent"));
        assert!(AFFILIATION_NOTICE.contains("not affiliated"));
        assert!(AFFILIATION_NOTICE.contains("not a Mattermost product"));
        assert!(AFFILIATION_NOTICE.contains("Mattermost, Inc."));
        assert!(AFFILIATION_NOTICE.contains("trademark"));
    }
}
