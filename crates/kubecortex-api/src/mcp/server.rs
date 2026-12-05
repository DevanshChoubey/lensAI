//! The listener: a Unix socket, mode 0600, in a directory of mode 0700 that only the user can
//! enter. There is no TCP listener in this module or anywhere in the MCP server (rule D6); a test
//! reads the sources for one. A connection from another user id is closed before the hello.

#[cfg(unix)]
use super::McpError;
#[cfg(unix)]
use super::limits::MAX_CONNECTIONS;
#[cfg(unix)]
use super::state::Deps;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Arc;

/// The longest socket path a Unix socket address holds (`sun_path` is 108 bytes with the NUL).
#[cfg(unix)]
const MAX_SOCKET_PATH: usize = 107;

/// Where the socket goes under the user's runtime directory (`$XDG_RUNTIME_DIR` on Linux).
pub(crate) fn default_socket(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("kubecortex").join("mcp.sock")
}

/// Removes the socket file, if it is one. Never removes anything else.
pub(crate) fn remove_socket(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
            let _gone = std::fs::remove_file(path);
        }
    }
    #[cfg(not(unix))]
    {
        let _unused = path;
    }
}

/// Makes the directory (0700) and binds the socket (0600). A socket file left by a server that
/// is gone is replaced; one a running server answers on is not.
#[cfg(unix)]
pub(crate) fn bind(path: &Path) -> Result<std::os::unix::net::UnixListener, McpError> {
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    if path.as_os_str().len() > MAX_SOCKET_PATH {
        return Err(McpError::PathTooLong);
    }
    let io = |e: std::io::Error| McpError::Io(e.kind().to_string());
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io)?;
        // An existing directory keeps its mode from `create`: set it, so only the user enters.
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(io)?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(McpError::Io(
                "a file that is not a socket is in the way".to_owned(),
            ));
        }
        if UnixStream::connect(path).is_ok() {
            return Err(McpError::AlreadyRunning);
        }
        std::fs::remove_file(path).map_err(io)?;
    }
    let listener = UnixListener::bind(path).map_err(io)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io)?;
    listener.set_nonblocking(true).map_err(io)?;
    Ok(listener)
}

/// Accepts connections until aborted. Each runs its own session task.
#[cfg(unix)]
pub(crate) async fn accept_loop(
    deps: Arc<Deps>,
    listener: std::os::unix::net::UnixListener,
    owner: u32,
) {
    let Ok(listener) = tokio::net::UnixListener::from_std(listener) else {
        tracing::warn!("mcp socket could not join the runtime");
        return;
    };
    loop {
        let Ok((stream, _addr)) = listener.accept().await else {
            continue;
        };
        let same_user = stream.peer_cred().is_ok_and(|c| c.uid() == owner);
        if !same_user {
            tracing::info!("mcp connection from another user closed");
            continue;
        }
        if deps.core.connection_count() >= MAX_CONNECTIONS {
            tracing::info!("mcp connection closed: too many open");
            continue;
        }
        let _detached = tokio::spawn(super::session::serve(Arc::clone(&deps), stream));
    }
}

/// The user id that owns `path`: the only user whose connections are served.
#[cfg(unix)]
pub(crate) fn owner_of(path: &Path) -> Result<u32, McpError> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .map(|m| m.uid())
        .map_err(|e| McpError::Io(e.kind().to_string()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};

    #[test]
    fn the_socket_is_0600_in_a_0700_directory_and_is_a_unix_socket() {
        // derived: decision P6 as built (owner decision 2026-11-30) and rule D6: a local socket
        // only the user can open.
        let base = std::env::temp_dir().join(format!("lens-mcp-{}", std::process::id()));
        let path = default_socket(&base);
        let listener = bind(&path).unwrap();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        assert!(meta.file_type().is_socket());
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let dir = std::fs::metadata(path.parent().unwrap()).unwrap();
        assert_eq!(dir.permissions().mode() & 0o777, 0o700);
        // A second server on the same path is refused while the first answers.
        assert!(matches!(bind(&path), Err(McpError::AlreadyRunning)));
        // The server goes away. Another test starting a child leaves a copy of the descriptor in
        // it until its exec, so a drop alone does not end the listening; a shutdown does.
        let gone = std::os::unix::net::UnixStream::from(std::os::fd::OwnedFd::from(listener));
        let _refused_on_some_systems = gone.shutdown(std::net::Shutdown::Both);
        drop(gone);
        // A socket left behind by a server that is gone is replaced.
        let again = bind(&path).unwrap();
        drop(again);
        remove_socket(&path);
        assert!(std::fs::symlink_metadata(&path).is_err());
        let _gone = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_path_too_long_for_a_socket_address_is_refused() {
        // derived: sun_path is 108 bytes on Linux (unix(7)), so 107 bytes and the NUL.
        let long = PathBuf::from(format!("/tmp/{}", "a".repeat(200)));
        assert!(matches!(bind(&long), Err(McpError::PathTooLong)));
    }

    #[test]
    fn no_mcp_source_listens_on_tcp() {
        // derived: rule D6 and the brief: "never listen on a non-loopback address"; the server
        // listens on no TCP address at all. Reads the module sources, as the twin's no-provider
        // test does.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mcp");
        let mut read = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let code: String = text
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            for word in ["TcpListener", "TcpSocket", "0.0.0.0", "bind_tcp"] {
                // This test names the words in a string; skip its own file's literal list.
                if path.ends_with("server.rs") {
                    continue;
                }
                assert!(!code.contains(word), "{} contains {word}", path.display());
            }
            read += 1;
        }
        let server = std::fs::read_to_string(dir.join("server.rs")).unwrap();
        let before_tests = server.split("#[cfg(all(test, unix))]").next().unwrap();
        assert!(!before_tests.contains("TcpListener"));
        assert!(!before_tests.contains("TcpSocket"));
        assert!(read >= 10, "read {read} files");
    }
}
