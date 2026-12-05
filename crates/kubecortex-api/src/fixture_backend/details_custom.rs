//! Wave 25: an object of a custom kind in full, for every one the scenario's screens list, and
//! what Helm stores of a fixture release. Both go through the builders the cluster backend uses.

use super::details::{time, uid, word};
use super::wave6::StoredRelease;
use super::{Scenario, Step};
use crate::kube_backend::details::{custom, release};
use kubecortex_core::{
    Cell, CondState, CustomRef, Known, ObjectDetails, QueryError, QueryErrorKind, QueryResult,
    ToolRead,
};
use serde_json::{Value, json};
use std::time::SystemTime;

/// The rows of a script's last answer.
fn last<T>(steps: &[Step<T>]) -> &[T] {
    let rows = steps.iter().rev().find_map(|step| match step {
        Step::Rows(rows, _) => Some(rows.as_slice()),
        Step::Dropped
        | Step::Failed(..)
        | Step::Unsupported(_)
        | Step::Wait(_)
        | Step::Until(_)
        | Step::Hang => None,
    });
    rows.unwrap_or_default()
}

/// A condition as the API sends it.
fn condition(kind: &str, status: &Known<CondState>, reason: &str, message: &str) -> Value {
    json!({"type": kind, "status": word(status), "reason": reason, "message": message})
}

/// An object of the API group with these labels, annotations and conditions.
fn object(
    of: &CustomRef,
    created: Option<SystemTime>,
    (labels, annotations): (Value, Value),
    conditions: &Value,
) -> Value {
    json!({
        "metadata": {
            "name": of.name,
            "namespace": of.namespace,
            "uid": uid(&of.kind, &of.name),
            "resourceVersion": super::FIXTURE_RESOURCE_VERSION,
            "creationTimestamp": time(created),
            "labels": labels,
            "annotations": annotations,
        },
        "status": {"conditions": conditions},
    })
}

/// A delivery or secret-sync object: the watch's rows hold it as the API sent it.
fn delivered(scenario: &Scenario, of: &CustomRef) -> Option<Value> {
    let of_group = |(group, plural): &(String, String)| {
        *group == of.group && plural.trim_end_matches('s') == of.kind.to_lowercase()
    };
    let (_, steps) = scenario
        .delivery
        .objects
        .iter()
        .find(|(k, _)| of_group(k))?;
    let row = last(steps)
        .iter()
        .find(|o| o.name == of.name && o.namespace == of.namespace)?;
    let conditions = row.fields.get("status").and_then(|s| s.get("conditions"));
    Some(object(
        of,
        row.created,
        (json!(row.labels), json!(row.annotations)),
        conditions.unwrap_or(&Value::Null),
    ))
}

fn read<T>(tool: &ToolRead<T>) -> Option<&T> {
    match tool {
        ToolRead::Read(value) => Some(value),
        ToolRead::NotInstalled { .. }
        | ToolRead::NotReadable { .. }
        | ToolRead::UnsupportedVersion { .. } => None,
    }
}

/// A scaler: the conditions are its row's.
fn scaling(scenario: &Scenario, of: &CustomRef) -> Option<Value> {
    let inputs = scenario.scaling.inputs.as_ref()?;
    let here =
        |namespace: &str, name: &str| of.name == name && of.namespace.as_deref() == Some(namespace);
    let conditions: Vec<Value> = match of.kind.as_str() {
        "ScaledObject" => read(&inputs.keda)?
            .scaled_objects
            .iter()
            .find(|o| here(&o.namespace, &o.name))?
            .conditions
            .iter()
            .map(|c| condition(&c.kind, &c.status, &c.reason, &c.message))
            .collect(),
        "VerticalPodAutoscaler" => read(&inputs.vpas)?
            .iter()
            .find(|o| here(&o.namespace, &o.name))?
            .conditions
            .iter()
            .map(|c| condition(&c.kind, &c.status, &c.reason, &c.message))
            .collect(),
        "NodePool" => read(&inputs.karpenter)?
            .pools
            .iter()
            .find(|o| of.name == o.name)?
            .conditions
            .iter()
            .map(|c| condition(&c.kind, &c.status, &c.reason, &c.message))
            .collect(),
        _ => return None,
    };
    let labels = json!({"app.kubernetes.io/managed-by": "Helm", "team": "platform"});
    let notes = json!({"example.com/owner": "platform-team"});
    Some(object(of, None, (labels, notes), &json!(conditions)))
}

/// An instance on the Custom resources screen.
fn instance(scenario: &Scenario, of: &CustomRef) -> Option<Value> {
    let lists = scenario.custom.iter().filter(|((g, _), _)| *g == of.group);
    let row = lists
        .flat_map(|(_, steps)| last(steps))
        .flat_map(|list| &list.rows)
        .find(|r| r.name == of.name && r.namespace == of.namespace)?;
    let conditions: Vec<Value> = row
        .cells
        .iter()
        .filter_map(|cell| {
            let Cell::Status { label, .. } = cell else {
                return None;
            };
            Some(json!({"type": "Ready", "status": label}))
        })
        .collect();
    let labels = json!({"app.kubernetes.io/name": of.name});
    let notes = json!({"example.com/owner": "platform-team"});
    Some(object(of, row.created, (labels, notes), &json!(conditions)))
}

/// A custom object in full. One with no row is an error, as a deleted object is.
pub(super) fn custom_details(scenario: &Scenario, of: &CustomRef) -> QueryResult<ObjectDetails> {
    let found = delivered(scenario, of)
        .or_else(|| scaling(scenario, of))
        .or_else(|| instance(scenario, of));
    match found {
        Some(object) => super::io::snapshot(custom::build(of, &object)),
        None => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: custom::target(of),
            message: format!("no {} {} in the fixture", of.kind, of.name),
        }),
    }
}

/// What Helm stores of a fixture release's newest revision.
pub(super) fn release_details(stored: &StoredRelease) -> ObjectDetails {
    let Some(newest) = stored.revisions.first() else {
        return ObjectDetails::default();
    };
    let first = stored.revisions.last().and_then(|r| r.updated);
    let info = json!({
        "first_deployed": time(first),
        "last_deployed": time(newest.updated),
        "description": newest.description,
    });
    let chart = json!({
        "apiVersion": "v2",
        "name": newest.chart,
        "version": newest.chart_version,
        "appVersion": newest.app_version,
        "description": format!("Runs {} in a cluster.", newest.chart),
        "type": "application",
        "home": format!("https://charts.example.com/{}", newest.chart),
        "sources": [format!("https://git.example.com/platform/{}", newest.chart)],
        "maintainers": [{"name": "Platform team"}],
        "annotations": {"example.com/channel": "stable"},
    });
    let labels = json!({
        "name": stored.name,
        "owner": "helm",
        "status": word(&newest.status),
        "version": newest.revision.to_string(),
    });
    let secret = kubecortex_core::release_secret_name(&stored.name, newest.revision);
    release::build(&info, &chart, &labels, &secret)
}
