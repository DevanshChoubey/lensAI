//! Reducing the release Secrets of a scope to one row per release (rules A1, A7).
//!
//! Only the highest revision of each (namespace, name) is kept while the pages arrive, so memory
//! is one Secret per release, not one per revision. The newest is the maximum over every revision
//! Secret, readable or not: an unreadable newest revision is reported as unreadable, never
//! replaced by an older readable one (that would show an old revision as current, rule A5).

use super::decode::{Unreadable, parse_secret_name};
use super::pods::{Named, workloads_of};
use super::rows::{RawRevision, row_of, summary, unreadable_of};
use super::values::manifest_of;
use kubecortex_core::{ReleaseList, UnreadableRelease, zero_in_place};
use std::collections::BTreeMap;

/// The Secrets seen so far.
#[derive(Default)]
pub(super) struct Gathered {
    newest: BTreeMap<(String, String), RawRevision>,
    bad_names: Vec<UnreadableRelease>,
}

impl Gathered {
    /// Takes one `helm.sh/release.v1` Secret.
    pub(super) fn add(&mut self, namespace: &str, secret_name: &str, data: Option<Vec<u8>>) {
        let Some((name, revision)) = parse_secret_name(secret_name) else {
            self.bad_names.push(UnreadableRelease {
                namespace: namespace.to_owned(),
                name: secret_name.to_owned(),
                revision: None,
                reason: Unreadable::BadName.reason().to_owned(),
            });
            return;
        };
        let raw = RawRevision {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            revision,
            data,
            labels: BTreeMap::new(),
        };
        self.keep_newest(raw);
    }

    fn keep_newest(&mut self, raw: RawRevision) {
        let key = (raw.namespace.clone(), raw.name.clone());
        match self.newest.get_mut(&key) {
            Some(held) if held.revision >= raw.revision => wipe(raw),
            Some(held) => wipe(std::mem::replace(held, raw)),
            None => {
                self.newest.insert(key, raw);
            }
        }
    }

    /// Adds everything `other` holds.
    pub(super) fn merge(&mut self, other: Gathered) {
        for raw in other.newest.into_values() {
            self.keep_newest(raw);
        }
        self.bad_names.extend(other.bad_names);
    }

    /// Decodes the newest revision of each release. A revision that does not decode is listed
    /// from its Secret name, not dropped.
    #[cfg(test)]
    pub(super) fn into_list(self) -> ReleaseList {
        self.into_list_named().0
    }

    /// [`Self::into_list`], and the workloads each readable release's newest manifest names
    /// (for the "pods failing" join, which needs the cluster and so happens after this).
    pub(super) fn into_list_named(self) -> (ReleaseList, Named) {
        let mut rows = Vec::new();
        let mut named = Named::new();
        let mut unreadable = self.bad_names;
        for raw in self.newest.into_values() {
            match summary(&raw) {
                Ok(doc) => match row_of(&raw, &doc) {
                    Some(row) => {
                        named.insert(
                            (row.namespace.clone(), row.name.clone()),
                            manifest_of(&raw)
                                .ok()
                                .and_then(|text| workloads_of(&text, &row.namespace)),
                        );
                        rows.push(row);
                    }
                    None => unreadable.push(unreadable_of(&raw, Unreadable::NoStatus)),
                },
                Err(why) => unreadable.push(unreadable_of(&raw, why)),
            }
            wipe(raw);
        }
        unreadable.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        (ReleaseList { rows, unreadable }, named)
    }
}

/// Overwrites a stored release before its memory is released.
pub(super) fn wipe(mut raw: RawRevision) {
    if let Some(data) = raw.data.as_mut() {
        zero_in_place(data);
    }
}
