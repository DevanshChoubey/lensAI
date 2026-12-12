//! Scale, restart, cordon and uncordon: a JSON merge patch on the object itself that carries
//! `metadata.resourceVersion`, sent first with server dry run and then for real (rules A4, A5).
//!
//! The version in the patch body is an optimistic-lock precondition: the server applies the
//! patch to the current object and refuses the write with `409 Conflict` when the resulting
//! object's `resourceVersion` is not the current one. A conflict is reported and never retried
//! (rule A5). The scale subresource is not used, so the version that is read is the version of
//! the object that is written. Whether a real API server answers 409 for a stale version in a
//! merge patch is derived from the API concepts page, not yet observed (wave-3.md).

use super::classify::query_error;
use super::kube_error::{CallError, call};
use crate::actions::target_of;
use kubecortex_core::{Action, ActionOutcome};
use kubecortex_core::{Clock, DryRun, ObjectRef, QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::Deployment;
use kubecortex_kube::k8s_openapi::api::core::v1::Node;
use kubecortex_kube::k8s_openapi::serde::Serialize;
use kubecortex_kube::k8s_openapi::serde::de::DeserializeOwned;
use kubecortex_kube::k8s_openapi::serde_json::{self, Value, json};
use kubecortex_kube::kube::api::{Patch, PatchParams};
use kubecortex_kube::kube::{Api, Resource, ResourceExt};
use std::fmt::Debug;
use std::time::SystemTime;

/// The field manager recorded for these writes (rule A9 asks for a named manager): the one
/// `kubecortex-kube` uses for server-side apply, so every write of the app has one name. Earlier
/// versions used `lensai`; none of these writes is a server-side apply, so none can conflict with
/// fields set under that name (the apply path handles that, see `manifest::FIELD_MANAGER`).
pub(super) const FIELD_MANAGER: &str = kubecortex_kube::manifest::FIELD_MANAGER;
/// The pod template annotation `kubectl rollout restart` sets.
const RESTART_ANNOTATION: &str = "kubectl.kubernetes.io/restartedAt";

/// What a patch action changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    /// `spec.replicas`.
    Scale(i32),
    /// The pod template's restart annotation, set to this RFC 3339 time.
    Restart(String),
    /// `spec.unschedulable`.
    Unschedulable(bool),
    /// `spec.suspend` of a `CronJob` (Wave 40).
    Suspend(bool),
    /// The image of named containers in the pod template (Wave 40), as `(container, image)`.
    /// Sent as a strategic merge patch: a JSON merge patch would replace the whole container
    /// list, and the containers merge by name only in a strategic one.
    SetImage(Vec<(String, String)>),
}

impl Change {
    /// The change an action asks for, or why it cannot be sent. Nothing has reached the cluster
    /// when this fails. `now` is the injected clock's time (rule A7).
    pub(super) fn from_action(action: Action, now: SystemTime) -> Result<Self, String> {
        match action {
            Action::ScaleDeployment { replicas } => {
                i32::try_from(replicas).map(Self::Scale).map_err(|_| {
                    format!("{replicas} replicas is more than the API's 32-bit field holds")
                })
            }
            Action::RestartDeployment => restart_stamp(now).map(Self::Restart),
            Action::CordonNode => Ok(Self::Unschedulable(true)),
            Action::UncordonNode => Ok(Self::Unschedulable(false)),
            Action::DeletePod | Action::EvictPod | Action::DrainNode => {
                Err(format!("{} is not a single patch", action.verb()))
            }
        }
    }

    /// The merge patch, bound to `resource_version`.
    pub(super) fn body(&self, resource_version: &str) -> Value {
        let metadata = json!({"resourceVersion": resource_version});
        match self {
            Self::Scale(replicas) => {
                json!({"metadata": metadata, "spec": {"replicas": replicas}})
            }
            Self::Restart(stamp) => json!({
                "metadata": metadata,
                "spec": {"template": {"metadata": {"annotations": {RESTART_ANNOTATION: stamp}}}}
            }),
            Self::Unschedulable(value) => {
                json!({"metadata": metadata, "spec": {"unschedulable": value}})
            }
            Self::Suspend(value) => json!({"metadata": metadata, "spec": {"suspend": value}}),
            Self::SetImage(images) => {
                let containers: Vec<Value> = images
                    .iter()
                    .map(|(name, image)| json!({"name": name, "image": image}))
                    .collect();
                json!({
                    "metadata": metadata,
                    "spec": {"template": {"spec": {"containers": containers}}}
                })
            }
        }
    }

