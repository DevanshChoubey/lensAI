//! The mock's Helm data (`HELM` and `HELMD` in `design/mock/index.html`, read 2026-11-29) as
//! fixture releases. Everything is fictional (rule E7). Provenance for names, revisions, chart
//! versions, statuses, descriptions, object counts and the diff lines: the mock's text. The
//! names of the mock's seven objects beyond the three it names are invented.

use super::wave6::{HelmScenario, StoredRelease, StoredRevision};
use super::{Step, fixture_epoch};
use kubecortex_core::{
    ChangeBody, ChangeKind, ManifestLine, ManifestLineKind, ObjectChange, ObjectKey, ReleaseRow,
    ReleaseStatus, ResultScope, UnreadableRelease,
};
use std::collections::BTreeMap;
use std::time::Duration;

/// The text the mock shows when Helm fails a rollback on an admission webhook.
pub const MOCK_HELM_WEBHOOK_ERROR: &str = "Error: failed to create resource: admission webhook \"images.policy.example.com\" denied the request: images must come from registry.example.com/approved/";

/// The reason the mock gives for `legacy-batch`.
pub const MOCK_UNREADABLE_REASON: &str =
    "the Secret sh.helm.release.v1.legacy-batch.v2 did not decode";

fn ago(secs: u64) -> Option<std::time::SystemTime> {
    fixture_epoch().checked_sub(Duration::from_secs(secs))
}

const MIN: u64 = 60;
const DAY: u64 = 86_400;

fn key(kind: &str, ns: &str, name: &str) -> ObjectKey {
    ObjectKey {
        kind: kind.to_owned(),
        namespace: Some(ns.to_owned()),
        name: name.to_owned(),
    }
}

fn line(kind: ManifestLineKind, text: &str) -> ManifestLine {
    ManifestLine {
        kind,
        text: text.to_owned(),
    }
}

fn object(kind: &str, ns: &str, name: &str, change: ChangeKind, body: ChangeBody) -> ObjectChange {
    ObjectChange {
        kind: kind.to_owned(),
        namespace: Some(ns.to_owned()),
        name: name.to_owned(),
        change,
        body,
    }
}

fn unchanged(kind: &str, ns: &str, name: &str) -> ObjectChange {
    object(kind, ns, name, ChangeKind::Unchanged, ChangeBody::None)
}

fn image(app: &str, tag: &str) -> String {
    format!("    image: registry.example.com/{app}:{tag}")
}

fn revision(
    number: i64,
    status: ReleaseStatus,
    (chart, chart_version, app): (&str, &str, &str),
    age: u64,
    description: &str,
    values: &str,
) -> StoredRevision {
    StoredRevision {
        revision: number,
        readable: true,
        status,
        chart: chart.to_owned(),
        chart_version: chart_version.to_owned(),
        app_version: app.to_owned(),
        updated: ago(age),
        description: description.to_owned(),
        values: values.to_owned(),
    }
}

fn release(
    namespace: &str,
    name: &str,
    notes: &str,
    revisions: Vec<StoredRevision>,
    objects: Vec<ObjectKey>,
    diffs: Vec<((i64, i64), Vec<ObjectChange>)>,
) -> StoredRelease {
    StoredRelease {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        notes: notes.to_owned(),
        revisions,
        objects,
        kept: Vec::new(),
        diffs: diffs.into_iter().collect::<BTreeMap<_, _>>(),
        pods_failing: Some(0),
    }
}

fn pg_diff() -> Vec<ObjectChange> {
    vec![
        object(
            "Deployment",
            "payments",
            "payments-gateway",
            ChangeKind::Changed,
            ChangeBody::Lines(vec![
                line(
                    ManifestLineKind::Removed,
                    &image("payments-gateway", "6.4.2"),
                ),
                line(ManifestLineKind::Added, &image("payments-gateway", "7.0.0")),
                line(ManifestLineKind::Removed, "    - name: LEDGER_DB_HOST"),
                line(
                    ManifestLineKind::Removed,
                    "      value: ledger-db.payments.svc",
                ),
                line(ManifestLineKind::Added, "    - name: LEDGER_DB_HOST"),
                line(
                    ManifestLineKind::Added,
                    "      value: ledger-db.example.com",
                ),
            ]),
        ),
        unchanged("Secret", "payments", "payments-gateway-db"),
        unchanged("ConfigMap", "payments", "gateway-config"),
    ]
}

/// The mock's payments-gateway: 1 of its 3 pods ready (the Topology fixture's 1/3), so 2 fail.
fn payments_gateway() -> StoredRelease {
    StoredRelease {
        pods_failing: Some(2),
        ..payments_gateway_stored()
    }
}

