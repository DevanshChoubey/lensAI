//! A value that must not reach a log, an error or a file (rule D7).

use std::fmt;

/// A token, password or secret key typed by the user or read from the keychain. It has no `Display` and prints as `<redacted>` in `Debug`,
/// so formatting one by mistake leaks nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps `value`.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Whether there is nothing but spaces (a paste that missed).
    #[must_use]
    pub(crate) fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }

    /// The value, for the one place that sends it.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn a_secret_never_prints() {
        // provenance: derived from rule D7 (secrets never reach logs or errors).
        let secret = Secret::new("example-token-value");
        assert!(!format!("{secret:?}").contains("example-token"));
        assert!(!format!("{:?}", Some(&secret)).contains("example-token"));
        assert_eq!(secret.expose(), "example-token-value");
    }
}
