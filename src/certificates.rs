use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use url::Url;

const MAX_NAME_CHARS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateInfo {
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
}

impl CertificateInfo {
    pub fn from_der(der: &[u8]) -> Option<Self> {
        let details = parse_details(der)?;
        let digest = ring::digest::digest(&ring::digest::SHA256, der);
        Some(Self {
            fingerprint: hex_lower(digest.as_ref()),
            subject: sanitize_text(&details.subject),
            issuer: sanitize_text(&details.issuer),
            not_before: details.not_before,
            not_after: details.not_after,
        })
    }

    pub fn is_valid_at(&self, timestamp: i64) -> bool {
        self.not_before <= timestamp && timestamp <= self.not_after
    }

    pub fn formatted_fingerprint(&self) -> String {
        format_fingerprint_hex(&self.fingerprint)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedCertificate {
    pub origin: String,
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
}

impl TrustedCertificate {
    pub fn normalized(mut self) -> Option<Self> {
        self.origin = self.origin.trim().to_owned();
        self.fingerprint = self.fingerprint.trim().to_ascii_lowercase();
        self.subject = sanitize_text(&self.subject);
        self.issuer = sanitize_text(&self.issuer);
        if self.origin.is_empty()
            || !self.fingerprint.is_ascii()
            || self.fingerprint.len() != 64
            || !self
                .fingerprint
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || self.not_before > self.not_after
        {
            return None;
        }
        Some(self)
    }

    pub fn matches(&self, origin: &str, fingerprint: &str) -> bool {
        self.origin == origin && self.fingerprint.eq_ignore_ascii_case(fingerprint)
    }

    pub fn upsert(list: &mut Vec<Self>, entry: Self) {
        if let Some(existing) = list.iter_mut().find(|item| item.origin == entry.origin) {
            *existing = entry;
        } else {
            list.push(entry);
        }
    }

    pub fn formatted_fingerprint(&self) -> String {
        format_fingerprint_hex(&self.fingerprint)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedCertificate {
    pub origin: String,
    pub info: CertificateInfo,
    pub previous: Option<TrustedCertificate>,
}

impl UntrustedCertificate {
    pub fn trusted(&self) -> TrustedCertificate {
        TrustedCertificate {
            origin: self.origin.clone(),
            fingerprint: self.info.fingerprint.clone(),
            subject: self.info.subject.clone(),
            issuer: self.info.issuer.clone(),
            not_before: self.info.not_before,
            not_after: self.info.not_after,
        }
    }
}

pub fn certificate_origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

pub fn format_fingerprint_hex(fingerprint: &str) -> String {
    let bytes = fingerprint.as_bytes();
    if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return fingerprint.to_owned();
    }
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let pair = std::str::from_utf8(pair).unwrap_or_default();
            pair.to_ascii_uppercase()
        })
        .collect::<Vec<_>>()
        .join(":")
}

pub fn format_timestamp(timestamp: i64) -> String {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|value| value.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| timestamp.to_string())
}

fn sanitize_text(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(MAX_NAME_CHARS)
        .collect()
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

struct Details {
    subject: String,
    issuer: String,
    not_before: i64,
    not_after: i64,
}

struct Tlv<'a> {
    tag: u8,
    value: &'a [u8],
    rest: &'a [u8],
}

fn read_tlv(input: &[u8]) -> Option<Tlv<'_>> {
    let (&tag, rest) = input.split_first()?;
    if tag & 0x1f == 0x1f {
        return None;
    }
    let (&length_byte, mut rest) = rest.split_first()?;
    let length = if length_byte & 0x80 == 0 {
        usize::from(length_byte)
    } else {
        let count = usize::from(length_byte & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let mut length = 0usize;
        for &byte in &rest[..count] {
            length = length.checked_mul(256)?.checked_add(usize::from(byte))?;
        }
        if length < 128 || rest[0] == 0 {
            return None;
        }
        rest = &rest[count..];
        length
    };
    if rest.len() < length {
        return None;
    }
    let (value, rest) = rest.split_at(length);
    Some(Tlv { tag, value, rest })
}

fn parse_details(der: &[u8]) -> Option<Details> {
    let outer = read_tlv(der)?;
    if outer.tag != 0x30 || !outer.rest.is_empty() {
        return None;
    }
    let tbs = read_tlv(outer.value)?;
    if tbs.tag != 0x30 {
        return None;
    }
    let signature_algorithm = read_tlv(tbs.rest)?;
    if signature_algorithm.tag != 0x30 {
        return None;
    }
    let signature = read_tlv(signature_algorithm.rest)?;
    if signature.tag != 0x03 || !signature.rest.is_empty() {
        return None;
    }

    let mut fields = tbs.value;
    let first = read_tlv(fields)?;
    if first.tag == 0xa0 {
        let version = read_tlv(first.value)?;
        if version.tag != 0x02 || !version.rest.is_empty() {
            return None;
        }
        fields = first.rest;
    }
    let serial = read_tlv(fields)?;
    if serial.tag != 0x02 {
        return None;
    }
    let tbs_signature_algorithm = read_tlv(serial.rest)?;
    if tbs_signature_algorithm.tag != 0x30 {
        return None;
    }
    let issuer = read_tlv(tbs_signature_algorithm.rest)?;
    if issuer.tag != 0x30 {
        return None;
    }
    let validity = read_tlv(issuer.rest)?;
    if validity.tag != 0x30 {
        return None;
    }
    let subject = read_tlv(validity.rest)?;
    if subject.tag != 0x30 {
        return None;
    }
    let spki = read_tlv(subject.rest)?;
    if spki.tag != 0x30 {
        return None;
    }

    let not_before_tlv = read_tlv(validity.value)?;
    let not_after_tlv = read_tlv(not_before_tlv.rest)?;
    if !not_after_tlv.rest.is_empty() {
        return None;
    }
    let not_before = parse_time(not_before_tlv.tag, not_before_tlv.value)?;
    let not_after = parse_time(not_after_tlv.tag, not_after_tlv.value)?;
    if not_before > not_after {
        return None;
    }
    let issuer = parse_name(issuer.value)?;
    let subject = parse_name(subject.value)?;
    Some(Details {
        subject,
        issuer,
        not_before,
        not_after,
    })
}

