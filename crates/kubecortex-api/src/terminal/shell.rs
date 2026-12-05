//! Which shell a pod exec runs, and what happens when the container has none (rules A1, A3, D7).
//!
//! A shell exec asks for the shells in [`SHELLS`] one at a time. It moves on to the next only when
//! the container runtime says the program it was asked for does not exist ([`classify`]); any
//! other failure stops the walk and is shown, so a permission error or a dead pod is never hidden
//! behind "no shell". When every shell is missing the result is [`ExecError::NoShell`], with the
//! shells tried in order, and the session shows a state of its own instead of a runtime dump.
//!
//! The runtime's wording was observed on a kind node (containerd 1.7.15 with runc, Kubernetes
//! 1.30.0, 2026-11-29); other runtimes' wording is not recognised and is shown as it came
//! (pending, recorded in `docs/interface-requests.md`).

use kubecortex_core::{NoShell, ObjectRef, QueryError};
use std::future::Future;

/// The shells tried, in order. All are absolute paths so the container's `PATH` cannot change what
/// runs.
///
/// 1. `/bin/sh`: POSIX requires it; Debian, Ubuntu, Alpine (`BusyBox`) and most images have it.
/// 2. `/bin/bash`: images that ship bash but, rarely, no `/bin/sh`.
/// 3. `/busybox/sh`: distroless `:debug` and other `BusyBox`-only images, which keep `BusyBox` in
///    `/busybox`.
/// 4. `/bin/ash`: `BusyBox` images with an `ash` applet link but no `sh`.
pub const SHELLS: [&str; 4] = ["/bin/sh", "/bin/bash", "/busybox/sh", "/bin/ash"];

/// What a pod exec runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecCommand {
    /// A shell, chosen from [`SHELLS`].
    Shell,
    /// This exact command. Never falls back to anything else (a node shell's `nsenter ...`).
    Explicit(Vec<String>),
}

/// Why a shell exec could not give the user a shell.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExecError {
    /// The runtime reported every shell in the list as missing.
    #[error("container {container} has no shell (tried {})", tried.join(", "))]
    NoShell {
        /// The container.
        container: String,
        /// The shells tried, in order.
        tried: Vec<String>,
    },
}

/// What the runtime said about starting one program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExecFailure {
    /// The program does not exist in the container.
    ExecutableNotFound,
    /// Anything else, including wording this code has not observed.
    Other,
}

/// Reads a runtime's failure message for `program`. Only the two forms observed from runc under
/// containerd count, and only when they name `program` itself:
///
/// - `exec: "sh": executable file not found in $PATH` (a bare name searched in `PATH`)
/// - `exec: "/bin/sh": stat /bin/sh: no such file or directory` (an absolute path)
pub(crate) fn classify(program: &str, message: &str) -> ExecFailure {
    let head = format!("exec: \"{program}\": ");
    let Some(at) = message.find(&head) else {
        return ExecFailure::Other;
    };
    let rest = message.get(at.saturating_add(head.len())..).unwrap_or("");
    let stat = format!("stat {program}: no such file or directory");
    if rest.starts_with("executable file not found in $PATH") || rest.starts_with(&stat) {
        ExecFailure::ExecutableNotFound
    } else {
        ExecFailure::Other
    }
}

/// Collapses a message the API server built by wrapping the same prefix twice
/// ("Internal error occurred: Internal error occurred: ...") into one. Only neighbouring
/// identical `": "` parts are merged, so no cause is lost. The runtime's messages carry no
/// credentials (rule D7); nothing else is changed.
pub(crate) fn tidy(message: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for part in message.split(": ") {
        if kept.last() != Some(&part) {
            kept.push(part);
        }
    }
    kept.join(": ")
}

