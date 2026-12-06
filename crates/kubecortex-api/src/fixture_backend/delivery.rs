//! The fixture's Wave 10 states: operator presence, scripted custom objects (Argo CD, Flux,
//! Argo Rollouts) and a gated merge patch that binds to a resource version and answers `409`
//! when it is stale. Every name is fictional (rule E7); the shapes follow the upstream API
//! references read on 2026-11-30 (see `kubecortex_core::operators`). Nothing here claims to be
//! observed cluster behaviour: the controller's effect is `pending` (decision P3).

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; the fixture returns it as is"
)]

use super::{Scenario, Step, no_script, run, scope_namespace, target, unknown_context_error};
use crate::backend::{BoxFuture, WatchSink};
use kubecortex_core::{
    Access, ActionOutcome, ContextId, CrdKind, CrdSeen, CustomObject, DryRun, GatedPatchTarget,
    ObjectMarks, OperatorFamily, OperatorPresence, OperatorStatus, QueryError, QueryErrorKind,
    QueryResult, RawArgoSecret, ReadScope, ResourceKind, ResultScope, TrackingKnowledge,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// What one context shows of the delivery operators.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeliveryScenario {
    /// What `operator_presence` answers; `None` is unsupported.
    pub presence: Option<Vec<OperatorStatus>>,
    /// The script for each custom kind's objects, by `(group, plural)`.
    pub objects: BTreeMap<(String, String), Vec<Step<CustomObject>>>,
    /// What `argo_tracking` answers; `None` is unsupported.
    pub tracking: Option<TrackingKnowledge>,
    /// The Argo CD Secrets after the backend kept only the allowed keys; `None` is unsupported.
    pub secrets: Option<Vec<RawArgoSecret>>,
    /// Labels and annotations of objects outside the custom kinds, by
    /// `(kind, namespace, name)`, for "Managed by". An object not listed is an error.
    pub marks: BTreeMap<(ResourceKind, Option<String>, String), ObjectMarks>,
}

/// One patch the fixture accepted, for tests to read.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedPatch {
    /// The object.
    pub target: GatedPatchTarget,
    /// The version it was bound to.
    pub resource_version: String,
    /// The patch as sent (without the version).
    pub patch: Value,
}

/// `(context, group, plural, namespace, name)`.
type Key = (String, String, String, Option<String>, String);

/// The current versions of the scripted objects and the patches applied to them, shared between
/// clones of one backend.
#[derive(Debug, Clone, Default)]
pub(super) struct DeliveryState {
    versions: Arc<Mutex<BTreeMap<Key, String>>>,
    applied: Arc<Mutex<Vec<AppliedPatch>>>,
    /// Patches accepted on the `status` subresource, kept apart from `applied`.
    pub(super) applied_status: Arc<Mutex<Vec<AppliedPatch>>>,
}

fn key_of(t: &GatedPatchTarget) -> Key {
    (
        t.context.0.clone(),
        t.group.clone(),
        t.plural.clone(),
        t.namespace.clone(),
        t.name.clone(),
    )
}

impl DeliveryState {
    /// Seeds each scripted object's version from the last full list of its script.
    pub(super) fn seed(contexts: &[(kubecortex_core::ContextInfo, Scenario)]) -> Self {
        let mut versions = BTreeMap::new();
        for (info, scenario) in contexts {
            for ((group, plural), steps) in &scenario.delivery.objects {
                let last = steps.iter().rev().find_map(|s| match s {
                    Step::Rows(rows, _) => Some(rows),
                    Step::Dropped
                    | Step::Failed(..)
                    | Step::Unsupported(_)
                    | Step::Wait(_)
                    | Step::Until(_)
                    | Step::Hang => None,
                });
                for row in last.into_iter().flatten() {
                    versions.insert(
                        (
                            info.id.0.clone(),
                            group.clone(),
                            plural.clone(),
                            row.namespace.clone(),
                            row.name.clone(),
                        ),
                        row.resource_version.clone(),
                    );
                }
            }
        }
        for (info, scenario) in contexts {
            for (group, plural, ns, name, rv) in super::scaling::versions(&scenario.scaling) {
                versions.insert((info.id.0.clone(), group, plural, ns, name), rv);
            }
        }
        Self {
            versions: Arc::new(Mutex::new(versions)),
            applied: Arc::default(),
            applied_status: Arc::default(),
        }
    }

