//! Where the API key is kept: the OS keychain, and nowhere else (rule D7, Wave 7 O3). With no
//! keychain no key can be saved and none is held in memory.
//!
//! Every call blocks (the system may ask the user to unlock the keychain), so `Api` runs them on
//! the runtime's blocking pool and never on the UI thread (rule D1). The enum is closed: the
//! `Memory` variant exists only for tests and the fixtures, so a test never touches the real
//! keychain of the machine it runs on (rule E4).

use super::key::ApiKey;
use kubecortex_core::KeychainState;
#[cfg(any(test, feature = "fixtures"))]
use std::sync::Mutex;

/// The keychain item the key is stored under.
const SERVICE: &str = "kubecortex";
/// The services the key was stored under before each rename, newest first: `lensai` (lensAI)
/// and `lens-oss`. Read only when [`SERVICE`] holds nothing, then copied to it; removed with it.
const LEGACY_SERVICES: [&str; 2] = ["lensai", "lens-oss"];
const ACCOUNT: &str = "assistant-api-key";

/// One keychain item per service, as the rename fallback sees it: the OS keychain in a real run,
/// a map in tests.
trait Items {
    fn get(&self, service: &str) -> Result<Option<String>, KeyError>;
    fn set(&self, service: &str, text: &str) -> Result<(), KeyError>;
    fn delete(&self, service: &str) -> Result<(), KeyError>;
}

/// The saved key's text: under [`SERVICE`], else under the first of [`LEGACY_SERVICES`] that
/// holds one, which is then stored under [`SERVICE`] too (the old item is kept). Only "no entry"
/// falls back; a keychain error is returned as it is. A failed copy still returns the key (it is
/// read again from the old item next time) and is logged without the key.
fn load_from(items: &impl Items) -> Result<Option<String>, KeyError> {
    if let Some(text) = items.get(SERVICE)? {
        return Ok(Some(text));
    }
    for legacy in LEGACY_SERVICES {
        let Some(text) = items.get(legacy)? else {
            continue;
        };
        if let Err(error) = items.set(SERVICE, &text) {
            tracing::warn!(%error, "could not copy the API key to the renamed keychain item");
        }
        return Ok(Some(text));
    }
    Ok(None)
}

/// Removes the key under every service, so the fallback cannot bring back a key the user
/// removed.
fn remove_from(items: &impl Items) -> Result<(), KeyError> {
    items.delete(SERVICE)?;
    for legacy in LEGACY_SERVICES {
        items.delete(legacy)?;
    }
    Ok(())
}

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

/// The real keychain, through `keyring`. Not called by any test (rule E4); the rename fallback
/// it goes through is tested on a map ([`Items`]).
mod os {
    use super::{ACCOUNT, ApiKey, Items, KeyError, KeychainState, SERVICE};