/// A word safe to paste into a POSIX shell: left as it is when it only has ordinary characters,
/// otherwise single-quoted.
fn shell_word(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/@=,+-".contains(c));
    if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// The `kubectl debug` command for a container, to copy. Never run by the app: it adds a debug
/// container to the pod, which changes it (rule A4).
pub(crate) fn debug_command(target: &ObjectRef, container: &str) -> String {
    let mut parts = vec![
        "kubectl".to_owned(),
        "--context".to_owned(),
        shell_word(&target.context.0),
    ];
    if let Some(namespace) = &target.namespace {
        parts.push("-n".to_owned());
        parts.push(shell_word(namespace));
    }
    parts.extend([
        "debug".to_owned(),
        "-it".to_owned(),
        shell_word(&target.name),
        "--image=busybox:1.36".to_owned(),
        format!("--target={}", shell_word(container)),
    ]);
    parts.join(" ")
}

/// The typed state a session shows when no shell exists.
pub(crate) fn no_shell_state(target: &ObjectRef, container: &str, tried: Vec<String>) -> NoShell {
    NoShell {
        target: target.clone(),
        container: container.to_owned(),
        tried,
        debug_command: debug_command(target, container),
    }
}

/// How one attempt to start a shell went.
pub(crate) enum Attempt<T> {
    /// The shell started (or ended for a reason other than being missing): the walk is over.
    Ran(T),
    /// The runtime said this shell does not exist.
    Missing,
}

/// What the walk found.
pub(crate) enum Selection<T> {
    /// A shell started.
    Running(T),
    /// Every shell was missing.
    NoShell(ExecError),
}

/// Tries [`SHELLS`] in order with `attempt` and stops at the first that does not report
/// [`Attempt::Missing`]. An `Err` from `attempt` stops the walk and is returned.
#[expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; the walk is awaited once"
)]
pub(crate) async fn first_shell<T, F, Fut>(
    container: &str,
    mut attempt: F,
) -> Result<Selection<T>, QueryError>
where
    F: FnMut(&'static str) -> Fut,
    Fut: Future<Output = Result<Attempt<T>, QueryError>>,
{
    for shell in SHELLS {
        if let Attempt::Ran(found) = attempt(shell).await? {
            return Ok(Selection::Running(found));
        }
    }
    Ok(Selection::NoShell(ExecError::NoShell {
        container: container.to_owned(),
        tried: SHELLS.iter().map(|s| (*s).to_owned()).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNERS_REPORT: &str = "Internal error occurred: Internal error occurred: error executing command in container: failed to exec in container: failed to start exec \"0123abcd\": OCI runtime exec failed: exec failed: unable to start container process: exec: \"sh\": executable file not found in $PATH";

    #[test]
    fn the_two_observed_not_found_forms_are_recognised_for_their_own_program() {
        // observed: kubectl exec against a registry.k8s.io/pause:3.7 container, kind v1.30.0 node
        // (containerd 1.7.15, runc), 2026-11-29: bare `sh` gave `exec: "sh": executable file not
        // found in $PATH`; `/bin/sh`, `/bin/bash`, `/busybox/sh` and `/bin/ash` each gave
        // `exec: "<path>": stat <path>: no such file or directory`. The owner's report of the
        // same day (an actions-runner-controller pod) has the bare-`sh` form.
        assert_eq!(
            classify("sh", OWNERS_REPORT),
            ExecFailure::ExecutableNotFound
        );
        for shell in SHELLS {
            let message = format!(
                "OCI runtime exec failed: exec failed: unable to start container process: exec: \"{shell}\": stat {shell}: no such file or directory: unknown"
            );
            assert_eq!(classify(shell, &message), ExecFailure::ExecutableNotFound);
        }
    }

    #[test]
    fn anything_else_is_not_a_missing_shell() {
        // derived from rule A1: a failure is a missing shell only when the runtime says this
        // program is missing. Another program's absence, a permission error and unrecognised
        // wording (crun's backtick form was not observed) all stop the walk and are shown.
        let other_program = OWNERS_REPORT.replace("\"sh\"", "\"bash\"");
        assert_eq!(classify("sh", &other_program), ExecFailure::Other);
        let denied = "unable to start container process: exec: \"/bin/sh\": permission denied";
        assert_eq!(classify("/bin/sh", denied), ExecFailure::Other);
        let crun = "executable file `/bin/sh` not found in $PATH: No such file or directory";
        assert_eq!(classify("/bin/sh", crun), ExecFailure::Other);
        assert_eq!(classify("/bin/sh", ""), ExecFailure::Other);
    }

    #[test]
    fn a_doubled_prefix_collapses_and_the_cause_stays() {
        // observed: the owner's report of 2026-11-29 (and `kubectl exec` on the kind node the same
        // day) repeats "Internal error occurred: " twice. Expected: derived by hand, one prefix,
        // everything after it untouched.
        let tidied = tidy(OWNERS_REPORT);
        assert!(tidied.starts_with("Internal error occurred: error executing command"));
        assert_eq!(tidied.matches("Internal error occurred").count(), 1);
        assert!(tidied.ends_with("exec: \"sh\": executable file not found in $PATH"));
        // Different neighbouring parts, and a repeat that is not adjacent, are left alone.
        assert_eq!(tidy("a: b: a: b"), "a: b: a: b");
        assert_eq!(tidy("a: a: a: b"), "a: b");
        assert_eq!(tidy(""), "");
    }

    #[test]
    fn the_debug_command_names_context_namespace_pod_and_container() {
        // derived from `kubectl debug --help` (Kubernetes 1.30): `kubectl debug -it POD
        // --image=IMAGE --target=CONTAINER`, with `--context` and `-n` before the verb. A context
        // with characters a shell reads (an ARN has none, a name with a space does) is quoted.
        let target = ObjectRef {
            context: kubecortex_core::ContextId("staging-eu".to_owned()),
            namespace: Some("checkout".to_owned()),
            kind: kubecortex_core::ResourceKind::Pod,
            name: "checkout-api-7d9f8c6b5-2xkqp".to_owned(),
        };
        assert_eq!(
            debug_command(&target, "api"),
            "kubectl --context staging-eu -n checkout debug -it checkout-api-7d9f8c6b5-2xkqp --image=busybox:1.36 --target=api"
        );
        let mut odd = target;
        odd.context = kubecortex_core::ContextId("my ctx's".to_owned());
        assert!(debug_command(&odd, "api").contains("--context 'my ctx'\\''s' "));
    }

    #[test]
    fn the_walk_stops_at_the_first_shell_that_exists() {
        // derived from the list's documented order: /bin/sh is asked first; the walk asks the
        // next only after a "missing".
        let asked = std::sync::Mutex::new(Vec::new());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let found = runtime
            .block_on(first_shell("c", |shell| {
                asked.lock().unwrap().push(shell);
                async move {
                    Ok(if shell == "/busybox/sh" {
                        Attempt::Ran(shell)
                    } else {
                        Attempt::Missing
                    })
                }
            }))
            .unwrap();
        assert!(matches!(found, Selection::Running("/busybox/sh")));
        assert_eq!(
            *asked.lock().unwrap(),
            ["/bin/sh", "/bin/bash", "/busybox/sh"]
        );
    }
}