    /// The patches the backend accepted, in order.
    pub(super) fn applied(&self) -> Vec<AppliedPatch> {
        self.applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Simulates another writer: the object moves to `version`.
    pub(super) fn move_object(&self, target: &GatedPatchTarget, version: &str) {
        self.versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key_of(target), version.to_owned());
    }

    /// The patches accepted on the `status` subresource, in order.
    pub(super) fn applied_status(&self) -> Vec<AppliedPatch> {
        self.applied_status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn current(&self, target: &GatedPatchTarget) -> Option<String> {
        self.versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key_of(target))
            .cloned()
    }
}

fn failure(target: &GatedPatchTarget, kind: QueryErrorKind, message: String) -> QueryError {
    QueryError {
        kind,
        target: crate::merge_patch::target_of_patch(target),
        message,
    }
}

fn stale_message(target: &GatedPatchTarget, shown: &str, now: &str) -> String {
    format!(
        "{} {} changed: it was shown at resource version {shown} and is at {now} now",
        target.kind, target.name
    )
}

/// The dry run: the version must be the object's current one.
pub(super) fn prepare(
    state: &DeliveryState,
    known: bool,
    target: &GatedPatchTarget,
    resource_version: &str,
) -> Result<DryRun, QueryError> {
    if !known {
        return Err(unknown_context_error_for(target));
    }
    let Some(now) = state.current(target) else {
        return Err(failure(
            target,
            QueryErrorKind::Other,
            format!("no {} {} in the fixture", target.kind, target.name),
        ));
    };
    if now != resource_version {
        return Ok(DryRun::Rejected(failure(
            target,
            QueryErrorKind::Conflict,
            stale_message(target, resource_version, &now),
        )));
    }
    Ok(DryRun::Accepted {
        summary: format!(
            "Server dry run accepted: {} {} would be patched, only if it is still at resource \
             version {resource_version}",
            target.kind, target.name
        ),
    })
}

fn unknown_context_error_for(target: &GatedPatchTarget) -> QueryError {
    unknown_context_error(crate::merge_patch::target_of_patch(target))
}

/// The real patch: a stale version is a conflict and nothing is recorded; a good one is recorded
/// and moves the object to the next version, as the API server would.
pub(super) fn execute(
    state: &DeliveryState,
    known: bool,
    target: &GatedPatchTarget,
    resource_version: &str,
    patch: &Value,
) -> ActionOutcome {
    execute_into(
        state,
        &state.applied,
        known,
        target,
        resource_version,
        patch,
    )
}

/// The same as [`execute`], recorded as a `status` subresource patch.
pub(super) fn execute_status(
    state: &DeliveryState,
    known: bool,
    target: &GatedPatchTarget,
    resource_version: &str,
    patch: &Value,
) -> ActionOutcome {
    execute_into(
        state,
        &state.applied_status,
        known,
        target,
        resource_version,
        patch,
    )
}

fn execute_into(
    state: &DeliveryState,
    record: &Mutex<Vec<AppliedPatch>>,
    known: bool,
    target: &GatedPatchTarget,
    resource_version: &str,
    patch: &Value,
) -> ActionOutcome {
    if !known {
        return ActionOutcome::Failed(unknown_context_error_for(target));
    }
    let mut versions = state
        .versions
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let key = key_of(target);
    let Some(now) = versions.get(&key).cloned() else {
        return ActionOutcome::Failed(failure(
            target,
            QueryErrorKind::Other,
            format!(
                "the {} no longer exists: {} was not found",
                target.kind, target.name
            ),
        ));
    };
    if now != resource_version {
        return ActionOutcome::Conflict {
            confirmed_version: resource_version.to_owned(),
            message: stale_message(target, resource_version, &now),
        };
    }
    let next = now
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_add(1))
        .map_or_else(|| format!("{now}-1"), |n| n.to_string());
    versions.insert(key, next);
    drop(versions);
    record
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(AppliedPatch {
            target: target.clone(),
            resource_version: resource_version.to_owned(),
            patch: patch.clone(),
        });
    ActionOutcome::Done {
        summary: format!("{} {} patched", target.kind, target.name),
    }
}

/// `operator_presence` from the scenario.
pub(super) fn presence(scenario: &Scenario) -> QueryResult<Vec<OperatorStatus>> {
    match &scenario.delivery.presence {
        Some(statuses) => super::io::snapshot(statuses.clone()),
        None => QueryResult::Unsupported {
            reason: "the fixture has no script for operator presence".to_owned(),
        },
    }
}