    /// Whether the patch must be sent as a strategic merge patch.
    pub(super) fn is_strategic(&self) -> bool {
        match self {
            Self::SetImage(_) => true,
            Self::Scale(_) | Self::Restart(_) | Self::Unschedulable(_) | Self::Suspend(_) => false,
        }
    }

    /// Where the changed value sits in the object, as a JSON pointer.
    fn pointer(&self) -> String {
        match self {
            Self::Scale(_) => "/spec/replicas".to_owned(),
            Self::Restart(_) => format!(
                "/spec/template/metadata/annotations/{}",
                RESTART_ANNOTATION.replace('/', "~1")
            ),
            Self::Unschedulable(_) => "/spec/unschedulable".to_owned(),
            Self::Suspend(_) => "/spec/suspend".to_owned(),
            Self::SetImage(_) => "/spec/template/spec/containers".to_owned(),
        }
    }

    /// Whether the object the server answered a dry run with shows the change.
    fn shown_in(&self, after: &Value) -> bool {
        match self {
            Self::SetImage(images) => {
                let containers = after.pointer(&self.pointer()).and_then(Value::as_array);
                images.iter().all(|(name, image)| {
                    containers.is_some_and(|all| {
                        all.iter().any(|c| {
                            c.get("name").and_then(Value::as_str) == Some(name)
                                && c.get("image").and_then(Value::as_str) == Some(image)
                        })
                    })
                })
            }
            Self::Scale(_) | Self::Restart(_) | Self::Unschedulable(_) | Self::Suspend(_) => {
                after.pointer(&self.pointer()) == Some(&self.expected())
            }
        }
    }

    fn expected(&self) -> Value {
        match self {
            Self::Scale(n) => json!(n),
            Self::Restart(stamp) => json!(stamp),
            Self::Unschedulable(v) | Self::Suspend(v) => json!(v),
            Self::SetImage(_) => Value::Null,
        }
    }
}

/// RFC 3339 UTC to the second, the format `kubectl rollout restart` writes.
pub(super) fn restart_stamp(now: SystemTime) -> Result<String, String> {
    let ts = jiff::Timestamp::try_from(now)
        .map_err(|_| "the clock's time cannot be written as a timestamp".to_owned())?;
    jiff::Timestamp::from_second(ts.as_second())
        .map(|t| t.to_string())
        .map_err(|_| "the clock's time cannot be written as a timestamp".to_owned())
}

/// The options of a patch call: server dry run when asked, never forced.
pub(super) fn patch_params(dry_run: bool) -> PatchParams {
    let mut params = PatchParams {
        field_manager: Some(FIELD_MANAGER.to_owned()),
        ..PatchParams::default()
    };
    params.dry_run = dry_run;
    params
}

/// What the dry run's summary says, built from the object the server returned for the dry run.
/// `Err` is the reason the response does not show the change, which makes the dry run
/// `NotOffered` (fail closed, rule A4).
pub(super) fn dry_run_summary(
    change: &Change,
    what: &str,
    name: &str,
    before: &Value,
    after: &Value,
) -> Result<String, String> {
    let pointer = change.pointer();
    if !change.shown_in(after) {
        return Err(format!(
            "the server's dry run response does not show {what} {name} with the requested change"
        ));
    }
    let was = before.pointer(&pointer);
    Ok(match change {
        Change::Scale(n) => match was.and_then(Value::as_i64) {
            Some(old) => format!(
                "Server dry run accepted: {what} {name} would go from {old} to {n} replicas"
            ),
            None => format!("Server dry run accepted: {what} {name} would be set to {n} replicas"),
        },
        Change::Restart(stamp) => format!(
            "Server dry run accepted: {what} {name} would be restarted (pod template annotation \
             {RESTART_ANNOTATION} set to {stamp})"
        ),
        Change::Unschedulable(true) if was == Some(&json!(true)) => format!(
            "Server dry run accepted: {what} {name} is already cordoned; this changes nothing"
        ),
        Change::Unschedulable(true) => {
            format!("Server dry run accepted: {what} {name} would be cordoned")
        }
        Change::Unschedulable(false) if was != Some(&json!(true)) => format!(
            "Server dry run accepted: {what} {name} is already schedulable; this changes nothing"
        ),
        Change::Unschedulable(false) => {
            format!("Server dry run accepted: {what} {name} would be uncordoned")
        }
        Change::Suspend(_) | Change::SetImage(_) => {
            super::workload_actions::accepted_words(change, what, name)
        }
    })
}

