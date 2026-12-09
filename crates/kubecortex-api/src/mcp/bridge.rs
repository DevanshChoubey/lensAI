//! The stdio bridge an MCP client spawns (`kubecortex-mcp-bridge`): it connects to the running app's
//! socket, sends the hello with the client's token, then copies the client's stdin to the socket
//! and the socket to stdout, line for line. Standard library only; no network, no TCP.
//!
//! The token comes from the `KUBECORTEX_MCP_TOKEN` environment variable (else `LENSAI_MCP_TOKEN`, its
//! name before the rename) or from a file of mode 0600
//! named by `--token-file`, never from the command line, where other users could read it in the
//! process list (rule D7). It is never printed.

#[cfg(unix)]
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The variable the token is read from.
pub const TOKEN_ENV: &str = "KUBECORTEX_MCP_TOKEN";

/// Why the bridge stopped.
#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    /// The command line was not `--socket PATH [--token-file PATH]`.
    #[error("usage: kubecortex-mcp-bridge --socket PATH [--token-file PATH]; token in {TOKEN_ENV}")]
    Usage,
    /// No token was given.
    #[error("no token: set {TOKEN_ENV} or pass --token-file")]
    NoToken,
    /// The token file can be read by other users.
    #[error("the token file must have mode 0600")]
    TokenFileMode,
    /// The socket or a stream failed.
    #[error("the bridge stopped: {0}")]
    Io(String),
    /// This platform has no Unix sockets, and no other transport is built
    /// ([`crate::Api::mcp_transport`] says why).
    #[error("{}", super::transport::UNSUPPORTED_SUMMARY)]
    Unsupported,
}

fn io(e: &std::io::Error) -> BridgeError {
    BridgeError::Io(e.kind().to_string())
}

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeArgs {
    /// The app's socket.
    pub socket: PathBuf,
    /// A file holding the token, when it is not in the environment.
    pub token_file: Option<PathBuf>,
}

impl BridgeArgs {
    /// Reads `--socket PATH` and an optional `--token-file PATH`. Anything else is refused,
    /// a `--token` flag among them.
    ///
    /// # Errors
    ///
    /// [`BridgeError::Usage`] for any other command line.
    pub fn parse(args: &[String]) -> Result<Self, BridgeError> {
        let mut socket = None;
        let mut token_file = None;
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it.next().ok_or(BridgeError::Usage)?;
            match flag.as_str() {
                "--socket" if socket.is_none() => socket = Some(PathBuf::from(value)),
                "--token-file" if token_file.is_none() => token_file = Some(PathBuf::from(value)),
                _ => return Err(BridgeError::Usage),
            }
        }
        Ok(Self {
            socket: socket.ok_or(BridgeError::Usage)?,
            token_file,
        })
    }
}

/// The token: the environment's, else the file's first line. A file another user can read is
/// refused.
///
/// # Errors
///
/// [`BridgeError::NoToken`], [`BridgeError::TokenFileMode`] or [`BridgeError::Io`].
pub fn token(env: Option<String>, file: Option<&Path>) -> Result<String, BridgeError> {
    if let Some(t) = env.filter(|t| !t.trim().is_empty()) {
        return Ok(t.trim().to_owned());
    }
    let path = file.ok_or(BridgeError::NoToken)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .map_err(|e| io(&e))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(BridgeError::TokenFileMode);
        }
    }
    let text = std::fs::read_to_string(path).map_err(|e| io(&e))?;
    text.lines()
        .next()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .ok_or(BridgeError::NoToken)
}

/// The first line the bridge sends.
#[cfg(any(unix, test))]
pub(crate) fn hello_line(token: &str) -> String {
    let mut line = serde_json::json!({"lens_mcp_hello": 1, "token": token}).to_string();
    line.push('\n');
    line
}

