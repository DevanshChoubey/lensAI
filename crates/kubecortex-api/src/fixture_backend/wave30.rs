//! Wave 30 (Delivery gaps) demo variants. Each starts from the demo with an hour's pause and
//! changes one context, so the demo itself (and every count derived from it) stays as it is.
//! Every name is fictional (rule E7).

use super::{FixtureBackend, Scenario, Step, demo};
use kubecortex_core::{
    CrdSeen, CustomObject, EventRow, EventType, ObjectLifecycle, OperatorFamily, OwnerMark,
    QueryErrorKind, ResultScope,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// The `(group, plural)` keys of the Argo CD kinds the delivery screens read.
const ARGO_KINDS: [(&str, &str); 3] = [
    ("argoproj.io", "applications"),
    ("argoproj.io", "applicationsets"),
    ("argoproj.io", "appprojects"),
];

/// The demo contexts with an hour's pause, `staging-eu` changed by `change`.
fn staging_with(change: impl FnOnce(&mut Scenario)) -> FixtureBackend {
    let mut contexts = demo::contexts(Duration::from_secs(3600));
    if let Some((_, scenario)) = contexts.iter_mut().find(|(i, _)| i.id.0 == "staging-eu") {
        change(scenario);
    }
    FixtureBackend::new(contexts)
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with `staging-eu` as a
    /// cluster without a readable Argo CD: its Application CRD is seen as `argo` says (absent, or
    /// served but forbidden) and no Argo CD object is scripted. Flux and Argo Rollouts are as in
    /// the demo. Wave 30: the `GitOps` list must not need Argo CD.
    pub fn demo_without_argo(argo: &CrdSeen) -> Self {
        staging_with(|scenario| {
            let delivery = &mut scenario.delivery;
            for (group, plural) in ARGO_KINDS {
                delivery
                    .objects
                    .remove(&(group.to_owned(), plural.to_owned()));
            }
            if let Some(statuses) = &mut delivery.presence {
                for status in statuses
                    .iter_mut()
                    .filter(|s| s.family == OperatorFamily::ArgoCd)
                {
                    *status = super::delivery::judged(OperatorFamily::ArgoCd, argo.clone());
                }
            }
        })
    }
}

/// A custom-object row of `kind` in `shop`, owned by `owner` (kind, name).
fn owned_object(name: &str, rv: &str, owner: (&str, &str), status: Value) -> CustomObject {
    CustomObject {
        namespace: Some("shop".to_owned()),
        name: name.to_owned(),
        resource_version: rv.to_owned(),
        created: Some(super::fixture_epoch()),
        labels: BTreeMap::new(),
        annotations: BTreeMap::new(),
        fields: BTreeMap::from([("status".to_owned(), status)]),
        lifecycle: ObjectLifecycle {
            owners: vec![OwnerMark {
                kind: owner.0.to_owned(),
                name: owner.1.to_owned(),
            }],
            ..ObjectLifecycle::default()
        },
    }
}

fn shop_event(involved: (&str, &str), kind: EventType, reason: &str, minutes_ago: u64) -> EventRow {
    let at = super::fixture_epoch()
        .checked_sub(Duration::from_secs(minutes_ago * 60))
        .unwrap_or(super::fixture_epoch());
    EventRow {
        namespace: "shop".to_owned(),
        involved: (involved.0.to_owned(), involved.1.to_owned()),
        event_type: kind,
        reason: reason.to_owned(),
        message: format!("{reason} ({} {})", involved.0, involved.1),
        count: 1,
        first_seen: Some(at),
        last_seen: Some(at),
    }
}

/// The objects the `checkout` Application's declared Deployment `shop/checkout-api` owns: one
/// `ReplicaSet` and two Pods (one crash-looping, 7 restarts; one Pending); Jobs are refused
/// (RBAC). The Deployment itself (2 wanted, 2 updated, 1 available) for its found health; no
/// `StatefulSet` or `DaemonSet`. Each step is the full list, live; the `Hang` keeps the watch
/// open.
fn owned_scripts(objects: &mut BTreeMap<(String, String), Vec<Step<CustomObject>>>) {
    let rs = "checkout-api-7d9f8c6b5";
    let mut deployment = owned_object(
        "checkout-api",
        "8001",
        ("", ""),
        json!({"replicas": 2, "updatedReplicas": 2, "readyReplicas": 1, "availableReplicas": 1}),
    );
    deployment.lifecycle.owners.clear();
    deployment
        .fields
        .insert("spec".to_owned(), json!({"replicas": 2}));
    objects.insert(
        ("apps".to_owned(), "deployments".to_owned()),
        vec![
            Step::Rows(vec![deployment], ResultScope::Complete),
            Step::Hang,
        ],
    );
    for plural in ["statefulsets", "daemonsets"] {
        objects.insert(
            ("apps".to_owned(), plural.to_owned()),
            vec![Step::Rows(Vec::new(), ResultScope::Complete), Step::Hang],
        );
    }
    objects.insert(
        ("apps".to_owned(), "replicasets".to_owned()),
        vec![
            Step::Rows(
                vec![{
                    let mut o = owned_object(
                        rs,
                        "8101",
                        ("Deployment", "checkout-api"),
                        json!({"replicas": 2, "readyReplicas": 1}),
                    );
                    o.fields.insert("spec".to_owned(), json!({"replicas": 2}));
                    o
                }],
                ResultScope::Complete,
            ),
            Step::Hang,
        ],
    );
    objects.insert(
        (String::new(), "pods".to_owned()),
        vec![
            Step::Rows(
                vec![
                    owned_object(
                        "checkout-api-7d9f8c6b5-2xkqp",
                        "8201",
                        ("ReplicaSet", rs),
                        json!({"phase": "Running", "containerStatuses": [{"name": "api",
                            "ready": false, "restartCount": 7,
                            "state": {"waiting": {"reason": "CrashLoopBackOff"}}}]}),
                    ),
                    owned_object(
                        "checkout-api-7d9f8c6b5-9wq4m",
                        "8202",
                        ("ReplicaSet", rs),
                        json!({"phase": "Pending"}),
                    ),
                ],
                ResultScope::Complete,
            ),
            Step::Hang,
        ],
    );
    objects.insert(
        ("batch".to_owned(), "jobs".to_owned()),
        vec![Step::Failed(
            QueryErrorKind::Forbidden,
            "jobs.batch is forbidden: User \"demo\" cannot list resource \"jobs\" in API group \
             \"batch\" in the namespace \"shop\""
                .to_owned(),
        )],
    );
}

/// Seven events in `shop` about `checkout-api` and what it owns, minutes before the fixture
/// epoch: Deployment `ScalingReplicaSet` (30), `ReplicaSet` `SuccessfulCreate` (29), Pod 2xkqp
/// Scheduled (28), Pulled (27), Started (26), `BackOff` warning (5); Pod 9wq4m
/// `FailedScheduling` warning (3). And one about another Deployment, `web` (1), which is not `checkout-api`'s.
fn shop_events() -> Vec<EventRow> {
    let pod = ("Pod", "checkout-api-7d9f8c6b5-2xkqp");
    vec![
        shop_event(
            ("Deployment", "checkout-api"),
            EventType::Normal,
            "ScalingReplicaSet",
            30,
        ),
        shop_event(
            ("ReplicaSet", "checkout-api-7d9f8c6b5"),
            EventType::Normal,
            "SuccessfulCreate",
            29,
        ),
        shop_event(pod, EventType::Normal, "Scheduled", 28),
        shop_event(pod, EventType::Normal, "Pulled", 27),
        shop_event(pod, EventType::Normal, "Started", 26),
        shop_event(pod, EventType::Warning, "BackOff", 5),
        shop_event(
            ("Pod", "checkout-api-7d9f8c6b5-9wq4m"),
            EventType::Warning,
            "FailedScheduling",
            3,
        ),
        shop_event(
            ("Deployment", "web"),
            EventType::Normal,
            "ScalingReplicaSet",
            1,
        ),
    ]
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with what `staging-eu`'s
    /// `checkout` Application owns in `shop` (a `ReplicaSet` and two Pods under its Deployment
    /// `checkout-api`; Jobs refused) and eight events in `shop`. Wave 30: the Tree's Workloads
    /// and Everything scopes and the Changes tab's events.
    pub fn demo_with_owned() -> Self {
        staging_with(with_owned)
    }
}

/// Adds the owned objects and the `shop` events to `scenario`.
fn with_owned(scenario: &mut Scenario) {
    owned_scripts(&mut scenario.delivery.objects);
    if let Some(Step::Rows(rows, _)) = scenario.events.first_mut() {
        rows.extend(shop_events());
    }
}

/// Changes the `checkout` Application in every scripted step of `scenario`'s applications watch.
fn on_checkout(scenario: &mut Scenario, change: impl Fn(&mut CustomObject)) {
    let key = ("argoproj.io".to_owned(), "applications".to_owned());
    for step in scenario
        .delivery
        .objects
        .get_mut(&key)
        .into_iter()
        .flatten()
    {
        if let Step::Rows(rows, _) = step {
            rows.iter_mut()
                .filter(|o| o.name == "checkout")
                .for_each(&change);
        }
    }
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with `staging-eu`'s
    /// `checkout` being deleted: `metadata.deletionTimestamp` ten minutes before the fixture
    /// epoch, held by the finalizer `resources-finalizer.argocd.argoproj.io`. Wave 30: the page
    /// header's deletion line and the changes it turns off.
    pub fn demo_checkout_deleting() -> Self {
        staging_with(|scenario| {
            on_checkout(scenario, |o| {
                o.lifecycle.deleting_since =
                    super::fixture_epoch().checked_sub(Duration::from_secs(600));
                o.lifecycle.finalizers = vec!["resources-finalizer.argocd.argoproj.io".to_owned()];
            });
        })
    }

    /// Like [`FixtureBackend::demo_with_owned`], with `staging-eu`'s `checkout` reporting its
    /// declared Deployment `shop/checkout-api` as Degraded. Wave 30: an issue about a declared
    /// resource jumps to the Changes tab.
    pub fn demo_checkout_degraded() -> Self {
        staging_with(|scenario| {
            with_owned(scenario);
            on_checkout(scenario, degrade_checkout_api);
        })
    }
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_with_owned`], with `staging-eu`'s `checkout` written by an
    /// Argo CD 3 that keeps resource health in its app tree (`status.resourceHealthSource:
    /// appTree`): no declared resource records a health. Wave 30: the Tree's found health.
    pub fn demo_with_owned_app_tree() -> Self {
        staging_with(|scenario| {
            with_owned(scenario);
            on_checkout(scenario, |o| {
                if let Some(status) = o.fields.get_mut("status").and_then(Value::as_object_mut) {
                    status.insert("resourceHealthSource".to_owned(), json!("appTree"));
                    for r in status
                        .get_mut("resources")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        if let Some(fields) = r.as_object_mut() {
                            fields.remove("health");
                        }
                    }
                }
            });
        })
    }
}