/// `watch_objects` from the scenario.
pub(super) fn watch(
    scenario: Option<&Scenario>,
    context: &ContextId,
    crd: &CrdKind,
    scope: &ReadScope,
    sink: WatchSink<CustomObject>,
) -> BoxFuture {
    let namespace = scope_namespace(scope);
    let shown = target(context, namespace.clone(), &crd.kind);
    let Some(scenario) = scenario else {
        return Box::pin(async move {
            sink.failed(unknown_context_error(shown));
            std::future::pending::<()>().await;
        });
    };
    match scenario
        .delivery
        .objects
        .get(&(crd.group.clone(), crd.plural.clone()))
    {
        Some(steps) => run(
            scenario.script(steps, namespace.as_ref()),
            shown,
            sink,
            move |rows| match &namespace {
                Some(ns) => rows
                    .into_iter()
                    .filter(|r| r.namespace.as_ref() == Some(ns))
                    .collect(),
                None => rows,
            },
        ),
        None => no_script(&crd.kind, sink),
    }
}

// ---- the mock's delivery states, fictional ----

fn installed(family: OperatorFamily) -> OperatorStatus {
    OperatorStatus {
        family,
        presence: OperatorPresence::judge(
            family,
            CrdSeen::Present {
                served: family
                    .known_versions()
                    .iter()
                    .map(|v| (*v).to_owned())
                    .collect(),
                access: Access::Listable,
            },
        ),
    }
}

pub(super) fn judged(family: OperatorFamily, seen: CrdSeen) -> OperatorStatus {
    OperatorStatus {
        family,
        presence: OperatorPresence::judge(family, seen),
    }
}

/// The `CrdKind` of a family's main kind, for tests and screens that watch it.
pub fn crd_kind(family: OperatorFamily) -> CrdKind {
    let (version, kind) = match family {
        OperatorFamily::ArgoCd => ("v1alpha1", "Application"),
        OperatorFamily::Flux => ("v1", "Kustomization"),
        OperatorFamily::ArgoRollouts => ("v1alpha1", "Rollout"),
        OperatorFamily::Keda => ("v1alpha1", "ScaledObject"),
        OperatorFamily::Karpenter => ("v1", "NodePool"),
        OperatorFamily::Vpa => ("v1", "VerticalPodAutoscaler"),
        OperatorFamily::ExternalSecrets => ("v1", "ExternalSecret"),
    };
    CrdKind {
        group: family.group().to_owned(),
        version: version.to_owned(),
        kind: kind.to_owned(),
        plural: family.plural().to_owned(),
        namespaced: family != OperatorFamily::Karpenter,
        access: Access::Listable,
    }
}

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

fn app(name: &str, rv: &str, health: &str, sync: &str) -> CustomObject {
    object(
        "argocd",
        name,
        rv,
        json!({
            "spec": {"project": "default"},
            "status": {"health": {"status": health}, "sync": {"status": sync}},
        }),
    )
}

fn kustomization(
    name: &str,
    rv: &str,
    ready: Option<(&str, &str)>,
    suspended: bool,
) -> CustomObject {
    let conditions: Vec<Value> = ready
        .map(|(status, reason)| json!({"type": "Ready", "status": status, "reason": reason}))
        .into_iter()
        .collect();
    object(
        "flux-system",
        name,
        rv,
        json!({"spec": {"suspend": suspended}, "status": {"conditions": conditions}}),
    )
}

fn live(rows: Vec<CustomObject>) -> Step<CustomObject> {
    Step::Rows(rows, ResultScope::Complete)
}

/// Argo CD applications: every health value and every sync value once, plus one health string
/// the app does not know (`Hibernating`), so the unknown state has a fixture.
fn argo_apps() -> Vec<CustomObject> {
    vec![
        app("catalog", "7001", "Healthy", "Synced"),
        app("checkout", "7002", "Progressing", "OutOfSync"),
        app("search", "7003", "Degraded", "OutOfSync"),
        app("batch-jobs", "7004", "Suspended", "Synced"),
        app("legacy-api", "7005", "Missing", "OutOfSync"),
        app("mystery", "7006", "Unknown", "Unknown"),
        app("preview-7", "7007", "Hibernating", "Synced"),
    ]
}

fn flux_kustomizations() -> Vec<CustomObject> {
    vec![
        kustomization(
            "apps",
            "5001",
            Some(("True", "ReconciliationSucceeded")),
            false,
        ),
        kustomization("infra", "5002", Some(("False", "BuildFailed")), false),
        kustomization(
            "nightly",
            "5003",
            Some(("True", "ReconciliationSucceeded")),
            true,
        ),
        kustomization("fresh", "5004", None, false),
        kustomization("syncing", "5005", Some(("Unknown", "Progressing")), false),
    ]
}