    fn entry(service: &str) -> Result<keyring::Entry, KeyError> {
        if let Err(error) = keyring::Entry::store_status() {
            return Err(KeyError::Unavailable {
                reason: error.to_string(),
            });
        }
        keyring::Entry::new(service, ACCOUNT).map_err(|error| KeyError::Failed {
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

    /// The OS keychain, one item per service.
    struct Os;

    impl Items for Os {
        fn get(&self, service: &str) -> Result<Option<String>, KeyError> {
            match entry(service)?.get_password() {
                Ok(text) => Ok(Some(text)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(failed(&error)),
            }
        }

        fn set(&self, service: &str, text: &str) -> Result<(), KeyError> {
            entry(service)?.set_password(text).map_err(|e| failed(&e))
        }

        fn delete(&self, service: &str) -> Result<(), KeyError> {
            match entry(service)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(failed(&error)),
            }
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
        Os.set(SERVICE, key.expose())
    }

    pub(super) fn remove() -> Result<(), KeyError> {
        super::remove_from(&Os)
    }

    pub(super) fn load() -> Result<Option<ApiKey>, KeyError> {
        Ok(super::load_from(&Os)?.and_then(ApiKey::new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// A keychain as a map from service to text; `broken` services fail every call.
    #[derive(Default)]
    struct Fake {
        items: RefCell<BTreeMap<String, String>>,
        broken: Vec<&'static str>,
    }

    impl Fake {
        fn with(service: &str, text: &str) -> Self {
            let fake = Self::default();
            fake.items
                .borrow_mut()
                .insert(service.to_owned(), text.to_owned());
            fake
        }

        fn check(&self, service: &str) -> Result<(), KeyError> {
            if self.broken.contains(&service) {
                return Err(KeyError::Failed {
                    reason: "fictional failure".to_owned(),
                });
            }
            Ok(())
        }

        fn has(&self, service: &str) -> bool {
            self.items.borrow().contains_key(service)
        }
    }

    impl Items for Fake {
        fn get(&self, service: &str) -> Result<Option<String>, KeyError> {
            self.check(service)?;
            Ok(self.items.borrow().get(service).cloned())
        }
        fn set(&self, service: &str, text: &str) -> Result<(), KeyError> {
            self.check(service)?;
            self.items
                .borrow_mut()
                .insert(service.to_owned(), text.to_owned());
            Ok(())
        }
        fn delete(&self, service: &str) -> Result<(), KeyError> {
            self.check(service)?;
            self.items.borrow_mut().remove(service);
            Ok(())
        }
    }

    #[test]
    fn a_key_under_the_old_service_is_found_and_copied_to_the_new_one() {
        // provenance: derived from the rename task: reading under `kubecortex` finds nothing, so
        // `lens-oss` is tried and, when found, stored under `kubecortex` with the old item kept.
        let fake = Fake::with("lens-oss", "sk-test-legacy-0001");
        assert_eq!(load_from(&fake), Ok(Some("sk-test-legacy-0001".to_owned())));
        assert_eq!(
            fake.items.borrow().get("kubecortex").map(String::as_str),
            Some("sk-test-legacy-0001")
        );
        assert!(fake.has("lens-oss"), "the old item is kept");
    }

    #[test]
    fn the_new_service_wins_and_nothing_is_none() {
        // provenance: derived from the rename task (the fallback runs only when the new service
        // holds nothing).
        let fake = Fake::with("kubecortex", "sk-test-new-0002");
        fake.items
            .borrow_mut()
            .insert("lens-oss".to_owned(), "sk-test-old-0002".to_owned());
        assert_eq!(load_from(&fake), Ok(Some("sk-test-new-0002".to_owned())));
        assert_eq!(load_from(&Fake::default()), Ok(None));
    }

    #[test]
    fn a_keychain_error_is_not_read_as_no_key() {
        // provenance: derived from rule A1 (a failure is a typed error, never a guess): only "no
        // entry" falls back to the old service.
        let mut fake = Fake::with("lens-oss", "sk-test-legacy-0003");
        fake.broken = vec!["kubecortex"];
        assert!(matches!(load_from(&fake), Err(KeyError::Failed { .. })));
    }

    // A keychain that answers reads but refuses writes.
    struct NoWrite<'a>(&'a Fake);
    impl Items for NoWrite<'_> {
        fn get(&self, service: &str) -> Result<Option<String>, KeyError> {
            self.0.get(service)
        }
        fn set(&self, _service: &str, _text: &str) -> Result<(), KeyError> {
            Err(KeyError::Failed {
                reason: "fictional refusal".to_owned(),
            })
        }
        fn delete(&self, service: &str) -> Result<(), KeyError> {
            self.0.delete(service)
        }
    }

    #[test]
    fn a_failed_copy_still_returns_the_old_key() {
        // provenance: derived from the rename task (keep the old item): the key is used, and the
        // copy is tried again on the next read.
        let fake = Fake::with("lens-oss", "sk-test-legacy-0004");
        assert_eq!(
            load_from(&NoWrite(&fake)),
            Ok(Some("sk-test-legacy-0004".to_owned()))
        );
        assert!(!fake.has("kubecortex"));
    }

    #[test]
    fn removing_the_key_removes_it_under_both_services() {
        // provenance: derived from rule D7 and the rename task: with the old item kept, a remove
        // that left it would let the fallback bring the removed key back.
        let fake = Fake::with("lens-oss", "sk-test-legacy-0005");
        assert_eq!(load_from(&fake), Ok(Some("sk-test-legacy-0005".to_owned())));
        assert_eq!(remove_from(&fake), Ok(()));
        assert!(!fake.has("kubecortex") && !fake.has("lens-oss"));
        assert_eq!(load_from(&fake), Ok(None));
    }

    #[test]
    fn a_key_under_the_lensai_service_is_found_copied_and_removed_with_the_rest() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI. Existing users must not
        // lose anything: the key saved by lensAI under `lensai` is read, copied to `kubecortex` with
        // the old item kept, and a remove clears it too (rule D7).
        let fake = Fake::with("lensai", "sk-test-lensai-0006");
        fake.items
            .borrow_mut()
            .insert("lens-oss".to_owned(), "sk-test-older-0006".to_owned());
        assert_eq!(load_from(&fake), Ok(Some("sk-test-lensai-0006".to_owned())));
        assert_eq!(
            fake.items.borrow().get("kubecortex").map(String::as_str),
            Some("sk-test-lensai-0006")
        );
        assert!(fake.has("lensai"), "the old item is kept");
        assert_eq!(remove_from(&fake), Ok(()));
        assert!(!fake.has("kubecortex") && !fake.has("lensai") && !fake.has("lens-oss"));
        assert_eq!(load_from(&fake), Ok(None));
    }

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
