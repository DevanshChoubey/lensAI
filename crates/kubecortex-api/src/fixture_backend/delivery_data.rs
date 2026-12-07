//! More fictional delivery states for the demo contexts (rule E7): Argo CD history and resources
//! on one application, `ApplicationSets` and `AppProjects`, Flux sources and `HelmReleases`, Argo CD
//! Secrets (already reduced to the allowed keys), the tracking method and the marks of one
//! managed Deployment. Field shapes follow the controllers' CRD references; whether a live
//! controller writes exactly these is `pending` until the e2e run on kind.

use super::Step;
use super::delivery::DeliveryScenario;
use kubecortex_core::{
    ArgoTracking, CustomObject, ObjectMarks, RawArgoSecret, ResourceKind, ResultScope,
    TrackingKnowledge,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Objects = BTreeMap<(String, String), Vec<Step<CustomObject>>>;

fn object(ns: &str, name: &str, rv: &str, fields: Value) -> CustomObject {
    CustomObject {
        namespace: Some(ns.to_owned()),
        name: name.to_owned(),
        resource_version: rv.to_owned(),
        created: Some(super::fixture_epoch()),
        labels: BTreeMap::new(),
        annotations: BTreeMap::new(),
        fields: if let Value::Object(map) = fields {
            map.into_iter().collect()
        } else {
            BTreeMap::new()
        },
        lifecycle: kubecortex_core::ObjectLifecycle::default(),
    }
}

fn live(rows: Vec<CustomObject>) -> Vec<Step<CustomObject>> {
    vec![Step::Rows(rows, ResultScope::Complete)]
}

fn key(group: &str, plural: &str) -> (String, String) {
    (group.to_owned(), plural.to_owned())
}

fn secret(name: &str, kind: &str, data: &[(&str, &str)]) -> Option<RawArgoSecret> {
    let labels = BTreeMap::from([("argocd.argoproj.io/secret-type".to_owned(), kind.to_owned())]);
    let data = data
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.as_bytes().to_vec()))
        .collect();
    RawArgoSecret::project("argocd", name, &labels, &data)
}

