//! Certificates (Wave 39b, feature 8): what the TLS Secrets of a cluster hold, read from the
//! `tls.crt` key only. A certificate is parsed here from PEM with `x509-cert` (owner decision
//! 2026-12-10); the bytes of a Secret are untrusted input (rule D5), so nothing is hand-parsed
//! except the RSA modulus length, read with `der`, and nothing is guessed: a certificate this
//! module cannot read is [`CertStatus::Unsupported`] with the reason, never a date or a name that
//! was not there.
//!
//! `tls.key` is not a field of anything in this module. The backend read ([`TlsSecrets`], IR-15)
//! keeps the bytes of `tls.crt` and nothing else of the Secret's data.
//!
//! The 30-day window is the one the SRE detector `CertificateExpiry` uses
//! (`Thresholds::certificate_window`, `kubecortex-api`); it is passed in, not repeated here.

mod parse;
mod report;
#[cfg(test)]
mod tests;

pub use parse::{CertError, Certificate, EcCurve, KeyKind, San, parse_pem};
pub use report::{
    CertRow, CertStatus, CertificateReport, Expiry, IngressUse, IngressUses, UsedBy,
    certificate_report,
};

/// The `tls.crt` of one Secret of type `kubernetes.io/tls`, as the cluster read returns it.
/// There is no place for `tls.key` here, on purpose (rule D7).
#[derive(Clone, PartialEq, Eq)]
pub struct TlsSecretCrt {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub name: String,
    /// The decoded bytes of `data["tls.crt"]`, or `None` when the Secret has no such key.
    pub crt: Option<Vec<u8>>,
}

// The certificate is public, but a `Debug` of a row stays short: the length, not the bytes.
impl std::fmt::Debug for TlsSecretCrt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsSecretCrt")
            .field("namespace", &self.namespace)
            .field("name", &self.name)
            .field("crt_bytes", &self.crt.as_ref().map(Vec::len))
            .finish()
    }
}

/// IR-15: the `tls.crt` of every TLS Secret that could be listed, sorted by namespace and name
/// (rule A7).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TlsSecrets {
    /// One entry per Secret of type `kubernetes.io/tls`.
    pub secrets: Vec<TlsSecretCrt>,
}
