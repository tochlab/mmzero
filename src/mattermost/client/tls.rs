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
mod tests {
    use std::time::Duration;

    use rustls::pki_types::pem::PemObject;

    use super::*;

    const TEST_CERT_PEM: &[u8] = b"-----BEGIN CERTIFICATE-----
MIICgjCCAimgAwIBAgIUMloee08lKyUmLPsHFl2eHhg5h/YwCgYIKoZIzj0EAwIw
bjELMAkGA1UEBhMCVVMxFTATBgNVBAoMDEV4YW1wbGUgQ29ycDELMAkGA1UECwwC
SVQxGTAXBgNVBAMMEGNoYXQuZXhhbXBsZS5vcmcxIDAeBgkqhkiG9w0BCQEWEWFk
bWluQGV4YW1wbGUub3JnMCAXDTI2MTIxNjE0MzIxOVoYDzIxMDkwMjA0MTQzMjE5
WjBuMQswCQYDVQQGEwJVUzEVMBMGA1UECgwMRXhhbXBsZSBDb3JwMQswCQYDVQQL
DAJJVDEZMBcGA1UEAwwQY2hhdC5leGFtcGxlLm9yZzEgMB4GCSqGSIb3DQEJARYR
YWRtaW5AZXhhbXBsZS5vcmcwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASFGcq4
ymzhldAU/8tcsYA40S7+HKXq5hKQRrW6/AvT/WZL2dPts/GJnH+x0j3lKMdN2ze2
EzhXYrI2XFY+dHUjo4GiMIGfMB0GA1UdDgQWBBQYHgmnqQtUbT4vEmjibVELkAO4
3TAfBgNVHSMEGDAWgBQYHgmnqQtUbT4vEmjibVELkAO43TAqBgNVHREEIzAhghBj
aGF0LmV4YW1wbGUub3Jngg0qLmV4YW1wbGUub3JnMAwGA1UdEwEB/wQCMAAwDgYD
VR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMBMAoGCCqGSM49BAMCA0cA
MEQCIEST/3mldPk8SGUVe+VVdrnVqOtrG2eiI+qocMUkUwZHAiADvQwoVlLNcpjA
QA6r17YhAdFYPeXo2G9e1PVS2VdkjQ==
-----END CERTIFICATE-----
";

    const TEST_CA_CERT_PEM: &[u8] = b"-----BEGIN CERTIFICATE-----
MIIB4zCCAYmgAwIBAgIUVoaNKYmOJ8IC/mileHokXqbd3xMwCgYIKoZIzj0EAwIw
ITEfMB0GA1UEAwwWc2VsZnNpZ25lZC5leGFtcGxlLm9yZzAgFw0yNjEyMTYxNDM4
MjVaGA8yMTA5MDIwNDE0MzgyNVowITEfMB0GA1UEAwwWc2VsZnNpZ25lZC5leGFt
cGxlLm9yZzBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABBT6a4kTWfqAfbinHlXx
DZn4X7d3J4RwGtl1/w/UjJjbFXkiyl6MQ2qCmCl6oul8UhRNr2RvNrxNf/ZnIlET
7lqjgZwwgZkwHQYDVR0OBBYEFGM8uBDXO0v9b1q5llR7H8je8he/MB8GA1UdIwQY
MBaAFGM8uBDXO0v9b1q5llR7H8je8he/MCEGA1UdEQQaMBiCFnNlbGZzaWduZWQu
ZXhhbXBsZS5vcmcwDwYDVR0TAQH/BAUwAwEB/zAOBgNVHQ8BAf8EBAMCB4AwEwYD
VR0lBAwwCgYIKwYBBQUHAwEwCgYIKoZIzj0EAwIDSAAwRQIgWXZybxUelP/qrrO2
Q1Iy6iiONB0L1OyRlu9CKTMQei8CIQDg5tDj5BcPUnOpg4eua20nspahIZQr+47B
nGR81LtDbw==
-----END CERTIFICATE-----
";

    const NOW: u64 = 1_900_000_000;

