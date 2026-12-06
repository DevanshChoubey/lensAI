//! Live-cluster end-to-end support for kubecortex-api. Run only by `e2e/run.sh` (rules E1, E4).
//!
//! Safety first: every [`Harness`] runs [`check_target`] before it makes an `Api`, and every
//! `kubectl` or `helm` child it starts names the pinned kubeconfig AND the context. The owner's
//! real clusters live in `~/.kube/config`; nothing here may ever reach them.

use kubecortex_api::{Api, KubeBackend, Ticket, TicketPoll, Watch, kubeconfig_paths};
use kubecortex_core::{ContextId, ContextInfo, NamespaceScope, QueryResult, SystemClock};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub mod scenario;

/// The context `run.sh` builds when `E2E_CLUSTER` is not set.
pub const DEFAULT_CONTEXT: &str = "kind-kubecortex-e2e";

/// How long a test waits for the cluster to show something before it fails.
pub const WAIT: Duration = Duration::from_secs(60);

/// Why the harness refused to touch a cluster.
#[derive(Debug, PartialEq, Eq)]
pub enum GuardError {
    /// The wanted context is not `kind-<name>`.
    NotAKindContext(String),
    /// More or fewer than one kubeconfig file is in play.
    NotExactlyOneKubeconfig(usize),
    /// The kubeconfig is the user's default `~/.kube/config`.
    DefaultKubeconfig(PathBuf),
    /// The kubeconfig holds no context at all.
    NoContexts,
    /// The kubeconfig holds a context that is not a `kind-*` one.
    ForeignContext(String),
    /// The wanted context is not in the kubeconfig.
    MissingContext(String),
    /// The kubeconfig's current context is a different one.
    WrongCurrentContext {
        /// What the kubeconfig says is current.
        current: Option<String>,
        /// What the suite wants.
        wanted: String,
    },
    /// The wanted context's API server is not on this machine.
    ServerNotLoopback(String),
}

impl std::fmt::Display for GuardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "e2e guard refused: {self:?}")
    }
}

impl std::error::Error for GuardError {}

/// The few facts about a kubeconfig context the guard needs.
#[derive(Debug, Clone)]
pub struct ContextFacts {
    /// Context name.
    pub name: String,
    /// The API server URL.
    pub server: String,
    /// Whether it is the kubeconfig's current context.
    pub is_current: bool,
}

impl From<&ContextInfo> for ContextFacts {
    fn from(info: &ContextInfo) -> Self {
        Self {
            name: info.id.as_str().to_owned(),
            server: info.server.clone(),
            is_current: info.is_current,
        }
    }
}