/// Copies lines from `from` to `to` until `from` ends.
#[cfg(unix)]
fn pump(from: impl Read, mut to: impl Write) -> Result<(), BridgeError> {
    let mut reader = BufReader::new(from);
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line).map_err(|e| io(&e))?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&line).map_err(|e| io(&e))?;
        to.flush().map_err(|e| io(&e))?;
    }
}

/// Runs the bridge over `stdin` and `stdout` until either side closes.
///
/// # Errors
///
/// A [`BridgeError`] saying why it stopped.
#[cfg(unix)]
pub fn run(
    args: &BridgeArgs,
    token: &str,
    stdin: impl Read + Send + 'static,
    stdout: impl Write,
) -> Result<(), BridgeError> {
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(&args.socket).map_err(|e| io(&e))?;
    stream
        .write_all(hello_line(token).as_bytes())
        .map_err(|e| io(&e))?;
    let writer = stream.try_clone().map_err(|e| io(&e))?;
    let _upstream = std::thread::spawn(move || {
        let result = pump(stdin, &writer);
        // The client closed stdin: tell the app no more is coming.
        let _closed = writer.shutdown(std::net::Shutdown::Write);
        result
    });
    pump(&stream, stdout)
}

/// No Unix sockets on this platform.
///
/// # Errors
///
/// Always [`BridgeError::Unsupported`].
#[cfg(not(unix))]
pub fn run(
    _args: &BridgeArgs,
    _token: &str,
    _stdin: impl Read + Send + 'static,
    _stdout: impl Write,
) -> Result<(), BridgeError> {
    Err(BridgeError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_is_never_taken_from_the_command_line() {
        // derived: rule D7 (a process's arguments are readable by other users via /proc).
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(matches!(
            BridgeArgs::parse(&args(&["--socket", "/run/x.sock", "--token", "t"])),
            Err(BridgeError::Usage)
        ));
        let ok = BridgeArgs::parse(&args(&["--socket", "/run/x.sock"])).unwrap();
        assert_eq!(ok.socket, PathBuf::from("/run/x.sock"));
        assert!(matches!(token(None, None), Err(BridgeError::NoToken)));
        assert_eq!(token(Some(" abc \n".to_owned()), None).unwrap(), "abc");
    }

    #[cfg(unix)]
    #[test]
    fn a_token_file_others_can_read_is_refused() {
        // derived: rule D7; 0600 as for the scoped kubeconfig.
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("lens-bridge-token-{}", std::process::id()));
        std::fs::write(&path, "abc\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            token(None, Some(&path)),
            Err(BridgeError::TokenFileMode)
        ));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(token(None, Some(&path)).unwrap(), "abc");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_hello_is_one_json_line() {
        // derived: this design's hello (docs/plans/ai-tools.md).
        let line = hello_line("t0k");
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1);
        let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["lens_mcp_hello"], 1);
    }

    /// derived (channels reference, read 2026-12-09: Claude Code spawns the channel server over
    /// stdio, so the bridge is what Claude Code talks to): a line the app writes without being
    /// asked, such as a `notifications/claude/channel` event, reaches the client's stdout
    /// unchanged and in order, and the hello is the first thing the app reads.
    #[cfg(unix)]
    #[test]
    fn a_line_the_app_sends_unasked_reaches_stdout_unchanged() {
        use std::io::{BufRead as _, Write as _};
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("lens-bridge-push-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let event =
            r#"{"jsonrpc":"2.0","method":"notifications/claude/channel","params":{"content":"x"}}"#;
        let app = std::thread::spawn(move || {
            let (mut stream, _addr) = listener.accept().unwrap();
            let mut hello = String::new();
            std::io::BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut hello)
                .unwrap();
            writeln!(stream, "{event}").unwrap();
            writeln!(stream, "{event}").unwrap();
            hello
        });
        let args = BridgeArgs {
            socket,
            token_file: None,
        };
        let mut out = Vec::new();
        run(&args, "t0k", std::io::empty(), &mut out).unwrap();
        let hello = app.join().unwrap();
        assert_eq!(hello, hello_line("t0k"));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("{event}\n{event}\n")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
