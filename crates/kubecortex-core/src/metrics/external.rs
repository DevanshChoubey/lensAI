//! A Prometheus-compatible server the user typed an address for (Wave 36, design section 8):
//! Thanos, Mimir, a hosted Prometheus, Amazon Managed Service for Prometheus. What is stored here
//! is configuration only. Passwords, tokens and secret keys live in the OS keychain (rule D7) and
//! are never part of these types.

use super::Exporter;
use serde::{Deserialize, Serialize};

/// An external Prometheus and how requests to it are authenticated.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ExternalPrometheus {
    /// The HTTP API base (`https://metrics.example.com/prometheus`); `/api/v1/...` is added to it.
    /// Never carries a user name or password (those would end up in `settings.toml`).
    pub url: String,
    /// How requests are authenticated.
    pub auth: ExternalAuth,
}

/// How an external Prometheus is authenticated. The secret part of each is in the keychain.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ExternalAuth {
    /// No credentials.
    None,
    /// `Authorization: Bearer <token>`; the token is in the keychain.
    Bearer,
    /// HTTP basic; the password is in the keychain.
    Basic {
        /// The user name.
        user: String,
    },
    /// AWS Signature Version 4 for Amazon Managed Service for Prometheus (service `aps`).
    SigV4 {
        /// The AWS region requests are signed for.
        region: String,
        /// Where the signing keys come from.
        credentials: AwsCredentials,
    },
}

impl ExternalAuth {
    /// A short stable name, used in settings and cache keys.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Bearer => "bearer",
            Self::Basic { .. } => "basic",
            Self::SigV4 { .. } => "sigv4",
        }
    }
}

/// Where `SigV4` signing keys come from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AwsCredentials {
    /// A named profile of the user's AWS credentials and config files, read when a request is
    /// signed and kept nowhere.
    Profile {
        /// The profile's name.
        name: String,
    },
    /// An access key pair: the id is stored here (AWS does not treat it as a secret), the secret
    /// access key is in the keychain.
    Keys {
        /// The access key id.
        access_key_id: String,
    },
}

/// Why an external Prometheus could not be used (closed, rule A3). Each is its own card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalFailure {
    /// It answered 401 or 403: the credentials were refused.
    Refused {
        /// The HTTP status.
        status: u16,
    },
    /// Nothing answered: refused, timed out, DNS failed, TLS failed.
    CannotConnect {
        /// What failed.
        detail: String,
    },
    /// Something answered, but not with a Prometheus response.
    NotPrometheus {
        /// The path that was asked.
        path: String,
        /// What came back.
        detail: String,
    },
    /// It is Prometheus, and it refused or failed a query (`bad_data`, a timeout inside the
    /// server): the address is fine, the question was not answered.
    QueryRefused {
        /// `errorType` and `error`, as Prometheus said them.
        detail: String,
    },
    /// The Offline switch is on: nothing was sent.
    Offline,
    /// The credentials could not be read (unknown profile, no keychain item, keychain locked, a
    /// profile that needs a role or SSO). Nothing was sent.
    CredentialsUnavailable {
        /// Why.
        detail: String,
    },
}

/// The result of the Test button, or of a check of the saved URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalTest {
    /// A Prometheus-compatible answer.
    Reachable {
        /// Its version, when the build information said.
        version: Option<String>,
        /// The path that answered.
        path: String,
        /// How long the answer took.
        elapsed_ms: u64,
        /// The exporters whose series are missing, sorted (empty: all there).
        missing: Vec<Exporter>,
    },
    /// It could not be used.
    Failed(ExternalFailure),
}

impl ExternalFailure {
    /// A short title for the card.
    #[must_use]
    pub fn title(&self, sigv4: bool) -> &'static str {
        match self {
            Self::Refused { .. } if sigv4 => "The signature was refused",
            Self::Refused { .. } => "The credentials were refused",
            Self::CannotConnect { .. } => "No answer from the address",
            Self::NotPrometheus { .. } => "Something answered, but it is not Prometheus",
            Self::QueryRefused { .. } => "Prometheus refused a query",
            Self::Offline => "Not tested: the Offline switch is on",
            Self::CredentialsUnavailable { .. } => "The credentials could not be read",
        }
    }
}
