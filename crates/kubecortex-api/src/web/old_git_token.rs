//! The GitHub token that Settings > Git hosts kept in the OS keychain in builds before 2026-12-12.
//! The pane and its pull-request flow were dropped (owner decision 2026-12-12), so nothing reads
//! the token any more; it is removed once at each start, best effort. A missing item is fine; a
//! keychain that fails is one log line, and the app carries on. The token is never read, printed
//! or logged here: only its keychain item is deleted.

/// The keychain service the old pane used. Byte for byte what it wrote, or the item stays.
const SERVICE: &str = "kubecortex-ai-git-host";
/// The keychain account of GitHub's token.
const ACCOUNT: &str = "github";

/// Why the keychain did not delete the item.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum KeychainError {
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

/// The one keychain item of the old pane, delete only: the OS keychain in the app
/// ([`OsOldToken`]), a fake in tests (rule E4).
pub(crate) trait OldTokenItem {
    /// Deletes the item. `Ok(true)` when one was there, `Ok(false)` when there was none.
    ///
    /// # Errors
    ///
    /// [`KeychainError`] when the keychain cannot be reached or refuses.
    fn delete(&self) -> Result<bool, KeychainError>;
}

/// The OS keychain, through `keyring`. Never called by a test (rule E4).
#[derive(Debug, Default, Clone, Copy)]
struct OsOldToken;

impl OsOldToken {
    /// keyring marks its error enum non-exhaustive, so a variant added later falls to `Failed`,
    /// a failure that names itself and never a silent success.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "keyring's Error is non_exhaustive, so a wildcard is required (rule A3 is for our enums)"
    )]
    fn failed(error: &keyring::Error) -> KeychainError {
        let reason = error.to_string();
        match error {
            keyring::Error::NoStorageAccess(_) | keyring::Error::NoDefaultStore => {
                KeychainError::Unavailable { reason }
            }
            _ => KeychainError::Failed { reason },
        }
    }
}

impl OldTokenItem for OsOldToken {
    fn delete(&self) -> Result<bool, KeychainError> {
        if let Err(error) = keyring::Entry::store_status() {
            return Err(KeychainError::Unavailable {
                reason: error.to_string(),
            });
        }
        let entry =
            keyring::Entry::new(SERVICE, ACCOUNT).map_err(|error| KeychainError::Failed {
                reason: error.to_string(),
            })?;
        match entry.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(error) => Err(Self::failed(&error)),
        }
    }
}

/// What the start-up removal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OldTokenCleanup {
    /// The old token was in the keychain and is gone now.
    Removed,
    /// There was none (never connected, or already removed).
    NoneKept,
    /// The keychain did not delete it; it is tried again at the next start.
    Failed(KeychainError),
}

/// Deletes the old token's item from `item`, logging one line when the keychain fails.
pub(crate) fn forget(item: &dyn OldTokenItem) -> OldTokenCleanup {
    match item.delete() {
        Ok(true) => {
            tracing::info!(
                "removed the GitHub token an earlier build kept for Settings > Git hosts"
            );
            OldTokenCleanup::Removed
        }
        Ok(false) => OldTokenCleanup::NoneKept,
        Err(error) => {
            tracing::warn!(%error, "could not remove the old Git host token from the keychain");
            OldTokenCleanup::Failed(error)
        }
    }
}

/// Removes, from the OS keychain, the GitHub token that Settings > Git hosts kept in builds before
/// 2026-12-12. Best effort, once per start: a missing item is fine, a failure is one log line.
/// It may block on the keychain, so the app calls it off the UI thread.
pub fn forget_git_host_token() {
    // The outcome is logged inside; the app has nothing to show for it.
    let _logged = forget(&OsOldToken);
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the owner decision of 2026-12-12 (no Git hosts pane, so a kept
    //! token must not outlive it) and rule D7 (a token never reaches a log). Never the OS
    //! keychain (rule E4).
    use super::{KeychainError, OldTokenCleanup, OldTokenItem, forget};
    use std::sync::Mutex;

    /// A keychain in memory holding at most the old item, or one that always fails.
    struct Fake {
        held: Mutex<Option<String>>,
        fails: bool,
    }

    impl OldTokenItem for Fake {
        fn delete(&self) -> Result<bool, KeychainError> {
            if self.fails {
                return Err(KeychainError::Unavailable {
                    reason: "no secret service".to_owned(),
                });
            }
            Ok(self.held.lock().unwrap().take().is_some())
        }
    }

    #[test]
    fn a_kept_token_is_removed_and_a_second_start_finds_none() {
        let fake = Fake {
            held: Mutex::new(Some("ghp_exampleexampleexample".to_owned())),
            fails: false,
        };
        assert_eq!(forget(&fake), OldTokenCleanup::Removed);
        assert!(fake.held.lock().unwrap().is_none());
        assert_eq!(forget(&fake), OldTokenCleanup::NoneKept);
    }

    #[test]
    fn no_token_is_fine() {
        let fake = Fake {
            held: Mutex::new(None),
            fails: false,
        };
        assert_eq!(forget(&fake), OldTokenCleanup::NoneKept);
    }

    #[test]
    fn a_failing_keychain_is_reported_and_nothing_panics() {
        let fake = Fake {
            held: Mutex::new(Some("ghp_exampleexampleexample".to_owned())),
            fails: true,
        };
        let got = forget(&fake);
        assert!(
            matches!(
                got,
                OldTokenCleanup::Failed(KeychainError::Unavailable { .. })
            ),
            "{got:?}"
        );
        assert!(!format!("{got:?}").contains("ghp_"));
    }

    #[test]
    fn the_item_is_the_one_the_old_pane_wrote() {
        // derived: crates/kubecortex-api/src/web/git_host.rs as of 10b499d (2026-12-09), the
        // only service and account that pane ever used.
        assert_eq!(super::SERVICE, "kubecortex-ai-git-host");
        assert_eq!(super::ACCOUNT, "github");
    }
}
