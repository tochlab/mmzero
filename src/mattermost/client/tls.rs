use std::sync::{Arc, Mutex};

use rustls::CertificateError;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{WebPkiServerVerifier, verify_server_name};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};

use crate::certificates::{CertificateInfo, TrustedCertificate, UntrustedCertificate};

use super::{ApiError, lock_unpoisoned};

#[derive(Clone)]
pub(super) struct ClientTls {
    pub(super) config: ClientConfig,
    captured: Arc<Mutex<Option<UntrustedCertificate>>>,
    origin: String,
    pin: Arc<Mutex<Option<TrustedCertificate>>>,
}

impl ClientTls {
    pub(super) fn new(
        origin: &str,
        trusted: Option<&TrustedCertificate>,
    ) -> Result<Self, ApiError> {
        let provider = Arc::new(crypto_provider());
        let mut roots = RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        let _ = roots.add_parsable_certificates(native.certs);
        let inner = if roots.is_empty() {
            None
        } else {
            Some(
                WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                    .build()
                    .map_err(|error| {
                        ApiError::Internal(format!(
                            "could not initialize the system certificate store: {error}"
                        ))
                    })?,
            )
        };
        let supported = provider.signature_verification_algorithms;
        let captured = Arc::new(Mutex::new(None));
        let pin = Arc::new(Mutex::new(trusted.cloned()));
        let verifier = Arc::new(PinnedCertVerifier {
            inner,
            supported,
            origin: origin.to_owned(),
            previous: pin.clone(),
            captured: captured.clone(),
        });
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|error| {
                ApiError::Internal(format!("could not initialize TLS settings: {error}"))
            })?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        Ok(Self {
            config,
            captured,
            origin: origin.to_owned(),
            pin,
        })
    }

    pub(super) fn take_untrusted_certificate(&self) -> Option<UntrustedCertificate> {
        lock_unpoisoned(&self.captured).take()
    }

    pub(super) fn set_trusted_certificate(&self, certificate: &TrustedCertificate) -> bool {
        if certificate.origin != self.origin {
            return false;
        }
        *lock_unpoisoned(&self.pin) = Some(certificate.clone());
        true
    }

    pub(super) fn clear_trusted_certificate(&self, origin: &str) -> bool {
        if origin != self.origin {
            return false;
        }
        lock_unpoisoned(&self.pin).take().is_some()
    }
}

#[allow(deprecated)]
fn crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn verify_self_signature(
    end_entity: &CertificateDer<'_>,
    supported: &WebPkiSupportedAlgorithms,
) -> bool {
    let Some(parts) = crate::certificates::self_signature(end_entity) else {
        return false;
    };
    supported.all.iter().any(|algorithm| {
        algorithm.signature_alg_id().as_ref() == parts.signature_algorithm
            && algorithm.public_key_alg_id().as_ref() == parts.public_key_algorithm
            && algorithm
                .verify_signature(parts.public_key, parts.tbs, parts.signature)
                .is_ok()
    })
}

#[derive(Debug)]
struct PinnedCertVerifier {
    inner: Option<Arc<WebPkiServerVerifier>>,
    supported: WebPkiSupportedAlgorithms,
    origin: String,
    previous: Arc<Mutex<Option<TrustedCertificate>>>,
    captured: Arc<Mutex<Option<UntrustedCertificate>>>,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let chain_error = match self.inner.as_ref() {
            Some(inner) => match inner.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ) {
                Ok(verified) => return Ok(verified),
                Err(error) => error,
            },
            None => Error::InvalidCertificate(CertificateError::UnknownIssuer),
        };
        let info = match chain_error {
            Error::InvalidCertificate(CertificateError::UnknownIssuer) => {
                CertificateInfo::from_der(end_entity)
                    .ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))?
            }
            Error::InvalidCertificate(CertificateError::Other(_)) => {
                let Some(info) = CertificateInfo::from_der(end_entity) else {
                    return Err(Error::InvalidCertificate(CertificateError::BadEncoding));
                };
                if info.issuer != info.subject {
                    return Err(Error::InvalidCertificate(CertificateError::UnknownIssuer));
                }
                info
            }
            other => return Err(other),
        };
        if info.issuer == info.subject && !verify_self_signature(end_entity, &self.supported) {
            return Err(Error::InvalidCertificate(CertificateError::BadSignature));
        }
        let now_seconds = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
        if !info.is_valid_at(now_seconds) {
            let error = if now_seconds < info.not_before {
                CertificateError::NotValidYet
            } else {
                CertificateError::Expired
            };
            return Err(Error::InvalidCertificate(error));
        }
        let parsed = ParsedCertificate::try_from(end_entity)?;
        verify_server_name(&parsed, server_name)?;
        let previous = lock_unpoisoned(&self.previous).clone();
        if previous
            .as_ref()
            .is_some_and(|certificate| certificate.matches(&self.origin, &info.fingerprint))
        {
            return Ok(ServerCertVerified::assertion());
        }
        *lock_unpoisoned(&self.captured) = Some(UntrustedCertificate {
            origin: self.origin.clone(),
            info,
            previous,
        });
        Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.supported)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.supported)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.supported.supported_schemes()
    }
}

#[cfg(test)]
#[path = "../../tests/mattermost/client/tls.rs"]
mod tests;
