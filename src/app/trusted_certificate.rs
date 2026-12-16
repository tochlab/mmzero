use crate::certificates::{TrustedCertificate, UntrustedCertificate, format_timestamp};
use crate::ui;

use super::{App, SessionEnd};

impl App {
    fn certificate_is_stored(&self, certificate: &UntrustedCertificate) -> bool {
        self.settings
            .trusted_certificates
            .iter()
            .any(|stored| stored.matches(&certificate.origin, &certificate.info.fingerprint))
    }

    pub(super) fn poll_untrusted_certificate(&mut self) {
        if self.state.api.is_none() || self.overlays.untrusted_certificate.is_some() {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let Some(certificate) = api.take_untrusted_certificate() else {
            return;
        };
        if self.certificate_is_stored(&certificate) {
            return;
        }
        self.open_untrusted_certificate(certificate);
    }

    pub(super) fn open_untrusted_certificate(&mut self, certificate: UntrustedCertificate) {
        if self.certificate_is_stored(&certificate) || self.overlays.untrusted_certificate.is_some()
        {
            return;
        }
        self.overlays.untrusted_certificate = Some(certificate);
        self.overlays.settings_open = false;
        self.overlays.about_open = false;
        self.state
            .set_status("Server certificate requires confirmation");
        self.events.ctx.request_repaint();
    }

    pub(super) fn show_untrusted_certificate_modal(&mut self, ctx: &egui::Context) {
        let Some(certificate) = self.overlays.untrusted_certificate.clone() else {
            return;
        };
        let mut open = true;
        let mut accept = false;
        let width = (ctx.content_rect().width() - 48.0).clamp(260.0, 520.0);
        let modal = egui::Modal::new(egui::Id::unique("untrusted-certificate-modal")).show(
            ctx,
            |ui| {
                ui.set_min_width(width);
                ui.set_max_width(width);
                if ui::modal_header(ui, "Untrusted server certificate") {
                    open = false;
                }
                ui.label(
                    "mmzero cannot verify that this server is authentic. If you continue, \
                     someone could intercept your connection or steal your password.",
                );
                ui.add_space(8.0);
                ui.label(egui::RichText::new(&certificate.origin).strong());
                if let Some(previous) = certificate.previous.as_ref() {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "This certificate does not match the one you previously accepted for this server.",
                    );
                    ui.label(format!(
                        "Previous SHA-256: {}",
                        previous.formatted_fingerprint()
                    ));
                }
                ui.add_space(6.0);
                ui.label(format!("Subject: {}", certificate.info.subject));
                ui.label(format!("Issuer: {}", certificate.info.issuer));
                ui.label(format!(
                    "Valid: {} — {}",
                    format_timestamp(certificate.info.not_before),
                    format_timestamp(certificate.info.not_after)
                ));
                ui.label("SHA-256 fingerprint:");
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(certificate.info.formatted_fingerprint()).monospace(),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Accept and connect").clicked() {
                        accept = true;
                    }
                    if ui.button("Cancel").clicked() {
                        open = false;
                    }
                });
                ui.add_space(4.0);
                ui.small(
                    "Accepted certificates are remembered for this server and can be removed in Settings.",
                );
            },
        );
        if accept && open && !modal.should_close() {
            self.accept_untrusted_certificate();
            return;
        }
        if !open || modal.should_close() {
            self.reject_untrusted_certificate();
        }
    }

    fn accept_untrusted_certificate(&mut self) {
        let Some(certificate) = self.overlays.untrusted_certificate.take() else {
            return;
        };
        let Some(trusted) = certificate.trusted().normalized() else {
            self.state
                .set_error_status("The server certificate could not be stored");
            return;
        };
        TrustedCertificate::upsert(&mut self.settings.trusted_certificates, trusted.clone());
        self.persist_settings();
        if let Some(api) = self.state.api.clone() {
            if api.trust_certificate(&trusted) {
                self.state.set_status("Server certificate accepted");
                self.start_realtime();
            } else {
                self.state
                    .set_status("Server certificate saved for the next sign-in");
            }
            self.events.ctx.request_repaint();
        } else {
            self.login();
        }
    }

    fn reject_untrusted_certificate(&mut self) {
        if self.overlays.untrusted_certificate.take().is_none() {
            return;
        }
        if self.state.api.is_some() {
            self.end_session(SessionEnd::CertificateRejected);
        } else {
            self.state
                .set_error_status("The server certificate was not accepted");
        }
        self.events.ctx.request_repaint();
    }
}
