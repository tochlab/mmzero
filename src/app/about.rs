use eframe::egui;

use super::App;

const AFFILIATION_NOTICE: &str = "mmzero is an independent, unofficial client and is not a Mattermost product. It is not affiliated with, endorsed by, or sponsored by Mattermost, Inc. Mattermost is a trademark of Mattermost, Inc. and is used only to describe compatibility.";

impl App {
    pub(super) fn show_about(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        let modal = egui::Modal::new(egui::Id::unique("about-modal")).show(ctx, |ui| {
            ui.set_min_width(420.0);
            ui.set_max_width(480.0);
            ui.horizontal(|ui| {
                ui.strong("About mmzero");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        open = false;
                    }
                });
            });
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
        self.about_open = open;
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
