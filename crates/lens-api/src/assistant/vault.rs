//! Where the API key is kept: the OS keychain, and nowhere else (rule D7, Wave 7 O3). With no
//! keychain no key can be saved and none is held in memory.
//!
//! Every call blocks (the system may ask the user to unlock the keychain), so `Api` runs them on
//! the runtime's blocking pool and never on the UI thread (rule D1). The enum is closed: the
//! `Memory` variant exists only for tests and the fixtures, so a test never touches the real
//! keychain of the machine it runs on (rule E4).

use super::key::ApiKey;
use lens_core::KeychainState;
#[cfg(any(test, feature = "fixtures"))]
use std::sync::Mutex;

/// The keychain item the key is stored under.
const SERVICE: &str = "lens-oss";
const ACCOUNT: &str = "assistant-api-key";

/// Why the key could not be read, saved or removed. Carries what the system said, never the key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// There is no system keychain.
    #[error("the system keychain is not available: {reason}")]
    Unavailable {
        /// What the system said.
        reason: String,
    },
    /// The keychain refused or failed the call.
    #[error("the system keychain failed: {reason}")]
    Failed {
        /// What the system said.
        reason: String,
    },
}

/// The key store.
pub enum KeyVault {
    /// The operating system's keychain (Keychain, Credential Manager, Secret Service).
    Os,
    /// An in-memory store for tests and fixtures.
    #[cfg(any(test, feature = "fixtures"))]
    Memory(Mutex<MemoryVault>),
}

/// The state of a [`KeyVault::Memory`].
#[cfg(any(test, feature = "fixtures"))]
#[derive(Debug, Default)]
pub struct MemoryVault {
    /// Whether a keychain exists.
    pub available: bool,
    /// The saved key, as text.
    pub key: Option<String>,
    /// How many calls the vault has served, so a test can show start-up made none.
    pub calls: u32,
}

impl KeyVault {
    /// An in-memory vault with a keychain and no key.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn memory() -> Self {
        Self::Memory(Mutex::new(MemoryVault {
            available: true,
            key: None,
            calls: 0,
        }))
    }

    /// An in-memory vault with a keychain and `key` saved.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn memory_with_key(key: &str) -> Self {
        Self::Memory(Mutex::new(MemoryVault {
            available: true,
            key: Some(key.to_owned()),
            calls: 0,
        }))
    }

    /// An in-memory vault standing for a system with no keychain.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn memory_unavailable() -> Self {
        Self::Memory(Mutex::new(MemoryVault::default()))
    }

    /// Asks whether a keychain exists and holds a key. May block, and may make the system ask the
    /// user to unlock the keychain.
    pub fn probe(&self) -> KeychainState {
        match self {
            Self::Os => os::probe(),
            #[cfg(any(test, feature = "fixtures"))]
            Self::Memory(vault) => with_memory(vault, |v| {
                if !v.available {
                    KeychainState::Unavailable {
                        reason: "no Secret Service is running".to_owned(),
                    }
                } else if v.key.is_some() {
                    KeychainState::KeySaved
                } else {
                    KeychainState::NoKey
                }
            }),
        }
    }

    /// Saves `key`, replacing the old one.
    ///
    /// # Errors
    ///
    /// [`KeyError::Unavailable`] with no keychain, [`KeyError::Failed`] when the system refuses.
    pub fn save(&self, key: &ApiKey) -> Result<(), KeyError> {
        match self {
            Self::Os => os::save(key),
            #[cfg(any(test, feature = "fixtures"))]
            Self::Memory(vault) => with_memory(vault, |v| {
                if v.available {
                    v.key = Some(key.expose().to_owned());
                    Ok(())
                } else {
                    Err(unavailable_memory())
                }
            }),
        }
    }

    /// Removes the saved key. Removing a key that is not there is not an error.
    ///
    /// # Errors
    ///
    /// As [`KeyVault::save`].
    pub fn remove(&self) -> Result<(), KeyError> {
        match self {
            Self::Os => os::remove(),
            #[cfg(any(test, feature = "fixtures"))]
            Self::Memory(vault) => with_memory(vault, |v| {
                if v.available {
                    v.key = None;
                    Ok(())
                } else {
                    Err(unavailable_memory())
                }
            }),
        }
    }

    /// Reads the saved key, for the one place that builds a request header (the provider).
    /// `Ok(None)` when no key is saved. May block.
    ///
    /// # Errors
    ///
    /// As [`KeyVault::save`].
    pub(crate) fn load(&self) -> Result<Option<ApiKey>, KeyError> {
        match self {
            Self::Os => os::load(),
            #[cfg(any(test, feature = "fixtures"))]
            Self::Memory(vault) => with_memory(vault, |v| {
                if v.available {
                    Ok(v.key.clone().and_then(ApiKey::new))
                } else {
                    Err(unavailable_memory())
                }
            }),
        }
    }

    /// How many calls an in-memory vault served; `None` for the OS keychain.
    #[cfg(any(test, feature = "fixtures"))]
    pub fn memory_calls(&self) -> Option<u32> {
        match self {
            Self::Os => None,
            Self::Memory(vault) => Some(
                vault
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .calls,
            ),
        }
    }
}