/// The dry run as the gate sees it (as for delete pod): a refusal from the server is a
/// [`DryRun::Rejected`], an unanswered call is the `Err`.
pub(super) fn dry_run_result(
    target: &Target,
    answer: Result<String, CallError>,
) -> Result<DryRun, Box<QueryError>> {
    match answer {
        Ok(summary) => Ok(DryRun::Accepted { summary }),
        Err(error) if error.server_answered() => Ok(DryRun::Rejected(error.to_query_error(target))),
        Err(error) => Err(Box::new(error.to_query_error(target))),
    }
}

/// What the real call's result is as an outcome (rule A5).
pub(super) fn patch_outcome(
    target: &Target,
    what: &str,
    name: &str,
    resource_version: &str,
    result: Result<(), CallError>,
    done: String,
) -> ActionOutcome {
    let error = match result {
        Ok(()) => return ActionOutcome::Done { summary: done },
        Err(error) => error,
    };
    match error.status_code() {
        Some(409) => ActionOutcome::Conflict {
            confirmed_version: resource_version.to_owned(),
            message: format!(
                "{what} {name} changed after you confirmed (it was at resource version \
                 {resource_version}), so nothing was changed. Review it and confirm again."
            ),
        },
        Some(404) => {
            let mut failure = error.to_query_error(target);
            failure.message = format!("the {what} no longer exists: {name} was not found");
            ActionOutcome::Failed(failure)
        }
        Some(_) => ActionOutcome::Failed(error.to_query_error(target)),
        None => {
            let mut failure = error.to_query_error(target);
            failure.message = format!(
                "{}. The server may or may not have received the change: check the {what} before \
                 trying again.",
                failure.message
            );
            ActionOutcome::Failed(failure)
        }
    }
}

fn done_summary(change: &Change, what: &str, name: &str) -> String {
    match change {
        Change::Scale(n) => {
            format!("Scale of {what} {name} to {n} replicas accepted by the server")
        }
        Change::Restart(_) => {
            format!("Restart of {what} {name} accepted by the server; its pods are being replaced")
        }
        Change::Suspend(_) | Change::SetImage(_) => {
            super::workload_actions::done_words(change, what, name)
        }
        Change::Unschedulable(true) => format!("Node {name} is cordoned"),
        Change::Unschedulable(false) => format!("Node {name} is uncordoned"),
    }
}

fn other(target: &Target, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message,
    }
}

/// Reads the object and its resource version. An object with no version cannot be bound to.
pub(super) async fn read<K>(
    api: &Api<K>,
    name: &str,
    shown: &Target,
    what: &str,
) -> Result<(K, String), Box<QueryError>>
where
    K: Resource + Clone + DeserializeOwned + Debug,
{
    let object = call(api.get(name))
        .await
        .map_err(|e| Box::new(e.to_query_error(shown)))?;
    let version = object
        .resource_version()
        .filter(|rv| !rv.is_empty())
        .ok_or_else(|| {
            Box::new(other(
                shown,
                format!(
                    "the server returned the {what} without a resource version, so the change \
                     cannot be bound to it"
                ),
            ))
        })?;
    Ok((object, version))
}

pub(super) fn to_value<K: Serialize>(
    object: &K,
    target: &Target,
) -> Result<Value, Box<QueryError>> {
    serde_json::to_value(object)
        .map_err(|_| Box::new(other(target, "the object could not be read".into())))
}

