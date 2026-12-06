//! `[metrics_source."<context>"]` (Wave 16 phase 1).
//!
//! Provenance: `derived` from the format in `metrics_source.rs`'s module doc and the plan
//! (`docs/plans/wave-16.md`, "`MetricsSource` (per-context setting): `Auto`,
//! `InCluster { namespace, service, port, transport }`, `Off`"; decision 2: the port-forward
//! choice is stored per context).

use super::*;
use kubecortex_core::{MetricsSource, MetricsTransport};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lens-settings-ms-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("settings.toml")
}

fn in_cluster(transport: MetricsTransport) -> MetricsSource {
    MetricsSource::InCluster {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        transport,
    }
}

#[test]
fn a_context_without_an_entry_is_auto() {
    assert_eq!(
        Settings::default().metrics_source("staging-eu"),
        MetricsSource::Auto
    );
}

#[test]
fn the_port_forward_choice_and_off_survive_a_reopen() {
    let path = scratch("roundtrip");
    let store = SettingsStore::open(&path);
    store
        .update(|s| {
            s.metrics_sources.insert(
                "staging-eu".to_owned(),
                in_cluster(MetricsTransport::PortForward),
            );
            s.metrics_sources
                .insert("kind-dev".to_owned(), MetricsSource::Off);
        })
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[metrics_source.staging-eu]"), "{text}");
    assert!(text.contains("transport = \"port_forward\""), "{text}");
    let again = SettingsStore::open(&path);
    assert_eq!(again.issues(), Vec::new());
    assert_eq!(
        again.settings().metrics_source("staging-eu"),
        in_cluster(MetricsTransport::PortForward)
    );
    assert_eq!(
        again.settings().metrics_source("kind-dev"),
        MetricsSource::Off
    );
}

#[test]
fn back_to_auto_removes_the_entry_and_keeps_the_others() {
    let path = scratch("auto");
    let store = SettingsStore::open(&path);
    store
        .update(|s| {
            s.metrics_sources.insert(
                "staging-eu".to_owned(),
                in_cluster(MetricsTransport::ServiceProxy),
            );
            s.metrics_sources
                .insert("kind-dev".to_owned(), MetricsSource::Off);
        })
        .unwrap();
    store
        .update(|s| {
            s.metrics_sources.remove("staging-eu");
        })
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("staging-eu"), "{text}");
    assert!(text.contains("kind-dev"), "{text}");
}

#[test]
fn an_unreadable_entry_is_an_issue_and_the_context_stays_auto() {
    // A port of 0, a transport this build does not know and an unknown mode are each refused;
    // a guess (the nearest transport, port 9090) would be a wrong source (rule A1).
    let path = scratch("bad");
    std::fs::write(
        &path,
        "[metrics_source.a]\nmode = \"in_cluster\"\nnamespace = \"m\"\nservice = \"p\"\nport = 0\ntransport = \"service_proxy\"\n\
         [metrics_source.b]\nmode = \"in_cluster\"\nnamespace = \"m\"\nservice = \"p\"\nport = 9090\ntransport = \"tunnel\"\n\
         [metrics_source.c]\nmode = \"external\"\n",
    )
    .unwrap();
    let store = SettingsStore::open(&path);
    let keys: Vec<String> = store
        .issues()
        .into_iter()
        .filter_map(|i| match i {
            SettingsIssue::UnknownValue { key, .. } => Some(key),
            SettingsIssue::Unreadable { .. } => None,
        })
        .collect();
    assert_eq!(
        keys,
        vec!["metrics_source.a", "metrics_source.b", "metrics_source.c"]
    );
    for context in ["a", "b", "c"] {
        assert_eq!(
            store.settings().metrics_source(context),
            MetricsSource::Auto
        );
    }
}