fn parse_time(tag: u8, value: &[u8]) -> Option<i64> {
    let (year, digits) = match tag {
        0x17 => {
            if value.len() != 13 || value[12] != b'Z' {
                return None;
            }
            let year = parse_number(&value[0..2])?;
            let year = if year >= 50 { 1900 + year } else { 2000 + year };
            (i32::try_from(year).ok()?, &value[2..12])
        }
        0x18 => {
            if value.len() != 15 || value[14] != b'Z' {
                return None;
            }
            (
                i32::try_from(parse_number(&value[0..4])?).ok()?,
                &value[4..14],
            )
        }
        _ => return None,
    };
    let month = parse_number(&digits[0..2])?;
    let day = parse_number(&digits[2..4])?;
    let hour = parse_number(&digits[4..6])?;
    let minute = parse_number(&digits[6..8])?;
    let second = parse_number(&digits[8..10])?;
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    Some(
        date.and_hms_opt(hour, minute, second)?
            .and_utc()
            .timestamp(),
    )
}

fn parse_number(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    bytes.iter().try_fold(0u32, |value, &byte| {
        value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))
    })
}

fn parse_name(value: &[u8]) -> Option<String> {
    let mut parts = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        let rdn = read_tlv(rest)?;
        if rdn.tag != 0x31 {
            return None;
        }
        rest = rdn.rest;
        let mut values = rdn.value;
        while !values.is_empty() {
            let attribute = read_tlv(values)?;
            if attribute.tag != 0x30 {
                return None;
            }
            values = attribute.rest;
            let oid = read_tlv(attribute.value)?;
            if oid.tag != 0x06 {
                return None;
            }
            let value = read_tlv(oid.rest)?;
            if !value.rest.is_empty() {
                return None;
            }
            let label = oid_label(oid.value)?;
            let text = decode_directory_string(value.tag, value.value)?;
            parts.push(format!("{label}={text}"));
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join(", "))
}

fn oid_label(bytes: &[u8]) -> Option<String> {
    let oid = decode_oid(bytes)?;
    let label = match oid.as_str() {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "serialNumber",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "street",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "title",
        "1.2.840.113549.1.9.1" => "emailAddress",
        _ => return Some(oid),
    };
    Some(label.to_owned())
}

fn decode_oid(bytes: &[u8]) -> Option<String> {
    let (&first, rest) = bytes.split_first()?;
    let (first_arc, second_arc) = if first < 40 {
        (0u64, u64::from(first))
    } else if first < 80 {
        (1u64, u64::from(first - 40))
    } else {
        (2u64, u64::from(first - 80))
    };
    let mut arcs = vec![first_arc, second_arc];
    let mut current = 0u64;
    let mut in_arc = false;
    for &byte in rest {
        current = current
            .checked_mul(128)?
            .checked_add(u64::from(byte & 0x7f))?;
        if byte & 0x80 == 0 {
            arcs.push(current);
            current = 0;
            in_arc = false;
        } else {
            in_arc = true;
        }
    }
    if in_arc {
        return None;
    }
    Some(
        arcs.iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join("."),
    )
}

fn decode_directory_string(tag: u8, bytes: &[u8]) -> Option<String> {
    match tag {
        0x0c | 0x12 | 0x13 | 0x16 | 0x1a => Some(String::from_utf8_lossy(bytes).into_owned()),
        0x14 => Some(bytes.iter().map(|&byte| char::from(byte)).collect()),
        0x1e => {
            if !bytes.len().is_multiple_of(2) {
                return None;
            }
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| u16::from_be_bytes(*chunk));
            char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .ok()
        }
        0x1c => {
            if !bytes.len().is_multiple_of(4) {
                return None;
            }
            let mut output = String::new();
            for chunk in bytes.as_chunks::<4>().0 {
                let value = u32::from_be_bytes(*chunk);
                output.push(char::from_u32(value)?);
            }
            Some(output)
        }
        _ => {
            let preview = &bytes[..bytes.len().min(64)];
            Some(format!("#{}", hex_lower(preview)))
        }
    }
}

#[cfg(test)]
mod tests {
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
}
