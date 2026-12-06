//! Live check of shell selection against the throwaway kind cluster, never part of the gates:
//!
//! ```text
//! KUBECONFIG=e2e/.kube/config \
//!   cargo run -p kubecortex-api --example shell_check --offline -- nosh withsh
//! ```
//!
//! Run it from the repository root. It refuses to run unless `KUBECONFIG` is exactly
//! `e2e/.kube/config` (the file `e2e/run.sh` writes by default) and the context is exactly
//! `kind-kubecortex-e2e`, so it can never reach another cluster. It opens a shell exec on each named pod
//! in namespace `shell-check` and prints the session's final state and output.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool that reports what it saw"
)]

use kubecortex_api::{Api, KubeBackend};
use kubecortex_core::{
    ContextId, ObjectRef, ResourceKind, SystemClock, TermSize, TermState, TerminalKind,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The kubeconfig `e2e/run.sh` writes for its kind cluster (its default `E2E_KUBECONFIG`).
const KUBECONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../e2e/.kube/config");
const CONTEXT: &str = "kind-kubecortex-e2e";
const NAMESPACE: &str = "shell-check";

fn main() {
    let pinned = std::fs::canonicalize(KUBECONFIG).ok();
    let given = std::env::var_os("KUBECONFIG").and_then(|p| std::fs::canonicalize(p).ok());
    let Some(kubeconfig) = pinned.filter(|p| given.as_ref() == Some(p)) else {
        eprintln!("refusing: KUBECONFIG must be exactly e2e/.kube/config, written by e2e/run.sh");
        std::process::exit(2);
    };
    let pods: Vec<String> = std::env::args().skip(1).collect();
    if pods.is_empty() {
        eprintln!("usage: shell_check <pod>...   (pods in namespace {NAMESPACE})");
        std::process::exit(2);
    }
    let Ok(api) = Api::new(
        Arc::new(KubeBackend::new(vec![kubeconfig])),
        Arc::new(SystemClock),
        Arc::new(|| {}),
    ) else {
        eprintln!("could not start the runtime");
        std::process::exit(1);
    };
    for pod in pods {
        let kind = TerminalKind::PodExec {
            target: ObjectRef {
                context: ContextId(CONTEXT.to_owned()),
                namespace: Some(NAMESPACE.to_owned()),
                kind: ResourceKind::Pod,
                name: pod.clone(),
            },
            container: if pod == "nosh" { "pause" } else { "alpine" }.to_owned(),
            command: Vec::new(),
        };
        let mut session = api.open_terminal(&kind, TermSize::default());
        let deadline = Instant::now() + Duration::from_secs(20);
        while session.state() == TermState::Connecting && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        if session.state() == TermState::Open {
            let _ = session.write(b"echo shell=$0; exit 0\r");
            let end = Instant::now() + Duration::from_secs(10);
            while session.state().is_live() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let out = session.read_from(0);
        println!("== pod {pod}");
        println!("state: {:?}", session.state());
        println!("output: {:?}", String::from_utf8_lossy(&out.bytes));
        session.close();
    }
}