/// Dry run of `change` on one object, with the version it saw.
async fn prepare_on<K>(
    api: Api<K>,
    name: &str,
    shown: &Target,
    what: &str,
    change: &Change,
) -> Result<(String, DryRun), Box<QueryError>>
where
    K: Resource + Clone + DeserializeOwned + Debug + Serialize,
{
    let (current, version) = read(&api, name, shown, what).await?;
    let before = to_value(&current, shown)?;
    let dry_run = dry_run_on(&api, name, shown, what, change, &version, &before).await?;
    Ok((version, dry_run))
}

/// The server's answer to a dry run of `change` at `version`, where `before` is the object there.
pub(super) async fn dry_run_on<K>(
    api: &Api<K>,
    name: &str,
    shown: &Target,
    what: &str,
    change: &Change,
    version: &str,
    before: &Value,
) -> Result<DryRun, Box<QueryError>>
where
    K: Resource + Clone + DeserializeOwned + Debug + Serialize,
{
    let body = change.body(version);
    let answer = send(api, name, &patch_params(true), change, &body).await;
    match answer {
        Ok(after) => {
            let summary = dry_run_summary(change, what, name, before, &to_value(&after, shown)?);
            Ok(match summary {
                Ok(summary) => DryRun::Accepted { summary },
                Err(reason) => DryRun::NotOffered { reason },
            })
        }
        Err(error) => dry_run_result(shown, Err(error)),
    }
}

/// Sends `body` as the kind of patch `change` needs.
async fn send<K>(
    api: &Api<K>,
    name: &str,
    params: &PatchParams,
    change: &Change,
    body: &Value,
) -> Result<K, CallError>
where
    K: Resource + Clone + DeserializeOwned + Debug,
{
    if change.is_strategic() {
        call(api.patch(name, params, &Patch::Strategic(body))).await
    } else {
        call(api.patch(name, params, &Patch::Merge(body))).await
    }
}

/// The real patch of `change`, bound to `version`.
pub(super) async fn execute_on<K>(
    api: Api<K>,
    name: &str,
    shown: &Target,
    what: &str,
    version: &str,
    change: &Change,
) -> ActionOutcome
where
    K: Resource + Clone + DeserializeOwned + Debug,
{
    let body = change.body(version);
    let result = send(&api, name, &patch_params(false), change, &body)
        .await
        .map(|_| ());
    patch_outcome(
        shown,
        what,
        name,
        version,
        result,
        done_summary(change, what, name),
    )
}

/// Dry-runs scale, restart, cordon or uncordon on `target`.
pub(super) async fn prepare(
    cache: &ClientCache,
    clock: &dyn Clock,
    action: Action,
    target: &ObjectRef,
) -> Result<(String, DryRun), Box<QueryError>> {
    let shown = target_of(target);
    let change = Change::from_action(action, clock.now())
        .map_err(|m| Box::new(other(&shown, format!("{m}; nothing was changed"))))?;
    let client = cache
        .get(&target.context.0)
        .await
        .map_err(|m| Box::new(query_error(&shown, &m)))?;
    match &change {
        Change::Scale(_) | Change::Restart(_) => {
            let ns = target
                .namespace
                .as_deref()
                .ok_or_else(|| Box::new(other(&shown, "a deployment needs a namespace".into())))?;
            let api = Api::<Deployment>::namespaced(client, ns);
            prepare_on(api, &target.name, &shown, "deployment", &change).await
        }
        Change::Unschedulable(_) => {
            prepare_on(
                Api::<Node>::all(client),
                &target.name,
                &shown,
                "node",
                &change,
            )
            .await
        }
        // Built only by the workload actions, never from an `Action` (`workload_actions`).
        Change::Suspend(_) | Change::SetImage(_) => Err(Box::new(other(
            &shown,
            "this change is not an action of this kind; nothing was changed".into(),
        ))),
    }
}

