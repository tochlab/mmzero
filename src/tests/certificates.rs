use super::*;
use rustls::pki_types::{CertificateDer, pem::PemObject};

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

fn test_cert_der() -> CertificateDer<'static> {
    CertificateDer::from_pem_slice(TEST_CERT_PEM).unwrap()
}

#[test]
fn parses_certificate_details_and_fingerprint() {
    let der = test_cert_der();
    let info = CertificateInfo::from_der(&der).unwrap();
    assert_eq!(
        info.subject,
        "C=US, O=Example Corp, OU=IT, CN=chat.example.org, emailAddress=admin@example.org"
    );
    assert_eq!(info.issuer, info.subject);
    assert_eq!(
        info.fingerprint,
        "3d71c03f53f434ff2c9d08258eeb096315b5dd248f09a9bb5b31a51e8dfd6d56"
    );
    assert_eq!(
        info.formatted_fingerprint(),
        "3D:71:C0:3F:53:F4:34:FF:2C:9D:08:25:8E:EB:09:63:15:B5:DD:24:8F:09:A9:BB:5B:31:A5:1E:8D:FD:6D:56"
    );
    assert_eq!(info.not_before, 1_797_431_539);
    assert_eq!(info.not_after, 4_389_431_539);
    assert!(info.is_valid_at(1_900_000_000));
    assert!(!info.is_valid_at(1_000_000_000));
    assert!(!info.is_valid_at(5_000_000_000));
}

#[test]
fn rejects_truncated_or_malformed_certificates() {
    let der = test_cert_der();
    assert!(CertificateInfo::from_der(&der[..der.len() - 1]).is_none());
    assert!(CertificateInfo::from_der(&der[..20]).is_none());
    assert!(CertificateInfo::from_der(&[]).is_none());
    assert!(CertificateInfo::from_der(&[0x30, 0x00]).is_none());
}

#[test]
fn origins_are_scoped_to_scheme_host_and_port() {
    let url = Url::parse("https://Chat.Example.org:443/mattermost/hermes/").unwrap();
    assert_eq!(certificate_origin(&url), "https://chat.example.org");
    let url = Url::parse("https://chat.example.org:8443/").unwrap();
    assert_eq!(certificate_origin(&url), "https://chat.example.org:8443");
    let url = Url::parse("http://chat.example.org/").unwrap();
    assert_eq!(certificate_origin(&url), "http://chat.example.org");
}

#[test]
fn trusted_certificates_normalize_and_match_by_origin_and_fingerprint() {
    let info = CertificateInfo::from_der(&test_cert_der()).unwrap();
    let trusted = TrustedCertificate {
        origin: " https://chat.example.org ".to_owned(),
        fingerprint: info.fingerprint.to_ascii_uppercase(),
        subject: info.subject.clone(),
        issuer: info.issuer.clone(),
        not_before: info.not_before,
        not_after: info.not_after,
    }
    .normalized()
    .unwrap();
    assert_eq!(trusted.origin, "https://chat.example.org");
    assert_eq!(trusted.fingerprint, info.fingerprint);
    assert!(trusted.matches("https://chat.example.org", &info.fingerprint));
    assert!(!trusted.matches("https://other.example.org", &info.fingerprint));

    let mut list = vec![trusted.clone()];
    let mut replacement = trusted.clone();
    replacement.subject = "CN=new".to_owned();
    TrustedCertificate::upsert(&mut list, replacement);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].subject, "CN=new");

    let mut invalid = trusted;
    invalid.fingerprint = "not-a-fingerprint".to_owned();
    assert!(invalid.normalized().is_none());
}