/// Sets the health of `checkout`'s declared Deployment `checkout-api` to Degraded.
fn degrade_checkout_api(o: &mut CustomObject) {
    let resources = o
        .fields
        .get_mut("status")
        .and_then(|s| s.get_mut("resources"))
        .and_then(Value::as_array_mut);
    for r in resources.into_iter().flatten() {
        if r.get("kind").and_then(Value::as_str) == Some("Deployment")
            && let Some(fields) = r.as_object_mut()
        {
            fields.insert("health".to_owned(), json!({"status": "Degraded"}));
        }
    }
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with `staging-eu`'s
    /// rollout `shop/checkout-api` recording when its pause began (`status.pauseConditions[]
    /// .startTime` 2027-01-15T07:56:00Z, four minutes before the fixture epoch
    /// 2027-01-15T08:00:00Z), and a second rollout `shop/search-web`, Healthy and not paused.
    /// Wave 30: Rollouts in Recent activity, and the Rollouts screen narrowed by a home number.
    pub fn demo_with_rollout_pause() -> Self {
        staging_with(|scenario| {
            let key = ("argoproj.io".to_owned(), "rollouts".to_owned());
            for step in scenario
                .delivery
                .objects
                .get_mut(&key)
                .into_iter()
                .flatten()
            {
                if let Step::Rows(rows, _) = step {
                    for row in rows.iter_mut().filter(|o| o.name == "checkout-api") {
                        if let Some(status) =
                            row.fields.get_mut("status").and_then(Value::as_object_mut)
                        {
                            status.insert(
                                "pauseConditions".to_owned(),
                                json!([{"reason": "CanaryPauseStep", "startTime": "2027-01-15T07:56:00Z"}]),
                            );
                        }
                    }
                    rows.push(search_web());
                }
            }
        })
    }
}