fn payments_gateway_stored() -> StoredRelease {
    let values = |tag: &str, host: &str| {
        format!(
            "replicaCount: 3\nimage:\n  tag: {tag}\nledgerDb:\n  host: {host}\n  user: gateway\n  password: fictional-pw-not-real-7Qx\n"
        )
    };
    let old = values("6.4.2", "ledger-db.payments.svc");
    let new = values("7.0.0", "ledger-db.example.com");
    release(
        "payments",
        "payments-gateway",
        "Gateway 7.0.0 is installed.\nRun: kubectl -n payments get deploy payments-gateway\nMetrics are served on port 9100.",
        vec![
            revision(
                15,
                ReleaseStatus::Deployed,
                ("payments-gateway", "7.0.0", "7.0.0"),
                52 * MIN,
                "Upgrade complete",
                &new,
            ),
            revision(
                14,
                ReleaseStatus::Superseded,
                ("payments-gateway", "6.4.2", "6.4.2"),
                9 * DAY,
                "Upgrade complete",
                &old,
            ),
            revision(
                13,
                ReleaseStatus::Superseded,
                ("payments-gateway", "6.4.1", "6.4.1"),
                30 * DAY,
                "Upgrade complete",
                &old,
            ),
            revision(
                12,
                ReleaseStatus::Superseded,
                ("payments-gateway", "6.4.0", "6.4.0"),
                44 * DAY,
                "Upgrade complete",
                &old,
            ),
        ],
        vec![
            key("ConfigMap", "payments", "gateway-config"),
            key("Deployment", "payments", "payments-gateway"),
            key("HorizontalPodAutoscaler", "payments", "payments-gateway"),
            key("Secret", "payments", "payments-gateway-db"),
            key("Service", "payments", "payments-gateway"),
            key("ServiceAccount", "payments", "payments-gateway"),
            key("ServiceMonitor", "payments", "payments-gateway"),
        ],
        vec![((14, 15), pg_diff())],
    )
}

fn edge_proxy() -> StoredRelease {
    let v = "replicaCount: 2\ntls:\n  secretName: edge-proxy-tls\nupstream:\n  apiToken: fictional-token-not-real-3Vd\n";
    let diff = vec![
        object(
            "Deployment",
            "ingress",
            "edge-proxy",
            ChangeKind::Changed,
            ChangeBody::Lines(vec![
                line(ManifestLineKind::Removed, &image("edge-proxy", "1.27.2")),
                line(ManifestLineKind::Added, &image("edge-proxy", "1.27.3")),
                line(
                    ManifestLineKind::Redacted,
                    "    env UPSTREAM_API_TOKEN: changed, value not shown (the name looks sensitive)",
                ),
            ]),
        ),
        object(
            "Secret",
            "ingress",
            "edge-proxy-tls",
            ChangeKind::Changed,
            ChangeBody::SecretKeys {
                added: Vec::new(),
                removed: Vec::new(),
                changed: vec!["tls.crt".to_owned(), "tls.key".to_owned()],
            },
        ),
    ];
    let names = [
        ("ConfigMap", "edge-proxy-config"),
        ("Deployment", "edge-proxy"),
        ("Ingress", "edge-proxy"),
        ("PodDisruptionBudget", "edge-proxy"),
        ("Role", "edge-proxy"),
        ("RoleBinding", "edge-proxy"),
        ("Secret", "edge-proxy-tls"),
        ("Service", "edge-proxy"),
        ("ServiceAccount", "edge-proxy"),
        ("ServiceMonitor", "edge-proxy"),
        ("NetworkPolicy", "edge-proxy"),
        ("HorizontalPodAutoscaler", "edge-proxy"),
    ];
    release(
        "ingress",
        "edge-proxy",
        "edge-proxy 1.27.3 is listening on ports 80 and 443.",
        vec![
            revision(
                31,
                ReleaseStatus::Deployed,
                ("edge-proxy", "4.11.2", "1.27.3"),
                21 * DAY,
                "Upgrade complete",
                v,
            ),
            revision(
                30,
                ReleaseStatus::Superseded,
                ("edge-proxy", "4.11.1", "1.27.2"),
                40 * DAY,
                "Upgrade complete",
                v,
            ),
            revision(
                29,
                ReleaseStatus::Superseded,
                ("edge-proxy", "4.11.0", "1.27.1"),
                77 * DAY,
                "Upgrade complete",
                v,
            ),
        ],
        names.iter().map(|(k, n)| key(k, "ingress", n)).collect(),
        vec![((30, 31), diff)],
    )
}

