//! The secret reveal (rules A4, A5, D7): a gated read, not an `Action`. `Api::prepare_reveal`
//! reads the secret's metadata and the permission check and returns a [`RevealPlan`];
//! `Api::reveal` runs the same gate as `Api::confirm` and returns a [`Revealed`] value that the
//! app drops on expiry, Hide, context or namespace switch and lock.

use kubecortex_core::{ObjectRef, SecretValue};
use std::fmt;
use std::time::SystemTime;

/// How long a revealed value may stay on screen.
pub const REVEAL_LIFETIME: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether the server said the user may read the secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealPermission {
    /// The `SelfSubjectAccessReview` for `get secrets` in the namespace was allowed.
    Allowed,
    /// It was denied (or the server could not answer); `reason` is the server's words.
    Denied {
        /// Why, without any secret data.
        reason: String,
    },
}

/// What a backend learned about a secret before a reveal. Holds no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealCheck {
    /// The secret's `metadata.resourceVersion`.
    pub resource_version: String,
    /// The size of the key's value in bytes.
    pub bytes: u64,
    /// The permission check's answer.
    pub permission: RevealPermission,
}

/// A reveal ready to confirm. Opaque like `ActionPlan`: only `Api::prepare_reveal` makes one,
/// so it always carries the resource version and context epoch it was prepared at. Not `Clone`:
/// revealing consumes it. Holds no value, so its `Debug` is safe (rule D7).
#[derive(Debug)]
pub struct RevealPlan {
    target: ObjectRef,
    key: String,
    resource_version: String,
    bytes: u64,
    permission: RevealPermission,
    epoch: u64,
    needs_typed_name: bool,
}

impl RevealPlan {
    pub(crate) fn new(
        target: ObjectRef,
        key: String,
        check: RevealCheck,
        epoch: u64,
        needs_typed_name: bool,
    ) -> Self {
        Self {
            target,
            key,
            resource_version: check.resource_version,
            bytes: check.bytes,
            permission: check.permission,
            epoch,
            needs_typed_name,
        }
    }

    /// The secret: context, namespace, kind and name for the dialog.
    pub fn target(&self) -> &ObjectRef {
        &self.target
    }

    /// The key that would be revealed (one key per reveal).
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The size of the key's value in bytes.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The resource version the confirmation is bound to (rule A5).
    pub fn resource_version(&self) -> &str {
        &self.resource_version
    }

    /// The sentence naming what the reveal does, shown in the confirmation (rule A4).
    pub fn effect(&self) -> String {
        format!(
            "Reveals key {} of secret {} in {} on {} for {} seconds. The value is shown on \
             screen only: it is never written to a log or sent to the assistant.",
            self.key,
            self.target.name,
            self.target.namespace.as_deref().unwrap_or("(no namespace)"),
            self.target.context,
            REVEAL_LIFETIME.as_secs(),
        )
    }

    /// The permission-check line the dialog shows, for example "Permission check: get secrets
    /// allowed".
    pub fn permission_line(&self) -> String {
        match &self.permission {
            RevealPermission::Allowed => "Permission check: get secrets allowed".to_owned(),
            RevealPermission::Denied { reason } => {
                format!("Permission check: get secrets denied ({reason})")
            }
        }
    }

    /// Whether the permission check allowed the read.
    pub fn permission_allowed(&self) -> bool {
        match &self.permission {
            RevealPermission::Allowed => true,
            RevealPermission::Denied { .. } => false,
        }
    }

    /// Whether the dialog must ask the user to type the secret's name: the context was marked
    /// protected when the plan was prepared. `Api::reveal` also checks the live flag.
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The gate's permission check: why the read may not run, or `None`.
    pub(crate) fn permission_refusal(&self) -> Option<String> {
        match &self.permission {
            RevealPermission::Allowed => None,
            RevealPermission::Denied { reason } => Some(format!(
                "the permission check for get secrets in {} was denied: {reason}",
                self.target.namespace.as_deref().unwrap_or("(no namespace)")
            )),
        }
    }
}

/// One revealed key. The value sits in a [`SecretValue`] (no `Debug`, `Display`, `Serialize` or
/// `Clone`, zeroed on drop); `Revealed` itself prints only the key and the expiry. The app drops
/// it on expiry, Hide, context switch, namespace switch and lock. It never goes into an
/// `ActionOutcome`, a tracing field, the assistant or the app log (rule D7).
pub struct Revealed {
    key: String,
    expires_at: SystemTime,
    value: SecretValue,
}

impl Revealed {
    pub(crate) fn new(key: String, expires_at: SystemTime, value: SecretValue) -> Self {
        Self {
            key,
            expires_at,
            value,
        }
    }

    /// The key that was revealed.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// When the value must be dropped: the clock's time at the reveal plus 60 seconds.
    pub fn expires_at(&self) -> SystemTime {
        self.expires_at
    }

    /// The value, for drawing on screen only.
    pub fn value(&self) -> &SecretValue {
        &self.value
    }
}

impl fmt::Debug for Revealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Revealed")
            .field("key", &self.key)
            .field("expires_at", &self.expires_at)
            .field("value", &"<hidden>")
            .finish()
    }
}
