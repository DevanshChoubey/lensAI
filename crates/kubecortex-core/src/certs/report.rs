//! The Certificates report: every TLS Secret's certificate, how long it has left, which
//! Ingresses use it, sorted by expiry. Pure: the clock and the window are passed in (rules A7,
//! E4), and the screen only draws what is here (rule C5).

use super::parse::{Certificate, parse_pem};
use super::{TlsSecretCrt, TlsSecrets};
use crate::Tone;
use jiff::Timestamp;
use std::collections::BTreeMap;
use std::time::Duration;

const DAY: i64 = 86_400;

/// How a certificate stands against the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// `notBefore` is still ahead.
    NotYetValid,
    /// `notAfter` has passed, by this many whole days (0: less than a day).
    Expired {
        /// Whole days since `notAfter`.
        days_ago: i64,
    },
    /// Valid, and `notAfter` is within the window (the boundary counts as inside, as in the SRE
    /// detector).
    Soon {
        /// Whole days left (0: less than a day).
        days_left: i64,
    },
    /// Valid with more than the window left.
    Later {
        /// Whole days left.
        days_left: i64,
    },
}

impl Expiry {
    /// How the screen tints it: an expired certificate is bad; one inside the window or not valid
    /// yet needs a look; one with more than the window left is fine.
    pub fn tone(self) -> Tone {
        match self {
            Self::Expired { .. } => Tone::Bad,
            Self::Soon { .. } | Self::NotYetValid => Tone::Warn,
            Self::Later { .. } => Tone::Ok,
        }
    }

    /// The words shown in the Expires column.
    pub fn label(self) -> String {
        match self {
            Self::NotYetValid => "not valid yet".to_owned(),
            Self::Expired { days_ago: 0 } => "expired less than a day ago".to_owned(),
            Self::Expired { days_ago: 1 } => "expired 1 day ago".to_owned(),
            Self::Expired { days_ago } => format!("expired {days_ago} days ago"),
            Self::Soon { days_left } | Self::Later { days_left } => match days_left {
                0 => "in less than a day".to_owned(),
                1 => "in 1 day".to_owned(),
                n => format!("in {n} days"),
            },
        }
    }
}

/// An Ingress that names a Secret in `spec.tls[].secretName`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct IngressUse {
    /// The Ingress's namespace.
    pub namespace: String,
    /// The Ingress's name.
    pub name: String,
}

/// Which Ingresses use which Secret, as the references read says (IR-5), or that it could not
/// be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngressUses {
    /// Secret `(namespace, name)` to its Ingresses.
    Known(BTreeMap<(String, String), Vec<IngressUse>>),
    /// The references could not be read; the rows say Unknown, never "none".
    Unknown {
        /// Why, in words.
        reason: String,
    },
}

/// What the report says of the Ingresses of one Secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsedBy {
    /// These Ingresses (possibly none).
    Ingresses(Vec<IngressUse>),
    /// Not known: the read failed.
    Unknown(String),
}

/// A Secret's certificate, or why it is not shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertStatus {
    /// The certificate was read.
    Read {
        /// The first certificate of the bundle.
        cert: Box<Certificate>,
        /// How it stands against the clock.
        expiry: Expiry,
    },
    /// It was not read; the reason names what is wrong, never a guessed value.
    Unsupported(String),
}

/// One TLS Secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertRow {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub name: String,
    /// The certificate or the reason there is none.
    pub status: CertStatus,
    /// The Ingresses that use it.
    pub used_by: UsedBy,
}

/// The rows, soonest expiry first, with the counts the summary line states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateReport {
    /// Read certificates by `notAfter` (then namespace, name), then the Unsupported ones by
    /// namespace and name.
    pub rows: Vec<CertRow>,
    /// The window in whole days (30 by default).
    pub window_days: i64,
    /// Certificates already expired.
    pub expired: usize,
    /// Certificates not yet expired with `notAfter` inside the window.
    pub expiring: usize,
    /// Secrets whose certificate was not read.
    pub unsupported: usize,
}