/// Sends scale, restart, cordon or uncordon, bound to `resource_version`.
pub(super) async fn execute(
    cache: &ClientCache,
    clock: &dyn Clock,
    action: Action,
    target: &ObjectRef,
    resource_version: &str,
) -> ActionOutcome {
    let shown = target_of(target);
    if resource_version.is_empty() {
        // Without a version the patch would be unconditional (rule A5).
        return ActionOutcome::Failed(other(
            &shown,
            "no resource version was confirmed, so nothing was changed".to_owned(),
        ));
    }
    let change = match Change::from_action(action, clock.now()) {
        Ok(change) => change,
        Err(m) => return ActionOutcome::Failed(other(&shown, format!("{m}; nothing was changed"))),
    };
    let client = match cache.get(&target.context.0).await {
        Ok(client) => client,
        Err(m) => return ActionOutcome::Failed(query_error(&shown, &m)),
    };
    let name = &target.name;
    match &change {
        Change::Scale(_) | Change::Restart(_) => {
            let Some(ns) = target.namespace.as_deref() else {
                return ActionOutcome::Failed(other(
                    &shown,
                    "a deployment needs a namespace".into(),
                ));
            };
            let api = Api::<Deployment>::namespaced(client, ns);
            execute_on(api, name, &shown, "deployment", resource_version, &change).await
        }
        Change::Unschedulable(_) => {
            let api = Api::<Node>::all(client);
            execute_on(api, name, &shown, "node", resource_version, &change).await
        }
        Change::Suspend(_) | Change::SetImage(_) => ActionOutcome::Failed(other(
            &shown,
            "this change is not an action of this kind; nothing was changed".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;
    use kubecortex_kube::kube;
    use kubecortex_kube::kube::core::{Request, Status};
    use std::time::{Duration, UNIX_EPOCH};

    fn target() -> Target {
        Target {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: "Deployment".to_owned(),
            name: Some("checkout-api".to_owned()),
        }
    }

    fn status(code: u16, message: &str, reason: &str) -> Result<(), CallError> {
        Err(CallError::Kube(kube::Error::Api(Box::new(
            Status::failure(message, reason).with_code(code),
        ))))
    }

    #[test]
    fn the_patches_set_the_documented_fields_and_carry_the_version() {
        // provenance: derived from the apps/v1 Deployment reference (spec.replicas;
        // spec.template.metadata.annotations; the restart annotation name is the one `kubectl
        // rollout restart` documents) and core/v1 Node (spec.unschedulable), and from RFC 7386
        // (JSON merge patch). `metadata.resourceVersion` is the optimistic-lock field of the
        // API concepts page. Read offline 2026-11-29 via k8s-openapi 0.28 field docs.
        assert_eq!(
            Change::Scale(3).body("48213"),
            json!({"metadata": {"resourceVersion": "48213"}, "spec": {"replicas": 3}})
        );
        assert_eq!(
            Change::Restart("2027-01-15T08:00:00Z".to_owned()).body("48213"),
            json!({
                "metadata": {"resourceVersion": "48213"},
                "spec": {"template": {"metadata": {"annotations": {
                    "kubectl.kubernetes.io/restartedAt": "2027-01-15T08:00:00Z"
                }}}}
            })
        );
        assert_eq!(
            Change::Unschedulable(true).body("7"),
            json!({"metadata": {"resourceVersion": "7"}, "spec": {"unschedulable": true}})
        );
        assert_eq!(
            Change::Unschedulable(false).body("7"),
            json!({"metadata": {"resourceVersion": "7"}, "spec": {"unschedulable": false}})
        );
    }

    #[test]
    fn the_restart_stamp_is_the_clock_in_rfc3339_utc_to_the_second() {
        // provenance: derived by hand. 500_000 hours = 1_800_000_000 s = 20_833 days and 8 h.
        // 1970-01-01 + 20_833 days: 57 years to 2027-01-01 hold 57 * 365 + 14 leap days
        // (1972..=2024) = 20_819 days, leaving 14 days: 2027-01-15. 8 h: 08:00:00. The 250 ms
        // is dropped, not rounded.
        let now = UNIX_EPOCH + Duration::from_hours(500_000) + Duration::from_millis(250);
        assert_eq!(restart_stamp(now).as_deref(), Ok("2027-01-15T08:00:00Z"));
    }

    #[test]
    fn replicas_above_the_32_bit_field_are_refused_before_any_call() {
        // provenance: derived from the Deployment reference: `spec.replicas` is an int32 (rule
        // A8). i32::MAX = 2_147_483_647.
        let now = UNIX_EPOCH;
        assert_eq!(
            Change::from_action(
                Action::ScaleDeployment {
                    replicas: 2_147_483_647
                },
                now
            ),
            Ok(Change::Scale(i32::MAX))
        );
        let err = Change::from_action(
            Action::ScaleDeployment {
                replicas: 2_147_483_648,
            },
            now,
        )
        .expect_err("too large");
        assert!(err.contains("2147483648"), "{err}");
        assert!(Change::from_action(Action::DrainNode, now).is_err());
        assert!(Change::from_action(Action::DeletePod, now).is_err());
    }

    #[test]
    fn the_dry_run_is_sent_as_dry_run_all_and_the_real_call_is_not() {
        // provenance: derived from the Kubernetes API reference (common parameters: `dryRun`,
        // valid value `All`; `fieldManager`) and kube-core 4.2.1 `Request::patch`. The request
        // is built, not sent.
        let request = Request::new("/apis/apps/v1/namespaces/shop/deployments");
        let body = Change::Scale(2).body("48213");
        let dry = request
            .patch("checkout-api", &patch_params(true), &Patch::Merge(&body))
            .expect("request");
        let real = request
            .patch("checkout-api", &patch_params(false), &Patch::Merge(&body))
            .expect("request");
        let dry_uri = dry.uri().to_string();
        let real_uri = real.uri().to_string();
        assert!(dry_uri.contains("dryRun=All"), "{dry_uri}");
        assert!(dry_uri.contains("fieldManager=kubecortex"), "{dry_uri}");
        assert!(!real_uri.contains("dryRun"), "{real_uri}");
        assert!(real_uri.contains("fieldManager=kubecortex"), "{real_uri}");
        let content_type = dry.headers().get("content-type").expect("content type");
        assert_eq!(content_type, "application/merge-patch+json");
        let sent: Value = serde_json::from_slice(dry.body()).expect("json body");
        assert_eq!(sent["metadata"]["resourceVersion"], "48213");
    }

    fn deployment(replicas: i64) -> Value {
        json!({"spec": {"replicas": replicas}})
    }

    #[test]
    fn a_dry_run_summary_is_built_from_the_servers_response() {
        // provenance: derived from rule A4 and the `prepare` contract; the objects are
        // fictional minimal Deployment/Node bodies.
        let s = dry_run_summary(
            &Change::Scale(5),
            "deployment",
            "checkout-api",
            &deployment(3),
            &deployment(5),
        );
        assert_eq!(
            s.as_deref(),
            Ok("Server dry run accepted: deployment checkout-api would go from 3 to 5 replicas")
        );
        let unset = dry_run_summary(
            &Change::Scale(5),
            "deployment",
            "x",
            &json!({}),
            &deployment(5),
        );
        assert_eq!(
            unset.as_deref(),
            Ok("Server dry run accepted: deployment x would be set to 5 replicas")
        );
        let stamp = "2027-01-15T08:00:00Z";
        let after = json!({"spec": {"template": {"metadata": {"annotations": {
            "kubectl.kubernetes.io/restartedAt": stamp}}}}});
        let restart = dry_run_summary(
            &Change::Restart(stamp.to_owned()),
            "deployment",
            "x",
            &json!({}),
            &after,
        )
        .expect("summary");
        assert!(restart.contains("would be restarted"), "{restart}");
        assert!(restart.contains(stamp), "{restart}");
    }

    #[test]
    fn cordon_summaries_say_when_nothing_would_change() {
        // provenance: derived from core/v1 Node `spec.unschedulable` ("By default, node is
        // schedulable"): absent means schedulable.
        let cordoned = json!({"spec": {"unschedulable": true}});
        let open = json!({"spec": {}});
        let after_open = json!({"spec": {"unschedulable": false}});
        let c = |before: &Value, after: &Value, to: bool| {
            dry_run_summary(&Change::Unschedulable(to), "node", "node-a", before, after)
        };
        assert_eq!(
            c(&open, &cordoned, true).as_deref(),
            Ok("Server dry run accepted: node node-a would be cordoned")
        );
        assert!(
            c(&cordoned, &cordoned, true)
                .expect("s")
                .contains("already cordoned")
        );
        assert_eq!(
            c(&cordoned, &after_open, false).as_deref(),
            Ok("Server dry run accepted: node node-a would be uncordoned")
        );
        assert!(
            c(&open, &after_open, false)
                .expect("s")
                .contains("already schedulable")
        );
    }

    #[test]
    fn a_response_that_does_not_show_the_change_is_not_a_preview() {
        // provenance: derived from rule A4 (fail closed): a server that ignored the patch
        // during a dry run has not previewed it.
        let err = dry_run_summary(
            &Change::Scale(5),
            "deployment",
            "x",
            &deployment(3),
            &deployment(3),
        )
        .expect_err("no change shown");
        assert!(err.contains("does not show"), "{err}");
    }

    #[test]
    fn a_server_refusal_is_rejected_and_no_answer_is_an_error() {
        // provenance: derived from the `ClusterBackend::prepare` doc.
        let refusal = status(
            403,
            "deployments.apps \"checkout-api\" is forbidden",
            "Forbidden",
        )
        .map(|()| String::new());
        let Ok(DryRun::Rejected(e)) = dry_run_result(&target(), refusal) else {
            panic!("expected a rejection");
        };
        assert_eq!(e.kind, QueryErrorKind::Forbidden);
        let e = dry_run_result(&target(), Err(CallError::TimedOut)).expect_err("err");
        assert_eq!(e.kind, QueryErrorKind::ConnectionFailed);
    }

    #[test]
    fn outcomes_map_409_to_a_conflict_404_to_failed_and_a_timeout_to_unknown() {
        // provenance: derived from the Kubernetes API conventions (409 Conflict on a stale
        // resourceVersion, 404 Not Found) and rule A5; the Status texts are fictional.
        let t = target();
        let done = || "done".to_owned();
        let ok = patch_outcome(&t, "deployment", "checkout-api", "48213", Ok(()), done());
        assert_eq!(ok, ActionOutcome::Done { summary: done() });
        let conflict = patch_outcome(
            &t,
            "deployment",
            "checkout-api",
            "48213",
            status(409, "the object has been modified", "Conflict"),
            done(),
        );
        let ActionOutcome::Conflict {
            confirmed_version,
            message,
        } = conflict
        else {
            panic!("expected a conflict");
        };
        assert_eq!(confirmed_version, "48213");
        assert!(message.contains("nothing was changed"), "{message}");
        let gone = patch_outcome(
            &t,
            "node",
            "node-a",
            "1",
            status(404, "not found", "NotFound"),
            done(),
        );
        let ActionOutcome::Failed(e) = gone else {
            panic!("expected Failed")
        };
        assert!(e.message.starts_with("the node no longer exists"), "{e}");
        let limited = patch_outcome(
            &t,
            "node",
            "node-a",
            "1",
            status(429, "slow down", "TooManyRequests"),
            done(),
        );
        let ActionOutcome::Failed(e) = limited else {
            panic!("expected Failed")
        };
        assert_eq!(e.message, "slow down");
        let unknown = patch_outcome(&t, "node", "node-a", "1", Err(CallError::TimedOut), done());
        let ActionOutcome::Failed(e) = unknown else {
            panic!("expected Failed")
        };
        assert!(e.message.contains("may or may not"), "{e}");
    }

    #[test]
    fn done_summaries_name_the_effect() {
        // provenance: derived from the wording of the Wave 2 delete summary.
        assert_eq!(
            done_summary(&Change::Scale(0), "deployment", "x"),
            "Scale of deployment x to 0 replicas accepted by the server"
        );
        assert_eq!(
            done_summary(&Change::Unschedulable(true), "node", "n"),
            "Node n is cordoned"
        );
        assert_eq!(
            done_summary(&Change::Unschedulable(false), "node", "n"),
            "Node n is uncordoned"
        );
        assert!(
            done_summary(&Change::Restart(String::new()), "deployment", "x").contains("accepted")
        );
    }
}
