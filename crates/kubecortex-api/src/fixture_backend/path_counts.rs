//! The Services list's Endpoints cell, read from the scripted Path facts when there are some
//! (Wave 38), so one Service never shows two counts: the list and the Path tab's "Ready pods" hop
//! count the same endpoints by the same rule (ready unless `ready` is false).

use crate::path::{PathInputs, Read};
use kubecortex_core::{Cell, KindList, KindRow, ResourceKind, Tone};
use std::collections::BTreeMap;

/// The scripted Path facts, by `ns/kind/name|source`.
pub(super) type PathScript = BTreeMap<String, PathInputs>;

/// `rows` of a Services list with the Endpoints cell of every Service that has scripted Path
/// facts replaced by the count those facts give. Other rows and other lists are unchanged.
pub(super) fn with_path_counts(
    kind: ResourceKind,
    script: &PathScript,
    rows: Vec<KindRow>,
) -> Vec<KindRow> {
    if kind != ResourceKind::Service {
        return rows;
    }
    let Some(column) = KindList::Services
        .columns()
        .iter()
        .position(|c| *c == "Endpoints")
    else {
        return rows;
    };
    rows.into_iter()
        .map(|mut row| {
            let key = format!(
                "{}/{}/{}|",
                row.namespace.as_deref().unwrap_or(""),
                ResourceKind::Service.as_str(),
                row.name
            );
            if let Some(Read::Value(slices)) = script.get(&key).map(|i| &i.slices) {
                let all = slices.iter().flat_map(|s| s.endpoints.iter());
                let total = u32::try_from(all.clone().count()).unwrap_or(u32::MAX);
                let ready = u32::try_from(all.filter(|e| e.ready).count()).unwrap_or(u32::MAX);
                if let Some(cell) = row.cells.get_mut(column) {
                    *cell = Cell::Count {
                        have: ready,
                        want: total,
                        tone: match (ready == total, total) {
                            (true, 0) => Tone::Idle,
                            (true, _) => Tone::Ok,
                            (false, _) => Tone::Bad,
                        },
                    };
                }
            }
            row
        })
        .collect()
}
