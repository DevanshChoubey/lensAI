//! Pieces shared by the converters of the generic lists (rules A1, A7, A8, C5): the object
//! identity, exact counts and times, label selectors and the ready tone.

use crate::kube_backend::convert::{RowError, system_time};
use crate::kube_backend::raw_watch::{Converted, Key};
use kubecortex_core::{Cell, KindRow, ResourceKind, Tone};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{
    LabelSelector, ObjectMeta, Time,
};
use std::time::SystemTime;

/// What every row needs from `metadata`.
pub(super) struct Meta {
    pub(super) name: String,
    pub(super) namespace: Option<String>,
    pub(super) created: Option<SystemTime>,
}

/// A time that must be representable exactly, or the reason it is not.
pub(in crate::kube_backend) fn time_of(
    value: Option<&Time>,
    what: &str,
) -> Result<Option<SystemTime>, String> {
    match value {
        None => Ok(None),
        Some(Time(ts)) => system_time(*ts)
            .map(Some)
            .ok_or_else(|| format!("{what} {ts} is not a usable time")),
    }
}

fn meta_of(kind: ResourceKind, meta: &ObjectMeta) -> Result<Meta, String> {
    let name = meta.name.clone().ok_or("it has no name")?;
    let namespace = if kind.is_namespaced() {
        Some(meta.namespace.clone().ok_or("it has no namespace")?)
    } else {
        None
    };
    let created = time_of(meta.creation_timestamp.as_ref(), "creation time")?;
    Ok(Meta {
        name,
        namespace,
        created,
    })
}

/// A watched object's key and row: `build` makes the cells after the identity checks. An
/// object that cannot be converted exactly carries its error (the whole list then fails, see
/// `raw_watch`). `columns` is the list's column count: a builder that returns another number of
/// cells is a bug that must not reach the screen as a shifted row.
pub(super) fn converted(
    kind: ResourceKind,
    columns: usize,
    meta: &ObjectMeta,
    build: impl FnOnce(&Meta) -> Result<Vec<Cell>, String>,
) -> Converted<KindRow> {
    let name = meta.name.clone().unwrap_or_default();
    let namespace = meta.namespace.clone().unwrap_or_default();
    let (key, shown): (Key, String) = if kind.is_namespaced() {
        (
            (namespace.clone(), name.clone()),
            format!("{namespace}/{name}"),
        )
    } else {
        ((String::new(), name.clone()), name)
    };
    let row = meta_of(kind, meta)
        .and_then(|m| {
            let cells = build(&m)?;
            if cells.len() != columns {
                return Err(format!(
                    "its row has {} cells for {columns} columns",
                    cells.len()
                ));
            }
            Ok(KindRow {
                kind: Some(kind),
                name: m.name,
                namespace: m.namespace,
                created: m.created,
                cells,
            })
        })
        .map_err(|problem| RowError {
            kind: kind.as_str(),
            name: shown,
            problem,
        });
    (key, row)
}

/// A plain text cell.
pub(super) fn text(value: impl Into<String>) -> Cell {
    Cell::Text(value.into())
}

/// Text, or `None` for an empty or absent value (the mock draws "none").
pub(super) fn text_or_none(value: Option<&str>) -> Cell {
    match value {
        Some(v) if !v.is_empty() => Cell::Text(v.to_owned()),
        Some(_) | None => Cell::None,
    }
}

/// A cell with no value and the reason (rule A1).
pub(super) fn unknown(reason: impl Into<String>) -> Cell {
    Cell::Unknown {
        reason: reason.into(),
    }
}

/// The Name cell.
pub(super) fn name_cell(m: &Meta) -> Cell {
    Cell::Text(m.name.clone())
}

/// The Namespace cell: the namespace, or none for a cluster-scoped object.
pub(super) fn namespace_cell(m: &Meta) -> Cell {
    text_or_none(m.namespace.as_deref())
}

/// The Age cell: the creation time, which the UI shows as an age.
pub(super) fn age_cell(m: &Meta) -> Cell {
    m.created
        .map_or_else(|| unknown("the server sent no creation time"), Cell::Time)
}

/// A count from the API that must not be negative. An absent count is `absent` (the API omits
/// a zero count, so for status counts that is 0; the caller decides).
pub(super) fn non_negative(value: Option<i32>, absent: u32, what: &str) -> Result<u32, String> {
    match value {
        None => Ok(absent),
        Some(n) => u32::try_from(n).map_err(|_| format!("{what} {n} is negative")),
    }
}

/// The tone of `have` ready out of `want`: all ready is ok, any shortfall is bad (as the mock
/// paints it, and as the Deployments list does), and nothing wanted is idle.
pub(super) fn ready_tone(have: u32, want: u32) -> Tone {
    if have == want {
        if want == 0 { Tone::Idle } else { Tone::Ok }
    } else {
        Tone::Bad
    }
}

/// The tone of `done` completions out of `want` for a job: all done is ok, none wanted is idle,
/// and anything short is a warning, because an unfinished job is usually still running, unless
/// the job has failed, which is bad.
pub(super) fn progress_tone(done: u32, want: u32, failed: bool) -> Tone {
    if done == want {
        if want == 0 { Tone::Idle } else { Tone::Ok }
    } else if failed {
        Tone::Bad
    } else {
        Tone::Warn
    }
}

/// `done` of `want` completions as a count cell with its tone; `failed` when the job has failed.
pub(super) fn progress_cell(done: u32, want: u32, failed: bool) -> Cell {
    Cell::Count {
        have: done,
        want,
        tone: progress_tone(done, want, failed),
    }
}

/// `have` of `want` as a count cell with its tone.
pub(super) fn count_cell(have: u32, want: u32) -> Cell {
    Cell::Count {
        have,
        want,
        tone: ready_tone(have, want),
    }
}

/// A status word with its tone.
pub(super) fn status_cell(tone: Tone, label: impl Into<String>) -> Cell {
    Cell::Status {
        tone,
        label: label.into(),
    }
}

/// The terms of a label selector in `kubectl` syntax, sorted: `k=v` for match labels, then
/// `k in (a,b)`, `k notin (a,b)`, `k` and `!k` for expressions. An operator the API does not
/// define is an error rather than a guessed term.
pub(in crate::kube_backend) fn selector_terms(
    selector: &LabelSelector,
) -> Result<Vec<String>, String> {
    let mut terms: Vec<String> = selector
        .match_labels
        .iter()
        .flatten()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    for expression in selector.match_expressions.iter().flatten() {
        let key = &expression.key;
        let values = expression
            .values
            .iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        terms.push(match expression.operator.as_str() {
            "In" => format!("{key} in ({})", values.join(",")),
            "NotIn" => format!("{key} notin ({})", values.join(",")),
            "Exists" => key.clone(),
            "DoesNotExist" => format!("!{key}"),
            other => return Err(format!("label selector operator {other:?} is unknown")),
        });
    }
    Ok(terms)
}