#[cfg(any(test, feature = "fixtures"))]
fn with_memory<T>(vault: &Mutex<MemoryVault>, f: impl FnOnce(&mut MemoryVault) -> T) -> T {
    let mut guard = vault
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.calls = guard.calls.saturating_add(1);
    f(&mut guard)
}

#[cfg(any(test, feature = "fixtures"))]
fn unavailable_memory() -> KeyError {
    KeyError::Unavailable {
        reason: "no Secret Service is running".to_owned(),
    }
}

/// The real keychain, through `keyring`. Not called by any test (rule E4).
mod os {
    use super::{ACCOUNT, ApiKey, KeyError, KeychainState, SERVICE};

    fn entry() -> Result<keyring::Entry, KeyError> {
        if let Err(error) = keyring::Entry::store_status() {
            return Err(KeyError::Unavailable {
                reason: error.to_string(),
            });
        }
        keyring::Entry::new(SERVICE, ACCOUNT).map_err(|error| KeyError::Failed {
            reason: error.to_string(),
        })
    }

    /// keyring marks its error enum non-exhaustive, so a variant added later falls to `Failed`,
    /// a failure that names itself and never a silent success.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "keyring's Error is non_exhaustive, so a wildcard is required (rule A3 is for our enums)"
    )]
    fn failed(error: &keyring::Error) -> KeyError {
        let reason = error.to_string();
        match error {
            keyring::Error::NoStorageAccess(_) | keyring::Error::NoDefaultStore => {
                KeyError::Unavailable { reason }
            }
            _ => KeyError::Failed { reason },
        }
    }

    pub(super) fn probe() -> KeychainState {
        match load() {
            Ok(Some(_)) => KeychainState::KeySaved,
            Ok(None) => KeychainState::NoKey,
            Err(KeyError::Unavailable { reason } | KeyError::Failed { reason }) => {
                KeychainState::Unavailable { reason }
            }
        }
    }

    pub(super) fn save(key: &ApiKey) -> Result<(), KeyError> {
        entry()?.set_password(key.expose()).map_err(|e| failed(&e))
    }

    pub(super) fn remove() -> Result<(), KeyError> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(failed(&error)),
        }
    }

    pub(super) fn load() -> Result<Option<ApiKey>, KeyError> {
        match entry()?.get_password() {
            Ok(text) => Ok(ApiKey::new(text)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(failed(&error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_keychain_no_key_can_be_saved_and_none_is_kept() {
        // provenance: derived from Wave 7 decision O3 (docs/plans/decisions.md): "no key can be
        // saved and none is kept in memory" without a keychain.
        let vault = KeyVault::memory_unavailable();
        let key = ApiKey::new("sk-test-0003".to_owned());
        let Some(key) = key else {
            panic!("a key");
        };
        assert!(matches!(
            vault.save(&key),
            Err(KeyError::Unavailable { .. })
        ));
        assert!(matches!(vault.load(), Err(KeyError::Unavailable { .. })));
        assert!(matches!(vault.probe(), KeychainState::Unavailable { .. }));
    }

    #[test]
    fn save_probe_remove_round_trip_on_the_memory_vault() {
        // provenance: derived from the interface: probe says NoKey, then KeySaved after a save,
        // then NoKey after remove; removing twice is fine.
        let vault = KeyVault::memory();
        assert_eq!(vault.probe(), KeychainState::NoKey);
        let Some(key) = ApiKey::new("sk-test-0004".to_owned()) else {
            panic!("a key");
        };
        assert_eq!(vault.save(&key), Ok(()));
        assert_eq!(vault.probe(), KeychainState::KeySaved);
        assert_eq!(vault.remove(), Ok(()));
        assert_eq!(vault.remove(), Ok(()));
        assert_eq!(vault.probe(), KeychainState::NoKey);
        assert_eq!(vault.memory_calls(), Some(6));
    }
}
