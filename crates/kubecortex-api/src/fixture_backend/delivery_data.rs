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
    if let Some(steps) = map.get_mut(&key("argoproj.io", "applications")) {
        for step in steps {
            if let Step::Rows(rows, _) = step {
                for row in rows.iter_mut().filter(|r| r.name == "checkout") {
                    enrich_checkout(row);
                }
            }
        }
    }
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
    map.insert(
        key("source.toolkit.fluxcd.io", "gitrepositories"),
        live(vec![object(
            "flux-system",
            "flux-system",
            "5101",
            json!({"spec": {"url": "https://git.example.com/shop/fleet.git", "interval": "1m"},
                   "status": {"artifact": {"revision": "main@sha1:1111111111111111111111111111111111111111"},
                              "conditions": [{"type": "Ready", "status": "True", "reason": "Succeeded"}]}}),
        )]),
    );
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
                                  "conditions": [{"type": "Ready", "status": "True", "reason": "UpgradeSucceeded"}]}}),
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