/// A Healthy canary rollout, not paused, with no analysis.
fn search_web() -> CustomObject {
    CustomObject {
        namespace: Some("shop".to_owned()),
        name: "search-web".to_owned(),
        resource_version: "9002".to_owned(),
        created: Some(super::fixture_epoch()),
        labels: BTreeMap::new(),
        annotations: BTreeMap::new(),
        fields: BTreeMap::from([
            (
                "spec".to_owned(),
                json!({"strategy": {"canary": {"steps": [{"setWeight": 50}]}}}),
            ),
            (
                "status".to_owned(),
                json!({"phase": "Healthy", "currentStepIndex": 1}),
            ),
        ]),
        lifecycle: ObjectLifecycle::default(),
    }
}

/// Every Flux kind's watch in `scenario` answering 404 as an API server does for an API group it
/// does not route (the body "404 page not found"): the CRDs are not installed.
fn flux_not_served(scenario: &mut Scenario) {
    for (key, steps) in &mut scenario.delivery.objects {
        if key.0.ends_with(".fluxcd.io") {
            *steps = vec![Step::Failed(
                QueryErrorKind::NotServed,
                "404 page not found".to_owned(),
            )];
        }
    }
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with `staging-eu` as a
    /// cluster that has Argo CD and no Flux: the Flux CRDs are absent (presence says so) and
    /// every Flux watch answers 404. Wave 30: Flux not installed is not a read failure.
    pub fn demo_without_flux_served() -> Self {
        staging_with(|scenario| {
            flux_not_served(scenario);
            if let Some(statuses) = &mut scenario.delivery.presence {
                for status in statuses
                    .iter_mut()
                    .filter(|s| s.family == OperatorFamily::Flux)
                {
                    *status = super::delivery::judged(OperatorFamily::Flux, CrdSeen::Absent);
                }
            }
        })
    }

    /// Like [`FixtureBackend::demo_without_flux_served`], but the presence read (taken when the
    /// context opened) still says Flux is installed: only the 404s of the Flux watches say it is
    /// not (it was removed since, or the presence read is stale).
    pub fn demo_flux_unrouted() -> Self {
        staging_with(flux_not_served)
    }
}
