//! The MCP server (decision P6, owner decision 2026-11-30: build): MCP clients the user registers
//! read what the app reads and propose changes the user confirms in the app (rules A4, A10).
//!
//! - Off by default; started and stopped only by the user (`Api::mcp_start`, `Api::mcp_stop`).
//! - A Unix socket in the user's runtime directory, mode 0600 in a 0700 directory. Never a TCP
//!   port, on any address (rule D6). MCP clients spawn the stdio bridge, which connects to it.
//! - Each client has its own bearer token, compared in constant time, never logged (rule D7).
//! - No context is exposed until the user exposes it; a call for another context is refused.
//! - Reads return the Api's own values: `Unsupported` stays `Unsupported` (rule A1). No Secret
//!   value is ever returned, only key names.
//! - A proposal tool records a pending proposal and returns its id at once. Nothing is written
//!   until the user opens it, sees the same confirmation a click shows, and confirms.

// A session (the protocol, the tools, the proposals) runs only over the Unix socket. On other
// platforms `Api::mcp_start` returns `McpError::Unsupported` (rule A1), so the session modules
// are built there only for the tests, which drive a session over an in-memory pipe.

#[cfg(any(unix, test))]
pub(crate) mod args;
pub mod bridge;
#[cfg(any(unix, test))]
pub(crate) mod channel;
#[cfg(any(unix, test))]
pub(crate) mod dispatch;
#[cfg(any(unix, test))]
pub(crate) mod issues;
#[cfg(any(unix, test))]
pub(crate) mod jsonrpc;
pub(crate) mod limits;
pub(crate) mod names;
#[cfg(any(unix, test))]
pub(crate) mod propose;
pub(crate) mod registry;
#[cfg(any(unix, test))]
pub(crate) mod reply;
pub(crate) mod server;
#[cfg(any(unix, test))]
pub(crate) mod session;
pub(crate) mod state;
pub(crate) mod token;
#[cfg(any(unix, test))]
pub(crate) mod tools;
pub(crate) mod transport;

pub use names::{MCP_NAME_MAX, check_mcp_client_name};
pub use token::{McpToken, TokenError};

/// Why an MCP request from the app could not be done.
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    /// The socket or its directory could not be made.
    #[error("the MCP socket could not be set up: {0}")]
    Io(String),
    /// A token could not be made.
    #[error(transparent)]
    Token(#[from] TokenError),
    /// Another server already listens on the socket.
    #[error("another KubeCortex AI MCP server is already listening on that socket")]
    AlreadyRunning,
    /// This platform has no Unix sockets, and no other transport is built
    /// ([`crate::Api::mcp_transport`] says why).
    #[error("{}", transport::UNSUPPORTED_SUMMARY)]
    Unsupported,
    /// No client has that id.
    #[error("there is no MCP client with that id")]
    UnknownClient,
    /// The client's name is empty.
    #[error("an MCP client needs a name")]
    EmptyName,
    /// The client's name has a character other than a letter, a digit, a dot, a dash or an
    /// underscore, or is longer than [`MCP_NAME_MAX`].
    #[error("a client name holds only letters, digits, dots, dashes and underscores, up to 40")]
    BadName,
    /// Another client already has that name (whatever its case).
    #[error("a client named {name} already has a token")]
    NameTaken {
        /// The name in use, as that client has it.
        name: String,
    },
    /// The socket path is longer than a Unix socket address holds (107 bytes).
    #[error("the socket path is longer than a Unix socket address holds")]
    PathTooLong,
    /// The app's runtime is gone.
    #[error("the app's background runtime is not running")]
    NoRuntime,
}