    fn test_cert_der() -> CertificateDer<'static> {
        CertificateDer::from_pem_slice(TEST_CERT_PEM).unwrap()
    }

    fn test_ca_cert_der() -> CertificateDer<'static> {
        CertificateDer::from_pem_slice(TEST_CA_CERT_PEM).unwrap()
    }

    fn verifier_for(origin: &str, trusted: Option<&TrustedCertificate>) -> PinnedCertVerifier {
        let provider = Arc::new(crypto_provider());
        let captured = Arc::new(Mutex::new(None));
        let supported = provider.signature_verification_algorithms;
        PinnedCertVerifier {
            inner: None,
            supported,
            origin: origin.to_owned(),
            previous: Arc::new(Mutex::new(trusted.cloned())),
            captured,
        }
    }

    fn server_name(name: &str) -> ServerName<'static> {
        ServerName::try_from(name.to_owned()).unwrap()
    }

    fn verify_der(
        verifier: &PinnedCertVerifier,
        der: &CertificateDer<'_>,
        name: &str,
        now: u64,
    ) -> Result<ServerCertVerified, Error> {
        verifier.verify_server_cert(
            der,
            &[],
            &server_name(name),
            &[],
            UnixTime::since_unix_epoch(Duration::from_secs(now)),
        )
    }

    fn verify(
        verifier: &PinnedCertVerifier,
        name: &str,
        now: u64,
    ) -> Result<ServerCertVerified, Error> {
        verify_der(verifier, &test_cert_der(), name, now)
    }

    #[test]
    fn unknown_certificate_is_captured_for_confirmation() {
        let verifier = verifier_for("https://chat.example.org", None);
        let error = verify(&verifier, "chat.example.org", NOW).unwrap_err();
        assert!(matches!(
            error,
            Error::InvalidCertificate(CertificateError::UnknownIssuer)
        ));
        let captured = lock_unpoisoned(&verifier.captured).take().unwrap();
        assert_eq!(captured.origin, "https://chat.example.org");
        assert_eq!(
            captured.info.fingerprint,
            "3d71c03f53f434ff2c9d08258eeb096315b5dd248f09a9bb5b31a51e8dfd6d56"
        );
        assert!(captured.previous.is_none());
    }

    #[test]
    fn accepted_fingerprint_is_trusted_only_for_matching_certificate() {
        let info = CertificateInfo::from_der(&test_cert_der()).unwrap();
        let trusted = TrustedCertificate {
            origin: "https://chat.example.org".to_owned(),
            fingerprint: info.fingerprint.clone(),
            subject: info.subject.clone(),
            issuer: info.issuer.clone(),
            not_before: info.not_before,
            not_after: info.not_after,
        };
        let verifier = verifier_for("https://chat.example.org", Some(&trusted));
        assert!(verify(&verifier, "chat.example.org", NOW).is_ok());
        assert!(lock_unpoisoned(&verifier.captured).is_none());

        let mut changed = trusted.clone();
        changed.fingerprint = "0".repeat(64);
        let changed = verifier_for("https://chat.example.org", Some(&changed));
        assert!(matches!(
            verify(&changed, "chat.example.org", NOW),
            Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
        ));
        let captured = lock_unpoisoned(&changed.captured).take().unwrap();
        assert_eq!(captured.previous.unwrap().fingerprint, "0".repeat(64));

        *lock_unpoisoned(&changed.previous) = Some(trusted.clone());
        assert!(verify(&changed, "chat.example.org", NOW).is_ok());
        assert!(lock_unpoisoned(&changed.captured).is_none());

        let tls = ClientTls::new("https://chat.example.org", Some(&trusted)).unwrap();
        assert!(!tls.clear_trusted_certificate("https://other.example.org"));
        assert!(tls.clear_trusted_certificate("https://chat.example.org"));
        assert!(!tls.clear_trusted_certificate("https://chat.example.org"));
    }

    #[test]
    fn self_signed_ca_certificate_is_also_captured_for_confirmation() {
        let provider = Arc::new(crypto_provider());
        let mut roots = RootCertStore::empty();
        roots.add(test_cert_der()).unwrap();
        let inner = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .unwrap();
        let captured = Arc::new(Mutex::new(None));
        let verifier = PinnedCertVerifier {
            inner: Some(inner),
            supported: provider.signature_verification_algorithms,
            origin: "https://selfsigned.example.org".to_owned(),
            previous: Arc::new(Mutex::new(None)),
            captured,
        };
        assert!(
            verify_der(
                &verifier,
                &test_ca_cert_der(),
                "selfsigned.example.org",
                NOW
            )
            .is_err()
        );
        let captured = lock_unpoisoned(&verifier.captured).take().unwrap();
        assert_eq!(
            captured.info.fingerprint,
            "9587be5ac1312de0633a95a9aad8cd1b69ad103ab1ea3bd998e2ff0ff7732891"
        );
    }

    #[test]
    fn expired_wrong_name_and_malformed_certificates_are_not_offered() {
        let verifier = verifier_for("https://chat.example.org", None);
        assert!(matches!(
            verify(&verifier, "chat.example.org", 5_000_000_000),
            Err(Error::InvalidCertificate(CertificateError::Expired))
        ));
        assert!(matches!(
            verify(&verifier, "chat.example.org", 1_000_000_000),
            Err(Error::InvalidCertificate(CertificateError::NotValidYet))
        ));
        assert!(matches!(
            verify(&verifier, "wrong.example.net", NOW),
            Err(Error::InvalidCertificate(_))
        ));
        assert!(lock_unpoisoned(&verifier.captured).is_none());
    }
}
