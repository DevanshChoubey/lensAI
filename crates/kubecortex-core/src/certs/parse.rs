//! One PEM bundle to the facts the Certificates view shows.

use jiff::Timestamp;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use x509_cert::Certificate as X509;
use x509_cert::der::asn1::UintRef;
use x509_cert::der::oid::ObjectIdentifier;
use x509_cert::der::oid::db::{rfc5912, rfc8410};
use x509_cert::der::{Decode, Reader, SliceReader};
use x509_cert::ext::pkix::SubjectAltName;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::name::Name;
use x509_cert::time::Time;

/// The largest `tls.crt` read: a Secret's data is capped at 1 MiB by the API server (rule D5).
const MAX_BYTES: usize = 1024 * 1024;

/// Why a bundle could not be read. The text never holds certificate content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CertError {
    /// The key is empty or has no PEM certificate in it.
    #[error("tls.crt holds no PEM certificate")]
    NoCertificate,
    /// More than the API server allows in one Secret.
    #[error("tls.crt is larger than 1 MiB")]
    TooLarge,
    /// The PEM or the DER inside it did not decode.
    #[error("tls.crt is not a readable PEM certificate ({0})")]
    Unreadable(String),
    /// A validity date is outside what this app reads.
    #[error("the certificate's {0} date is not a time this app can read")]
    Time(&'static str),
}

/// A name in the Subject Alternative Name extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum San {
    /// A DNS name, as written (a wildcard stays `*.staging.example.com`).
    Dns(String),
    /// An IP address.
    Ip(IpAddr),
    /// A kind this view does not list by name: `email`, `URI`, `directory name`, `other name`,
    /// `registered ID`, `EDI party name`, or `malformed IP address`.
    Other(&'static str),
}

impl San {
    /// The text shown.
    pub fn text(&self) -> String {
        match self {
            Self::Dns(name) => name.clone(),
            Self::Ip(ip) => ip.to_string(),
            Self::Other(kind) => format!("({kind})"),
        }
    }
}

/// A named elliptic curve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EcCurve {
    /// NIST P-256 (`prime256v1`).
    P256,
    /// NIST P-384 (`secp384r1`).
    P384,
    /// NIST P-521 (`secp521r1`).
    P521,
    /// A curve this app does not name, by OID.
    Other(String),
}

/// The type of the public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyKind {
    /// RSA with this modulus length in bits.
    Rsa {
        /// The modulus length, leading zero bits not counted.
        bits: u32,
    },
    /// An elliptic curve key.
    Ec(EcCurve),
    /// Ed25519.
    Ed25519,
    /// An algorithm this app does not name, by OID.
    Other(String),
}

impl KeyKind {
    /// The text shown, for example `RSA 2048` or `ECDSA P-256`.
    pub fn label(&self) -> String {
        match self {
            Self::Rsa { bits } => format!("RSA {bits}"),
            Self::Ec(EcCurve::P256) => "ECDSA P-256".to_owned(),
            Self::Ec(EcCurve::P384) => "ECDSA P-384".to_owned(),
            Self::Ec(EcCurve::P521) => "ECDSA P-521".to_owned(),
            Self::Ec(EcCurve::Other(oid)) => format!("ECDSA (curve {oid})"),
            Self::Ed25519 => "Ed25519".to_owned(),
            Self::Other(oid) => format!("public key {oid}"),
        }
    }
}

/// The first certificate of a bundle (the leaf, as a TLS Secret orders it) and how many the
/// bundle holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// The subject's common name; `None` when the subject has none (the names are then in the
    /// SANs: RFC 5280 section 4.1.2.6).
    pub subject_cn: Option<String>,
    /// The subject as an RFC 4514 string; empty when the subject is empty.
    pub subject: String,
    /// The Subject Alternative Names in the order written.
    pub sans: Vec<San>,
    /// The issuer's common name, when it has one.
    pub issuer_cn: Option<String>,
    /// The issuer as an RFC 4514 string.
    pub issuer: String,
    /// `notBefore`.
    pub not_before: Timestamp,
    /// `notAfter`.
    pub not_after: Timestamp,
    /// The public key.
    pub key: KeyKind,
    /// How many certificates the PEM bundle holds, the leaf included.
    pub chain_len: usize,
}

fn unreadable(e: impl std::fmt::Display) -> CertError {
    CertError::Unreadable(e.to_string())
}

fn common_name(name: &Name) -> Option<String> {
    match name.common_name() {
        Ok(Some(cn)) => Some(cn.value().into_owned()),
        Ok(None) | Err(_) => None,
    }
}

fn instant(t: Time, which: &'static str) -> Result<Timestamp, CertError> {
    let seconds =
        i64::try_from(t.to_unix_duration().as_secs()).map_err(|_| CertError::Time(which))?;
    Timestamp::from_second(seconds).map_err(|_| CertError::Time(which))
}

