//! The GitHub token that Settings > Git hosts kept in the OS keychain in builds before 2026-12-12.
//! The pane and its pull-request flow were dropped (owner decision 2026-12-12), so nothing reads
//! the token any more; it is removed at start, best effort.
//!
//! Only a user who connected has a token, and a successful Connect always wrote the pane's
//! `[git_hosts]` table to `settings.toml`. So the keychain is touched only while that table is
//! there (a locked keyring would otherwise prompt every user at each start), and the table is
//! dropped only once the keychain answered "deleted" or "no such item". A keychain that fails is
//! one log line; the table stays and the next start tries again. The token is never read,
//! printed or logged here: only its keychain item is deleted.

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
    /// The settings file has no old `[git_hosts]` table, so the keychain was not touched.
    NoTable,
    /// The old token was in the keychain and is gone now, and so is the table.
    Removed,
    /// The keychain had none; the table is gone.
    NoneKept,
    /// The keychain did not answer; the table stays, so the next start tries again.
    Failed(KeychainError),
    /// The keychain answered, but the table could not be removed; the next start tries again.
    TableKept(crate::SettingsError),
}

/// Deletes the old token's item from `item` when `settings` still has the old table, then drops
/// the table. Logs one line when the keychain or the settings write fails.
pub(crate) fn forget(settings: &crate::SettingsStore, item: &dyn OldTokenItem) -> OldTokenCleanup {
    if !settings.has_old_git_hosts() {
        return OldTokenCleanup::NoTable;
    }
    let done = match item.delete() {
        Ok(true) => OldTokenCleanup::Removed,
        Ok(false) => OldTokenCleanup::NoneKept,
        Err(error) => {
            tracing::warn!(%error, "could not remove the old Git host token from the keychain");
            return OldTokenCleanup::Failed(error);
        }
    };
    if let Err(error) = settings.drop_old_git_hosts() {
        tracing::warn!(%error, "could not remove the old [git_hosts] table from the settings");
        return OldTokenCleanup::TableKept(error);
    }
    if done == OldTokenCleanup::Removed {
        tracing::info!("removed the GitHub token an earlier build kept for Settings > Git hosts");
    }
    done
}

/// Removes, from the OS keychain, the GitHub token that Settings > Git hosts kept in builds before
/// 2026-12-12, when `settings` still has that pane's `[git_hosts]` table; then drops the table.
/// Without the table the keychain is not touched. Best effort: a failure is one log line and the
/// next start tries again. It may block on the keychain, so the app calls it off the UI thread.
pub fn forget_git_host_token(settings: &crate::SettingsStore) {
    // The outcome is logged inside; the app has nothing to show for it.
    let _logged = forget(settings, &OsOldToken);
}

#[cfg(test)]
mod tests;
