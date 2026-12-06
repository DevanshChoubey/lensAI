//! The lock's seam (Wave 7 O1): who signs the user in. The platform's sign-in is not wired in
//! this wave, so the shipped [`UnavailableAuthenticator`] says there is none and the lock stays in
//! its "no system sign-in" state; the interfaces are final so wiring a platform sign-in later
//! changes no signature (rule C8).
//!
//! The lock is not a security boundary against someone with the user's account (see
//! [`kubecortex_core::LockState`]). What it does guarantee is that, while locked, every change path
//! refuses and no assistant turn runs.

use crate::backend::BoxFuture;

/// Proof that the system signed the user in. Only this module makes one, so a caller cannot
/// unlock the window without an [`Authenticator`] saying yes.
#[derive(Debug)]
pub struct SignInProof(());

impl SignInProof {
    #[cfg(any(test, feature = "fixtures"))]
    pub(crate) fn new() -> Self {
        Self(())
    }
}

/// What asking the system to sign the user in did.
#[derive(Debug)]
pub enum SignInOutcome {
    /// The system accepted the sign-in.
    Ok(SignInProof),
    /// The user dismissed the system's prompt.
    Cancelled,
    /// The system did not accept the sign-in.
    Failed,
    /// This system offers no sign-in the app can ask for.
    Unavailable,
}

/// The system sign-in, behind one trait so the lock is testable and the platform can be wired
/// later (rule C3: one extra seam, justified by there being no portable sign-in to call).
pub trait Authenticator: Send + Sync {
    /// Whether this system offers a sign-in to ask for. When false the lock is `Unavailable`.
    fn available(&self) -> bool;
    /// Asks the system to sign the user in. Runs on a background thread, never the UI's.
    fn sign_in(&self) -> BoxFuture<SignInOutcome>;
}

/// How the lock ships (O1(c)): there is no system sign-in, so the lock cannot be used.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableAuthenticator;

impl Authenticator for UnavailableAuthenticator {
    fn available(&self) -> bool {
        false
    }

    fn sign_in(&self) -> BoxFuture<SignInOutcome> {
        Box::pin(async { SignInOutcome::Unavailable })
    }
}

/// A scripted sign-in for fixtures and tests: answers each call from a queue, then fails.
#[cfg(any(test, feature = "fixtures"))]
#[derive(Debug, Default)]
pub struct FixtureAuthenticator {
    script: std::sync::Mutex<std::collections::VecDeque<FixtureSignIn>>,
}

/// One scripted answer of the [`FixtureAuthenticator`].
#[cfg(any(test, feature = "fixtures"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureSignIn {
    /// The system accepts.
    Accept,
    /// The user dismisses the prompt.
    Cancel,
    /// The system refuses.
    Fail,
}

#[cfg(any(test, feature = "fixtures"))]
impl FixtureAuthenticator {
    /// Answers the next calls in order; after the script it fails.
    pub fn new(script: impl IntoIterator<Item = FixtureSignIn>) -> Self {
        Self {
            script: std::sync::Mutex::new(script.into_iter().collect()),
        }
    }
}

#[cfg(any(test, feature = "fixtures"))]
impl Authenticator for FixtureAuthenticator {
    fn available(&self) -> bool {
        true
    }

    fn sign_in(&self) -> BoxFuture<SignInOutcome> {
        let next = self
            .script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front();
        Box::pin(async move {
            match next {
                Some(FixtureSignIn::Accept) => SignInOutcome::Ok(SignInProof::new()),
                Some(FixtureSignIn::Cancel) => SignInOutcome::Cancelled,
                Some(FixtureSignIn::Fail) | None => SignInOutcome::Failed,
            }
        })
    }
}
