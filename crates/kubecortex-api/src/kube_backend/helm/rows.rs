//! Release documents as the rows and history entries the screens show (rules A1, A7).

use super::decode::{Unreadable, decode_checked};
use super::stored::{StoredDoc, Summary};
use crate::kube_backend::convert::parse_time;
use kubecortex_core::{ReleaseRow, ReleaseStatus, RevisionEntry, UnreadableRelease};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// One revision Secret as read from the API: its place and its stored bytes.
pub(super) struct RawRevision {
    pub(super) namespace: String,
    pub(super) name: String,
    pub(super) revision: i64,
    /// The `release` key's bytes.
    pub(super) data: Option<Vec<u8>>,
    /// The Secret's labels, when a pane shows them.
    pub(super) labels: BTreeMap<String, String>,
}

/// The fields every row and history entry carries.
pub(super) struct Facts {
    pub(super) status: ReleaseStatus,
    pub(super) chart: Option<String>,
    pub(super) chart_version: Option<String>,
    pub(super) app_version: Option<String>,
    pub(super) updated: Option<SystemTime>,
    pub(super) description: Option<String>,
}

pub(super) fn facts<M, N>(doc: &StoredDoc<M, N>) -> Option<Facts> {
    Some(Facts {
        status: doc.status()?,
        chart: doc.chart_name(),
        chart_version: doc.chart_version(),
        app_version: doc.app_version(),
        updated: doc.last_deployed().and_then(parse_time),
        description: doc.description(),
    })
}

/// Decodes the summary of a raw revision. The namespace in the document, when present, must be
/// the Secret's.
pub(super) fn summary(raw: &RawRevision) -> Result<Summary, Unreadable> {
    let data = raw.data.as_deref().ok_or(Unreadable::NoRelease)?;
    let doc: Summary = decode_checked(data, &raw.name, raw.revision)?;
    match doc.namespace.as_deref() {
        Some(ns) if ns != raw.namespace => Err(Unreadable::Mismatch),
        Some(_) | None => Ok(doc),
    }
}

/// The row of the newest of `revisions` (the highest number, whatever the order given). When
/// that one cannot be read the answer is its failure, never an older revision's row (rule A5).
/// `None` when there are no revisions. The number is the newest revision's, for the message.
pub(super) fn newest_row(
    revisions: &[RawRevision],
) -> Option<(i64, Result<ReleaseRow, Unreadable>)> {
    let newest = revisions.iter().max_by_key(|r| r.revision)?;
    let row = summary(newest).and_then(|doc| row_of(newest, &doc).ok_or(Unreadable::NoStatus));
    Some((newest.revision, row))
}

pub(super) fn row_of(raw: &RawRevision, doc: &Summary) -> Option<ReleaseRow> {
    let f = facts(doc)?;
    Some(ReleaseRow {
        name: raw.name.clone(),
        namespace: raw.namespace.clone(),
        revision: raw.revision,
        status: f.status,
        chart: f.chart,
        chart_version: f.chart_version,
        app_version: f.app_version,
        updated: f.updated,
        // Helm's storage has no pod status: the list fills this in after the read (`pods::fill`),
        // and a row from any other read stays unknown.
        pods_failing: None,
    })
}

pub(super) fn entry_of(raw: &RawRevision) -> RevisionEntry {
    let unreadable = RevisionEntry {
        revision: raw.revision,
        readable: false,
        status: None,
        chart_version: None,
        updated: None,
        description: None,
    };
    let Ok(doc) = summary(raw) else {
        return unreadable;
    };
    match facts(&doc) {
        Some(f) => RevisionEntry {
            revision: raw.revision,
            readable: true,
            status: Some(f.status),
            chart_version: f.chart_version,
            updated: f.updated,
            description: f.description,
        },
        None => unreadable,
    }
}

pub(super) fn unreadable_of(raw: &RawRevision, why: Unreadable) -> UnreadableRelease {
    UnreadableRelease {
        namespace: raw.namespace.clone(),
        name: raw.name.clone(),
        revision: Some(raw.revision),
        reason: why.reason().to_owned(),
    }
}
