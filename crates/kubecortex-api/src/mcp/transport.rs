//! Which transport the MCP server uses on which platform (Wave 35). The server listens on a Unix
//! socket only (rule D6: never TCP). A Windows named pipe was considered and is not built; the
//! reasons are written here once, so every place that chooses a transport says the same thing
//! (rule A1: `Unsupported` with a reason, never a weaker transport).
//!
//! The choice is a pure function of [`Platform`], so a test on Linux covers Windows; only
//! [`Platform::this`] reads the build target.

/// The platforms the transport choice distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Linux, macOS and the other Unix systems: Unix sockets, `/dev/urandom`, file modes.
    Unix,
    /// Windows.
    Windows,
    /// Any other target.
    Other,
}

impl Platform {
    /// The platform this build runs on.
    #[must_use]
    pub const fn this() -> Self {
        if cfg!(unix) {
            Self::Unix
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

/// A transport the server can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// A Unix socket in a mode 0700 directory, mode 0600, same-user only.
    UnixSocket,
}

/// Why a platform has no MCP transport.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct TransportUnsupported {
    /// What is missing, in words the user can read.
    pub reason: &'static str,
}

/// The one summary every `Unsupported` text on a platform without Unix sockets uses.
pub(crate) const UNSUPPORTED_SUMMARY: &str = "the MCP server needs a Unix socket and no other transport \
is built; on Windows a named pipe cannot be limited to the current user without unsafe code, \
tokens need a system random source this build does not read there, and the bridge cannot check \
its token file's access there";

const WINDOWS_REASON: &str = UNSUPPORTED_SUMMARY;
const OTHER_REASON: &str = "the MCP server needs a Unix socket, which this platform does not have";

/// The transport for `platform`, or why there is none.
///
/// # Errors
///
/// [`TransportUnsupported`] for every platform without Unix sockets.
pub(crate) fn support(platform: Platform) -> Result<Transport, TransportUnsupported> {
    match platform {
        Platform::Unix => Ok(Transport::UnixSocket),
        Platform::Windows => Err(TransportUnsupported {
            reason: WINDOWS_REASON,
        }),
        Platform::Other => Err(TransportUnsupported {
            reason: OTHER_REASON,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// derived: rule A1 and rule D6 (never TCP, never a weaker transport): Unix has the socket,
    /// Windows and every other target answer `Unsupported` with a reason that names what is
    /// missing. The reasons restate `docs/plans/wave-35.md` ("Findings", item 4): tokio's
    /// `create_with_security_attributes_raw` is an `unsafe fn` (tokio 1.53.1,
    /// `src/net/windows/named_pipe.rs`, read 2026-12-09), and `random_bytes` reads
    /// `/dev/urandom` only.
    #[test]
    fn only_unix_has_a_transport_and_every_other_platform_says_why() {
        assert_eq!(support(Platform::Unix), Ok(Transport::UnixSocket));
        let windows = support(Platform::Windows).unwrap_err();
        assert!(windows.reason.contains("named pipe"), "{}", windows.reason);
        assert!(windows.reason.contains("unsafe"), "{}", windows.reason);
        assert!(
            windows.reason.contains("random source"),
            "{}",
            windows.reason
        );
        let other = support(Platform::Other).unwrap_err();
        assert!(other.reason.contains("Unix socket"), "{}", other.reason);
        assert_ne!(windows, other);
    }

    /// derived: this build's platform picks the matching row (`cfg!` supplies only the input).
    #[test]
    fn this_build_follows_its_own_platform() {
        assert_eq!(support(Platform::this()).is_ok(), cfg!(unix));
    }

    /// derived: the texts every refusal shows are the transport's reason, not a second wording.
    #[test]
    fn the_error_texts_carry_the_windows_reason() {
        assert_eq!(
            super::super::McpError::Unsupported.to_string(),
            UNSUPPORTED_SUMMARY
        );
        assert_eq!(
            super::super::bridge::BridgeError::Unsupported.to_string(),
            UNSUPPORTED_SUMMARY
        );
    }
}
