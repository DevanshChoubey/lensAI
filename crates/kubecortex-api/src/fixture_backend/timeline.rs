//! The fixture's Wave 40 reads: the Secret key lists the saved history diffs and the Secret
//! compare. Every name, size and value is fictional (rule E7); a scripted value never leaves
//! this module (rule D7).

use super::Scenario;
use crate::actions::target_of;
use kubecortex_core::compare::{SecretComparison, compare_secret_keys};
use kubecortex_core::{
    ObjectRef, QueryError, QueryErrorKind, QueryResult, SecretKey, SecretRow, Snapshot,
};
use std::collections::BTreeMap;

/// The reads of the Secrets the history diffs, one list per read; the last repeats.
pub(super) fn secret_reads(scenario: &Scenario, step: usize) -> QueryResult<Vec<SecretRow>> {
    let all = &scenario.problems.secret_snapshots;
    match all.get(step).or_else(|| all.last()) {
        Some(rows) => super::io::snapshot(rows.clone()),
        None => QueryResult::Unsupported {
            reason: "the fixture has no script for this read".to_owned(),
        },
    }
}

fn row_of<'a>(scenario: &'a Scenario, target: &ObjectRef) -> Option<&'a SecretRow> {
    let same =
        |r: &&SecretRow| Some(&r.namespace) == target.namespace.as_ref() && r.name == target.name;
    scenario
        .problems
        .secret_snapshots
        .last()
        .and_then(|rows| rows.iter().find(same))
        .or_else(|| {
            scenario.secrets.iter().find_map(|step| match step {
                super::Step::Rows(rows, _) => rows.iter().find(same),
                super::Step::Dropped
                | super::Step::Failed(..)
                | super::Step::Unsupported(_)
                | super::Step::Wait(_)
                | super::Step::Until(_)
                | super::Step::Hang => None,
            })
        })
}

/// A Secret's keys: name to size and scripted value.
type Keys = BTreeMap<String, (u64, Vec<u8>)>;

fn keys_of(scenario: &Scenario, target: &ObjectRef) -> Result<Keys, Box<QueryError>> {
    let row = row_of(scenario, target).ok_or_else(|| {
        Box::new(QueryError {
            kind: QueryErrorKind::Other,
            target: target_of(target),
            message: format!("no secret {} in the fixture", target.name),
        })
    })?;
    Ok(row
        .keys
        .iter()
        .map(|SecretKey { name, bytes }| {
            let value = scenario
                .secret_values
                .get(&(
                    target.namespace.clone().unwrap_or_default(),
                    target.name.clone(),
                    name.clone(),
                ))
                .cloned()
                .unwrap_or_else(|| {
                    format!("FICTIONAL-{}-{name}-NOT-A-REAL-SECRET", target.name).into_bytes()
                });
            (name.clone(), (*bytes, value))
        })
        .collect())
}

/// Two Secrets compared key by key, as the backend does: values meet here and only names, sizes
/// and verdicts come out.
pub(super) fn compare_secrets(
    scenario: &Scenario,
    a: &ObjectRef,
    b: &ObjectRef,
) -> QueryResult<SecretComparison> {
    match (keys_of(scenario, a), keys_of(scenario, b)) {
        (Ok(x), Ok(y)) => QueryResult::Value(Snapshot {
            value: compare_secret_keys(&x, &y),
            freshness: kubecortex_core::Freshness::Snapshot {
                at: super::fixture_epoch(),
            },
            scope: kubecortex_core::ResultScope::Complete,
        }),
        (Err(e), _) | (_, Err(e)) => QueryResult::Error(*e),
    }
}