/// `staging-eu`: the tracking method, three Argo CD Secrets and one managed Deployment.
pub(super) fn staging_extras() -> DeliveryScenario {
    DeliveryScenario {
        tracking: Some(TrackingKnowledge::Known(ArgoTracking::Annotation)),
        secrets: Some(
            [
                secret(
                    "repo-shop",
                    "repository",
                    &[
                        ("name", "shop-deploy"),
                        ("type", "git"),
                        ("url", "https://git.example.com/shop/deploy.git"),
                    ],
                ),
                secret(
                    "creds-shop",
                    "repo-creds",
                    &[("type", "git"), ("url", "https://git.example.com/shop")],
                ),
                secret(
                    "cluster-east",
                    "cluster",
                    &[("name", "east"), ("server", "https://k8s-east.example.com")],
                ),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        marks: BTreeMap::from([(
            (
                ResourceKind::Deployment,
                Some("shop".to_owned()),
                "checkout-api".to_owned(),
            ),
            ObjectMarks {
                labels: BTreeMap::new(),
                annotations: BTreeMap::from([(
                    "argocd.argoproj.io/tracking-id".to_owned(),
                    "checkout:apps/Deployment:shop/checkout-api".to_owned(),
                )]),
            },
        )]),
        ..DeliveryScenario::default()
    }
}

/// `kind-dev`: Argo CD's tracking method cannot be read, no Secrets.
pub(super) fn kind_dev_extras() -> DeliveryScenario {
    DeliveryScenario {
        tracking: Some(TrackingKnowledge::Unknown {
            reason: "no argocd-cm ConfigMap was found".to_owned(),
        }),
        secrets: Some(Vec::new()),
        ..DeliveryScenario::default()
    }
}

/// Adds history, resources and an operation to the `checkout` application, and the kinds the
/// base scenario leaves out.
pub(super) fn more_objects(map: &mut Objects) {
    // Fictional timestamps for the Delivery home's Recent activity and source ages (rule E7).
    // The clock is `fixture_epoch()`, 2027-01-15T08:00:00Z: `mystery` began a sync one minute
    // before it (`search` keeps no operation: the bulk-sync tests dry-run it), `infra` failed
    // three minutes before, `apps` changed nine minutes before,
    // `ingress` sixteen minutes before, `syncing` twenty-three minutes before, and the
    // `checkout` operation is 45 days old. The sources were fetched 2 minutes, 3 hours, 10
    // minutes and 3 days before it.
    edit_rows(map, "argoproj.io", "applications", |row| {
        match row.name.as_str() {
            "checkout" => enrich_checkout(row),
            "mystery" => set_status(
                row,
                "operationState",
                json!({"phase": "Running", "message": "sync in progress",
                   "startedAt": "2027-01-15T07:59:00Z"}),
            ),
            _ => {}
        }
    });
    edit_rows(
        map,
        "kustomize.toolkit.fluxcd.io",
        "kustomizations",
        |row| match row.name.as_str() {
            "apps" => stamp_ready(row, "2027-01-15T07:51:00Z"),
            "infra" => stamp_ready(row, "2027-01-15T07:57:00Z"),
            "syncing" => stamp_ready(row, "2027-01-15T07:37:00Z"),
            _ => {}
        },
    );
    map.insert(
        key("argoproj.io", "applicationsets"),
        live(vec![object(
            "argocd",
            "team-apps",
            "6001",
            json!({"spec": {"generators": [{"list": {"elements": []}}],
                            "template": {"spec": {"project": "default"}}},
                   "status": {"applicationStatus": [{"application": "catalog"}]}}),
        )]),
    );
    map.insert(
        key("argoproj.io", "appprojects"),
        live(vec![object(
            "argocd",
            "default",
            "6101",
            json!({"spec": {"description": "everything else", "sourceRepos": ["*"],
                            "destinations": [{"server": "https://kubernetes.default.svc", "namespace": "*"}]}}),
        )]),
    );
    insert_flux_sources(map);
    map.insert(
        key("helm.toolkit.fluxcd.io", "helmreleases"),
        live(vec![
            object(
                "flux-system",
                "ingress",
                "5201",
                json!({"spec": {"suspend": false, "interval": "10m",
                                "chart": {"spec": {"chart": "ingress-nginx",
                                    "sourceRef": {"kind": "HelmRepository", "name": "nginx"}}}},
                       "status": {"history": [{"chartVersion": "4.11.0"}],
                                  "conditions": [{"type": "Ready", "status": "True", "reason": "UpgradeSucceeded",
                                                  "lastTransitionTime": "2027-01-15T07:44:00Z"}]}}),
            ),
            object(
                "flux-system",
                "legacy-chart",
                "5202",
                json!({"spec": {"suspend": true},
                       "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "UpgradeSucceeded"}]}}),
            ),
        ]),
    );
}

/// Calls `edit` on every row of one scripted listing (none when the kind is not scripted).
fn edit_rows(
    map: &mut Objects,
    group: &str,
    plural: &str,
    mut edit: impl FnMut(&mut CustomObject),
) {
    if let Some(steps) = map.get_mut(&key(group, plural)) {
        for step in steps {
            if let Step::Rows(rows, _) = step {
                rows.iter_mut().for_each(&mut edit);
            }
        }
    }
}

/// Sets `status.<name>` on a row, keeping its other status fields.
fn set_status(row: &mut CustomObject, name: &str, value: Value) {
    let status = row
        .fields
        .entry("status".to_owned())
        .or_insert_with(|| json!({}));
    if let Value::Object(map) = status {
        map.insert(name.to_owned(), value);
    }
}

/// Sets `lastTransitionTime` on every condition of a row (the Ready condition is the only one).
fn stamp_ready(row: &mut CustomObject, at: &str) {
    let conditions = row
        .fields
        .get_mut("status")
        .and_then(|status| status.get_mut("conditions"));
    if let Some(Value::Array(list)) = conditions {
        for condition in list.iter_mut() {
            if let Value::Object(map) = condition {
                map.insert("lastTransitionTime".to_owned(), json!(at));
            }
        }
    }
}

/// The Flux sources of the staging context: a `GitRepository` that fetches and one that fails,
/// a `HelmRepository` and an `OCIRepository`, so every source kind the home reads has a script.
fn insert_flux_sources(map: &mut Objects) {
    map.insert(
        key("source.toolkit.fluxcd.io", "gitrepositories"),
        live(vec![
            object(
                "flux-system",
                "flux-system",
                "5101",
                json!({"spec": {"url": "https://git.example.com/shop/fleet.git", "interval": "1m"},
                       "status": {"artifact": {"revision": "main@sha1:1111111111111111111111111111111111111111"},
                                  "conditions": [{"type": "Ready", "status": "True", "reason": "Succeeded",
                                                  "lastTransitionTime": "2027-01-15T07:58:00Z"}]}}),
            ),
            object(
                "flux-system",
                "storefront",
                "5102",
                json!({"spec": {"url": "https://git.example.com/shop/storefront.git", "interval": "5m"},
                       "status": {"artifact": {"revision": "main@sha1:2222222222222222222222222222222222222222"},
                                  "conditions": [{"type": "Ready", "status": "False", "reason": "GitOperationFailed",
                                                  "lastTransitionTime": "2027-01-15T05:00:00Z"}]}}),
            ),
        ]),
    );
    map.insert(
        key("source.toolkit.fluxcd.io", "helmrepositories"),
        live(vec![object(
            "flux-system",
            "metrics",
            "5301",
            json!({"spec": {"url": "https://charts.example.com/metrics", "interval": "30m"},
                   "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "IndexationSucceeded",
                                              "lastTransitionTime": "2027-01-15T07:50:00Z"}]}}),
        )]),
    );
    map.insert(
        key("source.toolkit.fluxcd.io", "ocirepositories"),
        live(vec![object(
            "flux-system",
            "ledger-charts",
            "5401",
            json!({"spec": {"url": "oci://registry.example.com/ledger/charts", "interval": "1h"},
                   "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "Succeeded",
                                              "lastTransitionTime": "2027-01-12T08:00:00Z"}]}}),
        )]),
    );
}

