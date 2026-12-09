//! The Git host token (Wave 36, rule F7; mock Settings > Git hosts): GitHub first. The token is
//! checked against the host before it is kept; it is kept only in the OS keychain (rule D7), and
//! the setting holds who it belongs to and when it was checked. Opening a pull request with it
//! is not part of this wave: see `docs/plans/wave-36-f7.md`.

use super::{WebClient, WebError};
use crate::external::secret::Secret;
use kubecortex_core::GitHostLink;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

/// GitHub's API.
pub const GITHUB_API: &str = "https://api.github.com";

/// The keychain service of the token.
const SERVICE: &str = "kubecortex-ai-git-host";
/// The keychain account of GitHub's token.
const ACCOUNT: &str = "github";

/// Why the keychain gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenStoreError {
    /// There is no keychain (no secret service, locked, denied).
    #[error("the system keychain is not available: {reason}")]
    Unavailable {
        /// The reason the keychain gave.
        reason: String,
    },
    /// The keychain failed.
    #[error("the system keychain failed: {reason}")]
    Failed {
        /// The reason the keychain gave.
        reason: String,
    },
}

/// Where the token is kept: the OS keychain in the app ([`OsTokenStore`]), a map in tests and
/// headless renders ([`MemoryTokenStore`]).
pub trait TokenStore: Send + Sync {
    /// The token, `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`TokenStoreError`] when the keychain cannot be read.
    fn get(&self) -> Result<Option<Secret>, TokenStoreError>;
    /// Keeps the token.
    ///
    /// # Errors
    ///
    /// [`TokenStoreError`] when the keychain cannot be written.
    fn set(&self, token: &Secret) -> Result<(), TokenStoreError>;
    /// Deletes the token; none is fine.
    ///
    /// # Errors
    ///
    /// [`TokenStoreError`] when the keychain cannot be written.
    fn delete(&self) -> Result<(), TokenStoreError>;
}

/// The OS keychain, through `keyring`. Never called by a test (rule E4).
#[derive(Debug, Default, Clone, Copy)]
pub struct OsTokenStore;

impl OsTokenStore {
    fn entry() -> Result<keyring::Entry, TokenStoreError> {
        if let Err(error) = keyring::Entry::store_status() {
            return Err(TokenStoreError::Unavailable {
                reason: error.to_string(),
            });
        }
        keyring::Entry::new(SERVICE, ACCOUNT).map_err(|error| TokenStoreError::Failed {
            reason: error.to_string(),
        })
    }

    /// keyring marks its error enum non-exhaustive, so a variant added later falls to `Failed`,
    /// a failure that names itself and never a silent success.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "keyring's Error is non_exhaustive, so a wildcard is required (rule A3 is for our enums)"
    )]
    fn failed(error: &keyring::Error) -> TokenStoreError {
        let reason = error.to_string();
        match error {
            keyring::Error::NoStorageAccess(_) | keyring::Error::NoDefaultStore => {
                TokenStoreError::Unavailable { reason }
            }
            _ => TokenStoreError::Failed { reason },
        }
    }
}

impl TokenStore for OsTokenStore {
    fn get(&self) -> Result<Option<Secret>, TokenStoreError> {
        match Self::entry()?.get_password() {
            Ok(text) => Ok(Some(Secret::new(text))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(Self::failed(&error)),
        }
    }

    fn set(&self, token: &Secret) -> Result<(), TokenStoreError> {
        Self::entry()?
            .set_password(token.expose())
            .map_err(|e| Self::failed(&e))
    }

    fn delete(&self) -> Result<(), TokenStoreError> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(Self::failed(&error)),
        }
    }
}

/// A keychain in memory, for tests and headless renders; it holds nothing across runs.
#[derive(Default)]
pub struct MemoryTokenStore(Mutex<BTreeMap<&'static str, String>>);

impl std::fmt::Debug for MemoryTokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MemoryTokenStore(<redacted>)")
    }
}

impl MemoryTokenStore {
    /// A store that already holds a token (the connected state of a render).
    #[must_use]
    pub fn holding(token: &Secret) -> Self {
        let store = Self::default();
        store
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(ACCOUNT, token.expose().to_owned());
        store
    }
}

impl TokenStore for MemoryTokenStore {
    fn get(&self) -> Result<Option<Secret>, TokenStoreError> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(ACCOUNT)
            .map(|t| Secret::new(t.clone())))
    }

    fn set(&self, token: &Secret) -> Result<(), TokenStoreError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(ACCOUNT, token.expose().to_owned());
        Ok(())
    }

    fn delete(&self) -> Result<(), TokenStoreError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(ACCOUNT);
        Ok(())
    }
}

/// Why a token was not connected or removed. Nothing is kept unless the check succeeded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GitHostError {
    /// Nothing was typed.
    #[error("paste a token first")]
    Empty,
    /// The Offline switch is on, so nothing was sent.
    #[error("Offline is on, so nothing was sent")]
    Offline,
    /// GitHub refused the token (HTTP 401 or 403).
    #[error("GitHub refused the token (HTTP {status}); check that it is current and has access")]
    Refused {
        /// The status.
        status: u16,
    },
    /// GitHub could not be reached.
    #[error("GitHub could not be reached: {detail}")]
    CannotConnect {
        /// What went wrong, without the token.
        detail: String,
    },
    /// Something answered, but not as GitHub's `/user` does.
    #[error("the answer was not GitHub's: {detail}")]
    NotGitHub {
        /// What was wrong with it.
        detail: String,
    },
    /// The keychain could not keep or delete the token.
    #[error(transparent)]
    Keychain(#[from] TokenStoreError),
    /// The settings file could not be written.
    #[error("the settings could not be written: {0}")]
    Settings(String),
}

/// Asks GitHub whose token `token` is: the login of `GET {api}/user`.
pub(crate) async fn whose(
    web: &dyn WebClient,
    api: &str,
    token: &Secret,
) -> Result<String, GitHostError> {
    let url = format!("{}/user", api.trim_end_matches('/'));
    let answer = web
        .get_json(url, Some(token.clone()))
        .await
        .map_err(|error| match error {
            WebError::Offline => GitHostError::Offline,
            WebError::BadCredential => GitHostError::NotGitHub {
                detail: error.to_string(),
            },
            WebError::CannotConnect { .. } | WebError::TooLarge { .. } => {
                GitHostError::CannotConnect {
                    detail: error.to_string(),
                }
            }
        })?;
    match answer.status {
        200 => {}
        status @ (401 | 403) => return Err(GitHostError::Refused { status }),
        status => {
            return Err(GitHostError::NotGitHub {
                detail: format!("HTTP {status}"),
            });
        }
    }
    answer
        .body
        .as_ref()
        .and_then(|b| b.get("login"))
        .and_then(Value::as_str)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| GitHostError::NotGitHub {
            detail: "it names no login".to_owned(),
        })
}

/// The link a verified `login` gives, stamped `now` (seconds since 1970).
pub(crate) fn link(login: String, now: i64) -> GitHostLink {
    GitHostLink {
        login,
        connected_at: now,
    }
}
