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

fn external(auth: kubecortex_core::ExternalAuth) -> MetricsSource {
    MetricsSource::External(kubecortex_core::ExternalPrometheus {
        url: "https://metrics.example.com/prometheus".to_owned(),
        auth,
    })
}

#[test]
fn an_external_url_of_every_auth_kind_survives_a_reopen_without_a_secret() {
    // provenance: derived from the format in `metrics_source.rs`'s module doc (Wave 36) and
    // rule D7: the file holds the address and who to sign in as, never a token, password or
    // secret key. The secrets below are the ones the keychain would hold; none may appear.
    use kubecortex_core::{AwsCredentials, ExternalAuth};
    let cases = [
        ("none", external(ExternalAuth::None)),
        ("bearer", external(ExternalAuth::Bearer)),
        (
            "basic",
            external(ExternalAuth::Basic {
                user: "metrics-reader".to_owned(),
            }),
        ),
        (
            "profile",
            external(ExternalAuth::SigV4 {
                region: "eu-west-1".to_owned(),
                credentials: AwsCredentials::Profile {
                    name: "metrics-reader".to_owned(),
                },
            }),
        ),
        (
            "keys",
            external(ExternalAuth::SigV4 {
                region: "eu-west-1".to_owned(),
                credentials: AwsCredentials::Keys {
                    access_key_id: "EXAMPLEKEYID000000".to_owned(),
                },
            }),
        ),
    ];
    for (name, source) in cases {
        let path = scratch(&format!("external-{name}"));
        let store = SettingsStore::open(&path);
        store
            .update(|s| {
                s.metrics_sources
                    .insert("prod-eu".to_owned(), source.clone());
            })
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("mode = \"external\""), "{text}");
        for secret in ["example-token-value", "example-password", "example-secret"] {
            assert!(!text.contains(secret), "{text}");
        }
        let again = SettingsStore::open(&path);
        assert_eq!(again.issues(), Vec::new(), "{name}");
        assert_eq!(again.settings().metrics_source("prod-eu"), source, "{name}");
    }
}

#[test]
fn an_external_entry_with_a_password_in_the_url_or_a_missing_part_is_an_issue() {
    // provenance: derived from rule A1 (never a guess) and D7 (no password in the file).
    let path = scratch("external-bad");
    std::fs::write(
        &path,
        "[metrics_source.a]\nmode = \"external\"\nurl = \"https://u:p@metrics.example.com\"\nauth = \"none\"\n\
         [metrics_source.b]\nmode = \"external\"\nurl = \"https://metrics.example.com\"\nauth = \"basic\"\n\
         [metrics_source.c]\nmode = \"external\"\nurl = \"https://metrics.example.com\"\nauth = \"sigv4\"\nregion = \"eu-west-1\"\n\
         [metrics_source.d]\nmode = \"external\"\nurl = \"https://metrics.example.com\"\nauth = \"digest\"\n",
    )
    .unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.issues().len(), 4);
    for context in ["a", "b", "c", "d"] {
        assert_eq!(
            store.settings().metrics_source(context),
            MetricsSource::Auto
        );
    }
}