fn is_loopback(server: &str) -> bool {
    let rest = server.split_once("://").map_or(server, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or("");
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => host,
        _ => authority,
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// The checks that need no cluster: the wanted name and the kubeconfig file.
///
/// # Errors
///
/// A [`GuardError`] naming the first rule that failed.
pub fn check_inputs(
    expected: &str,
    paths: &[PathBuf],
    home: Option<&Path>,
) -> Result<(), GuardError> {
    if !expected.starts_with("kind-") || expected.len() <= "kind-".len() {
        return Err(GuardError::NotAKindContext(expected.to_owned()));
    }
    let [path] = paths else {
        return Err(GuardError::NotExactlyOneKubeconfig(paths.len()));
    };
    if let Some(home) = home
        && path == &home.join(".kube").join("config")
    {
        return Err(GuardError::DefaultKubeconfig(path.clone()));
    }
    Ok(())
}

/// Decides whether the suite may talk to `expected`. Pure, so a test can prove it refuses.
///
/// # Errors
///
/// A [`GuardError`] naming the first rule that failed.
pub fn check_target(
    expected: &str,
    paths: &[PathBuf],
    home: Option<&Path>,
    contexts: &[ContextFacts],
) -> Result<(), GuardError> {
    check_inputs(expected, paths, home)?;
    if contexts.is_empty() {
        return Err(GuardError::NoContexts);
    }
    if let Some(foreign) = contexts.iter().find(|c| !c.name.starts_with("kind-")) {
        return Err(GuardError::ForeignContext(foreign.name.clone()));
    }
    let Some(target) = contexts.iter().find(|c| c.name == expected) else {
        return Err(GuardError::MissingContext(expected.to_owned()));
    };
    let current = contexts.iter().find(|c| c.is_current);
    if current.map(|c| c.name.as_str()) != Some(expected) {
        return Err(GuardError::WrongCurrentContext {
            current: current.map(|c| c.name.clone()),
            wanted: expected.to_owned(),
        });
    }
    if !is_loopback(&target.server) {
        return Err(GuardError::ServerNotLoopback(target.server.clone()));
    }
    Ok(())
}

/// Waits for a ticket's answer, polling like the UI does, and fails the test after [`WAIT`].
pub fn await_ticket<T>(mut ticket: Ticket<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        match ticket.poll() {
            TicketPoll::Ready(value) => return value,
            TicketPoll::Lost => panic!("the ticket was lost"),
            TicketPoll::Pending => {}
        }
        assert!(Instant::now() < deadline, "no answer within {WAIT:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Polls `check` until it returns a value; fails with `what` and the last note after `timeout`.
pub fn eventually<T>(
    what: &str,
    timeout: Duration,
    mut check: impl FnMut() -> Result<T, String>,
) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        match check() {
            Ok(value) => return value,
            Err(note) => {
                assert!(
                    Instant::now() < deadline,
                    "timed out after {timeout:?} waiting for {what}; last state: {note}"
                );
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Waits until a list watch's rows satisfy `ok`, and returns them.
pub fn watch_rows<T: Clone>(watch: &Watch<T>, what: &str, ok: impl Fn(&[T]) -> bool) -> Vec<T> {
    eventually(what, WAIT, || match watch.latest().as_deref() {
        None => Err("no result yet".to_owned()),
        Some(QueryResult::Value(snapshot)) if ok(&snapshot.value) => Ok(snapshot.value.clone()),
        Some(QueryResult::Value(snapshot)) => {
            Err(format!("{} rows, none matching", snapshot.value.len()))
        }
        Some(QueryResult::Unsupported { reason }) => Err(format!("unsupported: {reason}")),
        Some(QueryResult::Error(error)) => Err(format!("error: {}", error.message)),
    })
}

/// A real `KubeBackend` behind the real `Api`, aimed at the kind cluster and nothing else.
pub struct Harness {
    /// The facade under test.
    pub api: Api,
    /// The one context the suite may use.
    pub context: ContextId,
    kubeconfig: PathBuf,
}

impl Harness {
    /// Loads the kubeconfig the way the app does (`KUBECONFIG`, then `~/.kube/config`), runs the
    /// guard, and only then returns a handle to the cluster.
    ///
    /// # Panics
    ///
    /// When the guard refuses, so a test never runs against another cluster.
    pub fn connect() -> Self {
        match Self::try_connect() {
            Ok(harness) => harness,
            Err(error) => panic!("{error}"),
        }
    }

    /// [`Harness::connect`] without the panic.
    ///
    /// # Errors
    ///
    /// The [`GuardError`] when the target is not the kind cluster.
    pub fn try_connect() -> Result<Self, GuardError> {
        let expected = std::env::var("E2E_CONTEXT").unwrap_or_else(|_| DEFAULT_CONTEXT.to_owned());
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let env_kubeconfig = std::env::var_os("KUBECONFIG");
        let paths = kubeconfig_paths(env_kubeconfig.as_deref(), home.as_deref());
        // The pinned file from run.sh must be the one in use.
        if let Some(pinned) = std::env::var_os("E2E_KUBECONFIG")
            && paths.as_slice() != [PathBuf::from(pinned)]
        {
            return Err(GuardError::NotExactlyOneKubeconfig(paths.len()));
        }
        // Before any backend exists.
        check_inputs(&expected, &paths, home.as_deref())?;
        let backend = Arc::new(KubeBackend::new_with_clock(
            paths.clone(),
            Arc::new(SystemClock),
        ));
        let api = Api::new(backend, Arc::new(SystemClock), Arc::new(|| {}))
            .map_err(|_| GuardError::NoContexts)?;
        let listed = await_ticket(api.list_contexts()).map_err(|_| GuardError::NoContexts)?;
        let facts: Vec<ContextFacts> = listed.iter().map(ContextFacts::from).collect();
        check_target(&expected, &paths, home.as_deref(), &facts)?;
        Ok(Self {
            api,
            context: ContextId(expected),
            kubeconfig: paths.into_iter().next().unwrap_or_default(),
        })
    }

    /// `All` namespaces.
    pub fn all() -> NamespaceScope {
        NamespaceScope::All
    }

    /// One namespace.
    pub fn ns(name: &str) -> NamespaceScope {
        NamespaceScope::One(name.to_owned())
    }

    fn command(&self, program: &str, context_flag: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("KUBECONFIG", &self.kubeconfig)
            .env_remove("HELM_KUBECONTEXT")
            .arg("--kubeconfig")
            .arg(&self.kubeconfig)
            .arg(context_flag)
            .arg(self.context.as_str());
        command
    }

    /// Runs `kubectl` against the guarded context.
    pub fn kubectl(&self, args: &[&str]) -> Output {
        let mut command = self.command("kubectl", "--context");
        command.args(args);
        command
            .output()
            .unwrap_or_else(|e| panic!("kubectl did not start: {e}"))
    }

    /// Runs `helm` against the guarded context.
    pub fn helm(&self, args: &[&str]) -> Output {
        let mut command = self.command("helm", "--kube-context");
        command.args(args);
        command
            .output()
            .unwrap_or_else(|e| panic!("helm did not start: {e}"))
    }
}

/// Stdout and stderr of a finished child, for assertion messages.
pub fn text_of(output: &Output) -> String {
    format!(
        "status {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[cfg(test)]
mod tests;