/// A rollout paused at step 1 of 3, and the failing analysis run that belongs to it.
fn rollouts() -> (Vec<CustomObject>, Vec<CustomObject>) {
    let rollout = object(
        "shop",
        "checkout-api",
        "9001",
        json!({
            "spec": {"paused": false, "strategy": {"canary": {"steps": [
                {"setWeight": 20}, {"pause": {}}, {"setWeight": 60}]}}},
            "status": {"phase": "Paused", "currentStepIndex": 1,
                       "pauseConditions": [{"reason": "CanaryPauseStep"}]},
        }),
    );
    let analysis = object(
        "shop",
        "checkout-api-5d8f-2",
        "9101",
        json!({"status": {"phase": "Failed", "message": "metric error-rate failed"}}),
    );
    (vec![rollout], vec![analysis])
}

/// The `(group, plural)` key of an External Secrets kind's script.
pub(super) fn scripted_objects(plural: &str) -> (String, String) {
    ("external-secrets.io".to_owned(), plural.to_owned())
}

fn objects_for_staging() -> BTreeMap<(String, String), Vec<Step<CustomObject>>> {
    let (rollouts, analysis) = rollouts();
    let mut map = BTreeMap::new();
    map.insert(
        ("argoproj.io".to_owned(), "applications".to_owned()),
        vec![live(argo_apps())],
    );
    map.insert(
        (
            "kustomize.toolkit.fluxcd.io".to_owned(),
            "kustomizations".to_owned(),
        ),
        vec![live(flux_kustomizations())],
    );
    map.insert(
        ("argoproj.io".to_owned(), "rollouts".to_owned()),
        vec![live(rollouts)],
    );
    super::delivery_data::more_objects(&mut map);
    map.insert(
        ("argoproj.io".to_owned(), "analysisruns".to_owned()),
        vec![live(analysis)],
    );
    map
}

/// The delivery states of the demo context named `context` (see `demo_for`), for tests that
/// script a context of their own with the demo's objects.
pub fn demo_delivery(context: &str) -> DeliveryScenario {
    demo_for(context)
}

/// The delivery states of the demo contexts. `staging-eu`: all three tools installed with data.
/// `kind-dev`: Argo CD and Flux installed, Argo Rollouts not (one tool not installed).
/// `prod-payments`: Argo CD installed but the list is forbidden, Flux installed, Argo Rollouts
/// served at a version the app does not parse. `edge-lab` (signed out): nothing scripted.
pub(super) fn demo_for(context: &str) -> DeliveryScenario {
    let all = |family| installed(family);
    match context {
        "staging-eu" => DeliveryScenario {
            presence: Some(OperatorFamily::ALL.into_iter().map(all).collect()),
            objects: objects_for_staging(),
            ..super::delivery_data::staging_extras()
        },
        "kind-dev" => DeliveryScenario {
            presence: Some(vec![
                installed(OperatorFamily::ArgoCd),
                installed(OperatorFamily::Flux),
                judged(OperatorFamily::ArgoRollouts, CrdSeen::Absent),
                judged(OperatorFamily::ExternalSecrets, CrdSeen::Absent),
            ]),
            objects: BTreeMap::new(),
            ..super::delivery_data::kind_dev_extras()
        },
        "prod-payments" => DeliveryScenario {
            presence: Some(vec![
                judged(
                    OperatorFamily::ArgoCd,
                    CrdSeen::Present {
                        served: vec!["v1alpha1".to_owned()],
                        access: Access::Forbidden,
                    },
                ),
                installed(OperatorFamily::Flux),
                judged(
                    OperatorFamily::ArgoRollouts,
                    CrdSeen::Present {
                        served: vec!["v2".to_owned()],
                        access: Access::Listable,
                    },
                ),
                judged(
                    OperatorFamily::ExternalSecrets,
                    CrdSeen::Present {
                        served: vec!["v1beta1".to_owned()],
                        access: Access::Listable,
                    },
                ),
            ]),
            objects: BTreeMap::new(),
            tracking: Some(kubecortex_core::TrackingKnowledge::Unknown {
                reason: "the user may not read ConfigMaps in the Argo CD namespace".to_owned(),
            }),
            ..DeliveryScenario::default()
        },
        _ => DeliveryScenario::default(),
    }
}
