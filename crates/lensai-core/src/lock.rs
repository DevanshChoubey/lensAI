//! The lock's state (Wave 7). The lock hides the window until system sign-in. It is **not** a
//! security boundary against someone with the user's account: watches, forwards and terminals keep
//! running and kubeconfig files stay readable, and the lock screen says so.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Why the window locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockWhy {
    /// No keyboard or pointer input for the idle time in Settings.
    Idle,
    /// The user pressed `Ctrl+L` or Lock now.
    Manual,
}

/// What the last sign-in attempt did, while still locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignInAttempt {
    /// None yet since locking.
    None,
    /// The user dismissed the system's sign-in. Still locked.
    Cancelled,
    /// The system did not accept the sign-in. Still locked.
    Failed,
}

/// The lock. Closed (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockState {
    /// Open.
    Unlocked,
    /// Locked until the system signs the user in.
    Locked {
        /// Why it locked.
        why: LockWhy,
        /// When it locked.
        at: SystemTime,
        /// What the last sign-in attempt did.
        attempt: SignInAttempt,
    },
    /// This system offers no sign-in the app can ask for, so the lock cannot be used: Lock now and
    /// the idle setting are disabled with the reason (Wave 7 O1: this is how the lock ships).
    Unavailable,
}

impl LockState {
    /// Whether the window is locked now.
    pub fn is_locked(self) -> bool {
        match self {
            Self::Locked { .. } => true,
            Self::Unlocked | Self::Unavailable => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_locked_is_locked() {
        // provenance: derived from the Wave 7 plan: `Unavailable` disables Lock, it does not lock.
        let at = std::time::UNIX_EPOCH;
        assert!(!LockState::Unlocked.is_locked());
        assert!(!LockState::Unavailable.is_locked());
        for attempt in [
            SignInAttempt::None,
            SignInAttempt::Cancelled,
            SignInAttempt::Failed,
        ] {
            let state = LockState::Locked {
                why: LockWhy::Manual,
                at,
                attempt,
            };
            assert!(state.is_locked());
        }
    }
}