impl CertificateReport {
    /// The sentence above the list, from the counts: `3 TLS Secrets. 1 expires within 30 days.`
    /// Expired and not-read certificates are named only when there are some.
    pub fn summary(&self) -> String {
        use std::fmt::Write as _;
        let total = self.rows.len();
        let mut text = format!(
            "{total} TLS {}.",
            if total == 1 { "Secret" } else { "Secrets" }
        );
        if self.expired > 0 {
            let _written = write!(text, " {} expired.", self.expired);
        }
        let verb = if self.expiring == 1 {
            "expires"
        } else {
            "expire"
        };
        let _written = write!(
            text,
            " {} {verb} within {} days.",
            self.expiring, self.window_days
        );
        if self.unsupported > 0 {
            let _written = write!(text, " {} not read.", self.unsupported);
        }
        text
    }

    /// The row of one Secret.
    pub fn row(&self, namespace: &str, name: &str) -> Option<&CertRow> {
        self.rows
            .iter()
            .find(|r| r.namespace == namespace && r.name == name)
    }
}

fn expiry_of(cert: &Certificate, now: Timestamp, window_secs: i64) -> Expiry {
    let left = cert.not_after.as_second().saturating_sub(now.as_second());
    if left < 0 {
        return Expiry::Expired {
            days_ago: left.saturating_neg() / DAY,
        };
    }
    if cert.not_before > now {
        return Expiry::NotYetValid;
    }
    let days_left = left / DAY;
    if left <= window_secs {
        Expiry::Soon { days_left }
    } else {
        Expiry::Later { days_left }
    }
}

fn row_of(secret: &TlsSecretCrt, now: Timestamp, window_secs: i64, uses: &IngressUses) -> CertRow {
    let status = match secret.crt.as_deref() {
        None => CertStatus::Unsupported("the Secret has no tls.crt key".to_owned()),
        Some(bytes) => match parse_pem(bytes) {
            Ok(cert) => {
                let expiry = expiry_of(&cert, now, window_secs);
                CertStatus::Read {
                    cert: Box::new(cert),
                    expiry,
                }
            }
            Err(e) => CertStatus::Unsupported(e.to_string()),
        },
    };
    let used_by = match uses {
        IngressUses::Known(map) => UsedBy::Ingresses(
            map.get(&(secret.namespace.clone(), secret.name.clone()))
                .cloned()
                .unwrap_or_default(),
        ),
        IngressUses::Unknown { reason } => UsedBy::Unknown(reason.clone()),
    };
    CertRow {
        namespace: secret.namespace.clone(),
        name: secret.name.clone(),
        status,
        used_by,
    }
}

/// The report over what was read. `window` is the SRE detector's `certificate_window`.
pub fn certificate_report(
    secrets: &TlsSecrets,
    uses: &IngressUses,
    now: Timestamp,
    window: Duration,
) -> CertificateReport {
    let window_secs = i64::try_from(window.as_secs()).unwrap_or(i64::MAX);
    let mut rows: Vec<CertRow> = secrets
        .secrets
        .iter()
        .map(|s| row_of(s, now, window_secs, uses))
        .collect();
    let when = |r: &CertRow| match &r.status {
        CertStatus::Read { cert, .. } => Some(cert.not_after),
        CertStatus::Unsupported(_) => None,
    };
    // `None` sorts after every `Some` once reversed into (is_unsupported, time).
    rows.sort_by(|a, b| {
        (when(a).is_none(), when(a), &a.namespace, &a.name).cmp(&(
            when(b).is_none(),
            when(b),
            &b.namespace,
            &b.name,
        ))
    });
    let count = |f: fn(&Expiry) -> bool| {
        rows.iter()
            .filter(|r| matches!(&r.status, CertStatus::Read { expiry, .. } if f(expiry)))
            .count()
    };
    let expired = count(|e| matches!(e, Expiry::Expired { .. }));
    let expiring = count(|e| matches!(e, Expiry::Soon { .. }));
    let unsupported = rows
        .iter()
        .filter(|r| matches!(r.status, CertStatus::Unsupported(_)))
        .count();
    CertificateReport {
        rows,
        window_days: window_secs / DAY,
        expired,
        expiring,
        unsupported,
    }
}
