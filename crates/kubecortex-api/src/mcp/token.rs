//! The bearer token each MCP client presents (rule D7): 32 random bytes from the operating
//! system, written as 64 hex digits, compared in constant time, never in `Debug`, a log or an
//! error, and zeroed when dropped.

use std::fmt;

/// How many random bytes a token holds.
#[cfg(unix)]
const TOKEN_BYTES: usize = 32;

/// A client's bearer token. Deliberately has no `Display`, `Serialize`, `Clone`, `PartialEq` or
/// `Hash`, so it cannot reach a log, a trace field or a comparison that leaks timing. Shown once
/// to the user ([`McpToken::expose`]) and written only to a 0600 client config.
pub struct McpToken {
    hex: Vec<u8>,
}

impl fmt::Debug for McpToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("McpToken(redacted)")
    }
}

impl Drop for McpToken {
    fn drop(&mut self) {
        zero(&mut self.hex);
    }
}

/// Overwrites `bytes` with zeros. Best effort, as for `SecretValue`: the write is hidden from the
/// optimiser with [`std::hint::black_box`].
pub(crate) fn zero(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        *b = 0;
    }
    let _seen = std::hint::black_box(&*bytes);
}

/// Why a token could not be made.
#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    /// The system's random source could not be read.
    #[error("the system random source could not be read: {0}")]
    Random(String),
    /// This platform has no random source the app reads yet (only Unix is supported).
    #[error("MCP tokens are not supported on this platform yet")]
    Unsupported,
}

impl McpToken {
    /// A new token from the system's random source. Never from the time or the process id.
    ///
    /// # Errors
    ///
    /// [`TokenError`] when the random source cannot be read.
    pub(crate) fn generate() -> Result<Self, TokenError> {
        let mut raw = random_bytes()?;
        let token = Self::from_raw(&raw);
        zero(&mut raw);
        Ok(token)
    }

    fn from_raw(raw: &[u8]) -> Self {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut hex = Vec::with_capacity(raw.len().saturating_mul(2));
        for b in raw {
            hex.push(DIGITS.get(usize::from(b >> 4)).copied().unwrap_or(b'0'));
            hex.push(DIGITS.get(usize::from(b & 0x0f)).copied().unwrap_or(b'0'));
        }
        Self { hex }
    }

    /// A token with a known value, for tests.
    #[cfg(test)]
    pub(crate) fn for_test(text: &str) -> Self {
        Self {
            hex: text.as_bytes().to_vec(),
        }
    }

    /// The token's text, to show the user once or write into a 0600 client config. Never log
    /// it.
    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.hex).unwrap_or_default()
    }

    /// A second copy, for the registry. Crate-only, so no caller can multiply copies.
    pub(crate) fn duplicate(&self) -> Self {
        Self {
            hex: self.hex.clone(),
        }
    }

    /// Whether `presented` is this token. Constant time in the token's length: every byte is
    /// compared whatever the first difference, and a length difference is folded in too.
    #[cfg(any(unix, test))]
    pub(crate) fn matches(&self, presented: &[u8]) -> bool {
        let mut diff = u8::from(self.hex.len() != presented.len());
        for (i, mine) in self.hex.iter().enumerate() {
            let theirs = presented.get(i).copied().unwrap_or(0);
            diff |= mine ^ theirs;
        }
        std::hint::black_box(diff) == 0
    }
}

#[cfg(unix)]
fn random_bytes() -> Result<Vec<u8>, TokenError> {
    use std::io::Read;
    let mut raw = vec![0_u8; TOKEN_BYTES];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut raw))
        .map_err(|e| TokenError::Random(e.kind().to_string()))?;
    Ok(raw)
}

#[cfg(not(unix))]
fn random_bytes() -> Result<Vec<u8>, TokenError> {
    Err(TokenError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_token_is_64_hex_digits_and_two_differ() {
        // derived: TOKEN_BYTES (32 bytes, 256 bits) written as two lowercase hex digits each.
        let a = McpToken::generate().unwrap();
        let b = McpToken::generate().unwrap();
        assert_eq!(a.expose().len(), 64);
        assert!(a.expose().bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a.expose(), b.expose());
    }

    #[test]
    fn matching_needs_every_byte_and_the_length() {
        // derived: a bearer token matches only itself (rule D7).
        let t = McpToken::for_test("abc123");
        assert!(t.matches(b"abc123"));
        assert!(!t.matches(b"abc124"));
        assert!(!t.matches(b"abc12"));
        assert!(!t.matches(b"abc1234"));
        assert!(!t.matches(b""));
    }

    #[cfg(unix)]
    #[test]
    fn the_token_never_appears_in_debug() {
        // derived: rule D7: tokens never reach logs, and Debug is what logs print.
        let t = McpToken::generate().unwrap();
        let shown = format!("{t:?} {:?}", Some(&t));
        assert!(!shown.contains(t.expose()), "{shown}");
        assert_eq!(format!("{t:?}"), "McpToken(redacted)");
    }

    #[cfg(not(unix))]
    #[test]
    fn without_a_unix_random_source_a_token_is_a_typed_unsupported_error() {
        // derived: rule A1 (an unhandled case is `Unsupported` with a reason, never a weaker
        // token): the random source read is /dev/urandom, which only Unix has.
        assert!(matches!(McpToken::generate(), Err(TokenError::Unsupported)));
        assert!(!TokenError::Unsupported.to_string().is_empty());
    }
}
