//! The fixture's Wave 4 reads: generic lists, secrets and the reveal, discovery, custom lists,
//! node use and the server version. Each answers from the scenario's script, or says it has none
//! (rule A1: never an empty list for "no script").

use super::io::snapshot;
use super::{FIXTURE_RESOURCE_VERSION, RevealBehavior, Scenario, Step};
use crate::actions::target_of;
use crate::reveal::{RevealCheck, RevealPermission};
use kubecortex_core::{
    ApiGroupKinds, KindDetail, KindList, NodeUsage, ObjectRef, QueryError, QueryErrorKind,
    QueryResult, SecretRow, SecretValue,
};

fn error(target: &ObjectRef, kind: QueryErrorKind, message: String) -> QueryError {
    QueryError {
        kind,
        target: target_of(target),
        message,
    }
}

fn boxed(target: &ObjectRef, kind: QueryErrorKind, message: String) -> Box<QueryError> {
    Box::new(error(target, kind, message))
}

/// The first row of a script that `pred` accepts.
fn first<T>(steps: &[Step<T>], pred: impl Fn(&T) -> bool) -> Option<&T> {
    steps.iter().find_map(|step| match step {
        Step::Rows(rows, _) => rows.iter().find(|row| pred(row)),
        Step::Dropped
        | Step::Failed(..)
        | Step::Unsupported(_)
        | Step::Wait(_)
        | Step::Until(_)
        | Step::Hang => None,
    })
}

/// A generic row's detail: its cells as facts, named by the list's columns, and the mock's
/// per-kind sections (`demo_sections`).
pub(super) fn kind_detail(scenario: &Scenario, target: &ObjectRef) -> QueryResult<KindDetail> {
    let found = scenario
        .kinds
        .get(&target.kind)
        .and_then(|steps| {
            first(steps, |row| {
                row.name == target.name && row.namespace == target.namespace
            })
        })
        .cloned();
    let Some(row) = found else {
        return QueryResult::Error(error(
            target,
            QueryErrorKind::Other,
            format!("no {} {} in the fixture", target.kind, target.name),
        ));
    };
    let columns = KindList::of_kind(target.kind).map_or(&[][..], KindList::columns);
    let facts = columns
        .iter()
        .zip(&row.cells)
        .filter(|(column, _)| **column != "Name" && **column != "Namespace")
        .map(|(column, cell)| ((*column).to_owned(), cell.clone()))
        .collect();
    let sections = super::demo_sections::sections(scenario, target, &row);
    snapshot(KindDetail {
        row,
        facts,
        sections,
    })
}

/// One secret row by name.
pub(super) fn secret(scenario: &Scenario, target: &ObjectRef) -> QueryResult<SecretRow> {
    match first(&scenario.secrets, |row| {
        Some(&row.namespace) == target.namespace.as_ref() && row.name == target.name
    }) {
        Some(row) => snapshot(row.clone()),
        None => QueryResult::Error(error(
            target,
            QueryErrorKind::Other,
            format!("no secret {} in the fixture", target.name),
        )),
    }
}

/// The metadata and permission a reveal needs. A key the secret does not have is an error.
pub(super) fn prepare_reveal(
    scenario: &Scenario,
    target: &ObjectRef,
    key: &str,
) -> Result<RevealCheck, Box<QueryError>> {
    let row = first(&scenario.secrets, |row| {
        Some(&row.namespace) == target.namespace.as_ref() && row.name == target.name
    })
    .ok_or_else(|| {
        boxed(
            target,
            QueryErrorKind::Other,
            format!("no secret {} in the fixture", target.name),
        )
    })?;
    let bytes = row
        .keys
        .iter()
        .find(|k| k.name == key)
        .map(|k| k.bytes)
        .ok_or_else(|| {
            boxed(
                target,
                QueryErrorKind::Other,
                format!("secret {} has no key {key}", target.name),
            )
        })?;
    let permission = match &scenario.reveal {
        RevealBehavior::Deny(reason) => RevealPermission::Denied {
            reason: reason.clone(),
        },
        RevealBehavior::Allow | RevealBehavior::Changed => RevealPermission::Allowed,
    };
    Ok(RevealCheck {
        resource_version: FIXTURE_RESOURCE_VERSION.to_owned(),
        bytes,
        permission,
    })
}

/// The value of a key, when the secret still has the version the plan was made against.
pub(super) fn reveal_secret_key(
    scenario: &Scenario,
    target: &ObjectRef,
    key: &str,
    resource_version: &str,
) -> Result<SecretValue, Box<QueryError>> {
    if scenario.reveal == RevealBehavior::Changed || resource_version != FIXTURE_RESOURCE_VERSION {
        return Err(boxed(
            target,
            QueryErrorKind::Conflict,
            format!(
                "secret {} changed since the plan; nothing was revealed",
                target.name
            ),
        ));
    }
    let known = first(&scenario.secrets, |row| {
        Some(&row.namespace) == target.namespace.as_ref() && row.name == target.name
    })
    .is_some_and(|row| row.keys.iter().any(|k| k.name == key));
    if !known {
        return Err(boxed(
            target,
            QueryErrorKind::Other,
            format!("secret {} has no key {key}", target.name),
        ));
    }
    let bytes = scenario
        .secret_values
        .get(&(
            target.namespace.clone().unwrap_or_default(),
            target.name.clone(),
            key.to_owned(),
        ))
        .cloned()
        .unwrap_or_else(|| format!("FICTIONAL-{key}-NOT-A-REAL-SECRET").into_bytes());
    Ok(SecretValue::new(bytes))
}

/// The discovered API groups, or `Unsupported` when the scenario has none.
pub(super) fn discover(scenario: &Scenario) -> QueryResult<Vec<ApiGroupKinds>> {
    match &scenario.discovery {
        Some(groups) => snapshot(groups.clone()),
        None => unsupported("the fixture has no discovery for this context"),
    }
}

/// Node use, or `Unsupported` with the reason a screen shows when there is no metrics server.
pub(super) fn node_metrics(scenario: &Scenario) -> QueryResult<Vec<NodeUsage>> {
    match &scenario.metrics {
        Some(usage) => snapshot(usage.clone()),
        None => unsupported("no metrics server"),
    }
}

/// The server version, or `Unsupported` when the scenario has none.
pub(super) fn server_version(scenario: &Scenario) -> QueryResult<String> {
    match &scenario.version {
        Some(version) => snapshot(version.clone()),
        None => unsupported("the fixture has no version for this context"),
    }
}

fn unsupported<T>(reason: &str) -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: reason.to_owned(),
    }
}

/// The rows of `namespace`, or all of them without one.
pub(super) fn rows_of(
    rows: Vec<kubecortex_core::KindRow>,
    namespace: Option<&String>,
) -> Vec<kubecortex_core::KindRow> {
    rows.into_iter()
        .filter(|r| in_namespace(namespace, r.namespace.as_ref()))
        .collect()
}

/// A row's namespace matches the scope (`None` keeps every row).
fn in_namespace(namespace: Option<&String>, row: Option<&String>) -> bool {
    namespace.is_none() || namespace == row
}