fn metrics_relay() -> StoredRelease {
    let v = "replicaCount: 1\nremoteWrite:\n  url: https://metrics.example.com/api/v1/write\n";
    let diff = vec![
        object(
            "Deployment",
            "monitoring",
            "metrics-relay",
            ChangeKind::Changed,
            ChangeBody::Lines(vec![
                line(ManifestLineKind::Removed, &image("metrics-relay", "0.8.3")),
                line(ManifestLineKind::Added, &image("metrics-relay", "0.8.4")),
            ]),
        ),
        unchanged("ConfigMap", "monitoring", "relay-config"),
    ];
    release(
        "monitoring",
        "metrics-relay",
        "This chart has no notes.",
        vec![
            revision(
                6,
                ReleaseStatus::Deployed,
                ("metrics-relay", "0.8.4", "0.8.4"),
                55 * DAY,
                "Upgrade complete",
                v,
            ),
            revision(
                5,
                ReleaseStatus::Superseded,
                ("metrics-relay", "0.8.3", "0.8.3"),
                90 * DAY,
                "Upgrade complete",
                v,
            ),
        ],
        vec![
            key("ConfigMap", "monitoring", "relay-config"),
            key("Deployment", "monitoring", "metrics-relay"),
            key("Service", "monitoring", "metrics-relay"),
            key("ServiceAccount", "monitoring", "metrics-relay"),
            key("ServiceMonitor", "monitoring", "metrics-relay"),
        ],
        vec![((5, 6), diff)],
    )
}

fn ledger_sync() -> StoredRelease {
    let v = "replicaCount: 2\nimage:\n  tag: 1.9.0-rc2\n";
    let diff = vec![
        object(
            "Deployment",
            "ledger-sync",
            "ledger-sync-api",
            ChangeKind::Changed,
            ChangeBody::Lines(vec![
                line(
                    ManifestLineKind::Removed,
                    &image("ledger-sync-api", "1.8.4"),
                ),
                line(
                    ManifestLineKind::Added,
                    &image("ledger-sync-api", "1.9.0-rc2"),
                ),
            ]),
        ),
        object(
            "Job",
            "ledger-sync",
            "ledger-migrate",
            ChangeKind::Added,
            ChangeBody::None,
        ),
    ];
    let mut names: Vec<ObjectKey> = [
        ("ConfigMap", "ledger-sync-config"),
        ("Deployment", "ledger-sync-api"),
        ("Job", "ledger-migrate"),
        ("Secret", "ledger-sync-db"),
        ("Service", "ledger-sync-api"),
        ("ServiceAccount", "ledger-sync"),
        ("CronJob", "ledger-export"),
        ("Role", "ledger-sync"),
        ("RoleBinding", "ledger-sync"),
    ]
    .iter()
    .map(|(k, n)| key(k, "ledger-sync", n))
    .collect();
    names.sort();
    release(
        "ledger-sync",
        "ledger-sync",
        "ledger-sync 1.9.0-rc2 includes a schema migration.",
        vec![
            revision(
                3,
                ReleaseStatus::PendingUpgrade,
                ("ledger-sync", "1.9.0-rc2", "1.9.0-rc2"),
                8 * MIN,
                "Preparing upgrade",
                v,
            ),
            revision(
                2,
                ReleaseStatus::Deployed,
                ("ledger-sync", "1.8.4", "1.8.4"),
                21 * DAY,
                "Upgrade complete",
                v,
            ),
            revision(
                1,
                ReleaseStatus::Superseded,
                ("ledger-sync", "1.8.3", "1.8.3"),
                60 * DAY,
                "Install complete",
                v,
            ),
        ],
        names,
        vec![((2, 3), diff)],
    )
}

/// The row a stored release shows now (its newest revision).
pub(super) fn row_of(stored: &StoredRelease) -> Option<ReleaseRow> {
    let newest = stored.revisions.first()?;
    Some(ReleaseRow {
        name: stored.name.clone(),
        namespace: stored.namespace.clone(),
        revision: newest.revision,
        status: newest.status.clone(),
        chart: Some(newest.chart.clone()),
        chart_version: Some(newest.chart_version.clone()),
        app_version: Some(newest.app_version.clone()),
        updated: newest.updated,
        pods_failing: stored.pods_failing,
    })
}

/// The mock's four releases, with `helm` on PATH and nothing forbidden.
pub(super) fn mock_scenario() -> HelmScenario {
    HelmScenario {
        releases: vec![
            payments_gateway(),
            edge_proxy(),
            metrics_relay(),
            ledger_sync(),
        ],
        topology: vec![Step::Rows(
            vec![super::topology_fixtures::inputs_ok()],
            ResultScope::Complete,
        )],
        ..HelmScenario::default()
    }
}

/// The mock's `legacy-batch`, a release whose Secret did not decode.
pub(super) fn legacy_batch() -> UnreadableRelease {
    UnreadableRelease {
        namespace: "batch".to_owned(),
        name: "legacy-batch".to_owned(),
        revision: Some(2),
        reason: MOCK_UNREADABLE_REASON.to_owned(),
    }
}
