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

pub(crate) mod args;
pub mod bridge;
pub(crate) mod dispatch;
pub(crate) mod jsonrpc;
pub(crate) mod limits;
pub(crate) mod propose;
pub(crate) mod registry;
pub(crate) mod reply;
pub(crate) mod server;
pub(crate) mod session;
pub(crate) mod state;
pub(crate) mod token;
pub(crate) mod tools;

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
    #[error("another lens-oss MCP server is already listening on that socket")]
    AlreadyRunning,
    /// This platform has no Unix sockets.
    #[error("the MCP server needs Unix sockets, which this platform does not have yet")]
    Unsupported,
    /// No client has that id.
    #[error("there is no MCP client with that id")]
    UnknownClient,
    /// The client's name is empty.
    #[error("an MCP client needs a name")]
    EmptyName,
    /// The socket path is longer than a Unix socket address holds (107 bytes).
    #[error("the socket path is longer than a Unix socket address holds")]
    PathTooLong,
    /// The app's runtime is gone.
    #[error("the app's background runtime is not running")]
    NoRuntime,
}