fn san_of(name: &GeneralName) -> San {
    match name {
        GeneralName::DnsName(dns) => San::Dns(dns.as_str().to_owned()),
        GeneralName::IpAddress(bytes) => match *bytes.as_bytes() {
            [a, b, c, d] => San::Ip(IpAddr::V4(Ipv4Addr::new(a, b, c, d))),
            ref v6 => <[u8; 16]>::try_from(v6).map_or(San::Other("malformed IP address"), |o| {
                San::Ip(IpAddr::V6(Ipv6Addr::from(o)))
            }),
        },
        GeneralName::Rfc822Name(_) => San::Other("email"),
        GeneralName::UniformResourceIdentifier(_) => San::Other("URI"),
        GeneralName::DirectoryName(_) => San::Other("directory name"),
        GeneralName::OtherName(_) => San::Other("other name"),
        GeneralName::RegisteredId(_) => San::Other("registered ID"),
        GeneralName::EdiPartyName(_) => San::Other("EDI party name"),
    }
}

/// The modulus length of an RSA `RSAPublicKey` (RFC 8017 appendix A.1.1): a SEQUENCE of the
/// modulus and the exponent. Read with `der`, never from the byte length of the whole key.
fn rsa_bits(public_key: &[u8]) -> Result<u32, CertError> {
    let mut reader = SliceReader::new(public_key).map_err(unreadable)?;
    let modulus = reader
        .sequence(|r| {
            let n = UintRef::decode(r)?;
            UintRef::decode(r)?;
            Ok::<_, x509_cert::der::Error>(n.as_bytes().to_vec())
        })
        .map_err(unreadable)?;
    let first = modulus
        .first()
        .copied()
        .ok_or_else(|| unreadable("empty RSA modulus"))?;
    let bytes = u32::try_from(modulus.len()).map_err(unreadable)?;
    Ok((bytes - 1) * 8 + (8 - first.leading_zeros()))
}

fn key_of(cert: &X509) -> Result<KeyKind, CertError> {
    let spki = cert.tbs_certificate().subject_public_key_info();
    let oid = &spki.algorithm.oid;
    if *oid == rfc5912::RSA_ENCRYPTION {
        let bits = rsa_bits(spki.subject_public_key.raw_bytes())?;
        return Ok(KeyKind::Rsa { bits });
    }
    if *oid == rfc5912::ID_EC_PUBLIC_KEY {
        let curve = spki
            .algorithm
            .parameters
            .as_ref()
            .and_then(|p| p.decode_as::<ObjectIdentifier>().ok());
        return Ok(KeyKind::Ec(match curve {
            Some(c) if c == rfc5912::SECP_256_R_1 => EcCurve::P256,
            Some(c) if c == rfc5912::SECP_384_R_1 => EcCurve::P384,
            Some(c) if c == rfc5912::SECP_521_R_1 => EcCurve::P521,
            Some(c) => EcCurve::Other(c.to_string()),
            None => EcCurve::Other("not named".to_owned()),
        }));
    }
    if *oid == rfc8410::ID_ED_25519 {
        return Ok(KeyKind::Ed25519);
    }
    Ok(KeyKind::Other(oid.to_string()))
}

/// Reads the first certificate of a PEM bundle. Untrusted input: bounded, never panics, and an
/// error names what failed without quoting the bytes.
///
/// # Errors
///
/// [`CertError`]: no PEM certificate, too large, an undecodable PEM or DER, or a date this app
/// cannot read.
pub fn parse_pem(bytes: &[u8]) -> Result<Certificate, CertError> {
    if bytes.len() > MAX_BYTES {
        return Err(CertError::TooLarge);
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(CertError::NoCertificate);
    }
    let chain = X509::load_pem_chain(bytes).map_err(unreadable)?;
    let leaf = chain.first().ok_or(CertError::NoCertificate)?;
    let tbs = leaf.tbs_certificate();
    let sans = match tbs.get_extension::<SubjectAltName>().map_err(unreadable)? {
        Some((_critical, SubjectAltName(names))) => names.iter().map(san_of).collect(),
        None => Vec::new(),
    };
    Ok(Certificate {
        subject_cn: common_name(tbs.subject()),
        subject: tbs.subject().to_string(),
        sans,
        issuer_cn: common_name(tbs.issuer()),
        issuer: tbs.issuer().to_string(),
        not_before: instant(tbs.validity().not_before, "notBefore")?,
        not_after: instant(tbs.validity().not_after, "notAfter")?,
        key: key_of(leaf)?,
        chain_len: chain.len(),
    })
}

impl Certificate {
    /// `notBefore` as a UTC date, `2026-10-17`.
    pub fn not_before_day(&self) -> String {
        day(self.not_before)
    }

    /// `notAfter` as a UTC date, `2027-01-22`.
    pub fn not_after_day(&self) -> String {
        day(self.not_after)
    }
}

fn day(t: Timestamp) -> String {
    jiff::tz::Offset::UTC.to_datetime(t).date().to_string()
}