fn enrich_checkout(row: &mut CustomObject) {
    row.fields.insert(
        "spec".to_owned(),
        json!({"project": "default",
               "source": {"repoURL": "https://git.example.com/shop/deploy.git", "path": "apps/checkout", "targetRevision": "main"},
               "destination": {"server": "https://kubernetes.default.svc", "namespace": "shop"},
               "syncPolicy": {"automated": {"prune": false, "selfHeal": true}}}),
    );
    row.fields.insert(
        "status".to_owned(),
        json!({"health": {"status": "Progressing"}, "sync": {"status": "OutOfSync", "revision": "9f3c1a2"},
               "history": [
                   {"id": 4, "revision": "7d2e0b9", "deployedAt": "2026-11-29T10:00:00Z", "initiatedBy": {"automated": true}},
                   {"id": 5, "revision": "4c8a6e1", "deployedAt": "2026-11-30T08:00:00Z", "initiatedBy": {"username": "asha"}}],
               "operationState": {"phase": "Succeeded", "message": "successfully synced",
                                  "startedAt": "2026-11-30T08:00:00Z", "finishedAt": "2026-11-30T08:01:00Z"},
               "resources": [
                   {"group": "apps", "version": "v1", "kind": "Deployment", "namespace": "shop", "name": "checkout-api",
                    "status": "OutOfSync", "health": {"status": "Progressing"}},
                   {"version": "v1", "kind": "Service", "namespace": "shop", "name": "checkout-api", "status": "Synced",
                    "health": {"status": "Healthy"}},
                   {"version": "v1", "kind": "ConfigMap", "namespace": "shop", "name": "old-flags", "status": "OutOfSync",
                    "requiresPruning": true}]}),
    );
}
