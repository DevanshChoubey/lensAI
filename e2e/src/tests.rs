//! The guard's own tests: it must refuse every other target. Pure; no cluster.
// provenance: derived from the brief: the suite may use exactly `kind-<name>` from the one pinned
// kubeconfig, and must abort for anything else. Names are fictional.

use super::*;

fn ctx(name: &str, server: &str, is_current: bool) -> ContextFacts {
    ContextFacts {
        name: name.to_owned(),
        server: server.to_owned(),
        is_current,
    }
}

fn file() -> Vec<PathBuf> {
    vec![PathBuf::from("/work/e2e-kube/config")]
}

fn good() -> Vec<ContextFacts> {
    vec![ctx("kind-kubecortex-e2e", "https://127.0.0.1:34863", true)]
}

const HOME: &str = "/home/someone";

#[test]
fn the_kind_context_in_its_own_file_is_allowed() {
    assert_eq!(
        check_target("kind-kubecortex-e2e", &file(), Some(Path::new(HOME)), &good()),
        Ok(())
    );
}

#[test]
fn another_context_name_is_refused() {
    for wanted in ["prod-eu", "staging-eu", "kind-", "kind", "minikube", ""] {
        let got = check_target(wanted, &file(), Some(Path::new(HOME)), &good());
        assert!(
            matches!(got, Err(GuardError::NotAKindContext(_))),
            "{wanted:?} gave {got:?}"
        );
    }
}

#[test]
fn a_kind_name_that_is_not_in_the_file_is_refused() {
    let got = check_target("kind-other", &file(), Some(Path::new(HOME)), &good());
    assert_eq!(
        got,
        Err(GuardError::MissingContext("kind-other".to_owned()))
    );
}

#[test]
fn a_file_holding_a_foreign_context_is_refused() {
    let mut contexts = good();
    contexts.push(ctx("prod-eu", "https://k8s.prod.example.com", false));
    let got = check_target("kind-kubecortex-e2e", &file(), Some(Path::new(HOME)), &contexts);
    assert_eq!(got, Err(GuardError::ForeignContext("prod-eu".to_owned())));
}

#[test]
fn a_different_current_context_is_refused() {
    let contexts = vec![
        ctx("kind-kubecortex-e2e", "https://127.0.0.1:34863", false),
        ctx("kind-other", "https://127.0.0.1:34864", true),
    ];
    let got = check_target("kind-kubecortex-e2e", &file(), Some(Path::new(HOME)), &contexts);
    assert_eq!(
        got,
        Err(GuardError::WrongCurrentContext {
            current: Some("kind-other".to_owned()),
            wanted: "kind-kubecortex-e2e".to_owned()
        })
    );
}

#[test]
fn the_default_kubeconfig_is_refused() {
    let default = vec![Path::new(HOME).join(".kube").join("config")];
    let got = check_target("kind-kubecortex-e2e", &default, Some(Path::new(HOME)), &good());
    assert!(
        matches!(got, Err(GuardError::DefaultKubeconfig(_))),
        "{got:?}"
    );
}

#[test]
fn several_kubeconfig_files_are_refused() {
    let two = vec![PathBuf::from("/a"), PathBuf::from("/b")];
    let got = check_target("kind-kubecortex-e2e", &two, None, &good());
    assert_eq!(got, Err(GuardError::NotExactlyOneKubeconfig(2)));
    assert_eq!(
        check_target("kind-kubecortex-e2e", &[], None, &good()),
        Err(GuardError::NotExactlyOneKubeconfig(0))
    );
}

#[test]
fn a_remote_api_server_is_refused_even_under_a_kind_name() {
    let contexts = vec![ctx(
        "kind-kubecortex-e2e",
        "https://k8s.prod.example.com:6443",
        true,
    )];
    let got = check_target("kind-kubecortex-e2e", &file(), None, &contexts);
    assert!(
        matches!(got, Err(GuardError::ServerNotLoopback(_))),
        "{got:?}"
    );
}

#[test]
fn loopback_servers_are_recognised_exactly() {
    for ok in [
        "https://127.0.0.1:1",
        "https://localhost:6443",
        "https://[::1]:6443",
    ] {
        assert!(is_loopback(ok), "{ok}");
    }
    for no in [
        "https://127.0.0.1.example.com:1",
        "https://10.0.0.5:6443",
        "https://example.com",
    ] {
        assert!(!is_loopback(no), "{no}");
    }
}

#[test]
fn an_empty_kubeconfig_is_refused() {
    assert_eq!(
        check_target("kind-kubecortex-e2e", &file(), None, &[]),
        Err(GuardError::NoContexts)
    );
}
