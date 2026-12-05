//! The assistant's API key (rule D7). The type has no `Debug`, `Clone`, `Display` or `Serialize`,
//! so it cannot reach a log, a trace field, an error or a second copy by accident, and its bytes
//! are overwritten when it is dropped (best effort, like `kubecortex_core::SecretValue`: safe Rust only).
//!
//! The key is never in `settings.toml`. It lives in the OS keychain ([`crate::assistant::KeyVault`])
//! and is read only to build a request header, which the transport marks sensitive.

use kubecortex_core::SecretValue;

/// An API key.
pub struct ApiKey(SecretValue);

impl ApiKey {
    /// Wraps a pasted key, trimming surrounding whitespace. `None` for an empty key. The string is
    /// taken as it is, so the caller should not keep a copy.
    pub fn new(text: String) -> Option<Self> {
        let mut bytes = text.into_bytes();
        let end = bytes
            .iter()
            .rposition(|b| !b.is_ascii_whitespace())
            .map_or(0, |last| last.saturating_add(1));
        let start = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(0);
        if start >= end {
            kubecortex_core::zero_in_place(&mut bytes);
            return None;
        }
        bytes.truncate(end);
        bytes.drain(..start);
        // A key that is not text cannot be sent in a header.
        if std::str::from_utf8(&bytes).is_err() {
            kubecortex_core::zero_in_place(&mut bytes);
            return None;
        }
        Some(Self(SecretValue::new(bytes)))
    }

    /// The key as text, for the one place that builds the request header.
    pub(crate) fn expose(&self) -> &str {
        std::str::from_utf8(self.0.expose()).unwrap_or_default()
    }

    /// `text` with every copy of the key replaced by `[key]`, for a provider's message that
    /// echoes what it was sent. Only a whole key is found: a provider that prints a masked
    /// fragment is not caught, which is why such text is shown once and never logged.
    pub(crate) fn redact(&self, text: &str) -> String {
        let key = self.expose();
        if key.is_empty() {
            return text.to_owned();
        }
        text.replace(key, "[key]")
    }

    /// How many bytes the key has.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the key is empty (never true for a key made by [`ApiKey::new`]).
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surrounding_whitespace_is_trimmed_and_an_empty_key_is_refused() {
        // provenance: derived from how a key is pasted: a trailing newline is not part of the key.
        let key = ApiKey::new("  sk-test-0001\n".to_owned());
        assert_eq!(key.as_ref().map(ApiKey::expose), Some("sk-test-0001"));
        assert!(ApiKey::new(" \n\t".to_owned()).is_none());
        assert!(ApiKey::new(String::new()).is_none());
    }

    #[test]
    fn a_key_has_no_debug_so_a_container_cannot_print_it() {
        // provenance: derived from rule D7. This is a compile-time property; the test pins the
        // runtime half: the length is the only thing the type reports about itself.
        let key = ApiKey::new("sk-test-0002".to_owned());
        assert_eq!(key.map(|k| k.len()), Some(12));
    }

    #[test]
    fn redact_replaces_every_whole_copy_of_the_key() {
        // provenance: derived from rule D7: a provider's echo of the key is replaced wherever it
        // appears; text without the key is unchanged.
        let Some(key) = ApiKey::new("sk-test-0005".to_owned()) else {
            panic!("a key");
        };
        assert_eq!(
            key.redact("bad sk-test-0005, again sk-test-0005."),
            "bad [key], again [key]."
        );
        assert_eq!(key.redact("nothing here"), "nothing here");
    }
}
