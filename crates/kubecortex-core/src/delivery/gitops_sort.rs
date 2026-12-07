//! Wave 30: the `GitOps` list's column sorts (`W29_SORT` in `design/mock/index.html`): most
//! urgent first by default, or by name, project or latest activity from a header click. Each
//! order is total and stable (rule A7): ties fall back to name, kind and namespace.

use super::gitops::{GitOpsItem, sort_by_name, sort_by_urgency};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// How the list is ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitOpsSort {
    /// Most urgent first (the default).
    #[default]
    Urgency,
    /// By name.
    Name,
    /// By Argo CD project; objects with no project (Flux) last.
    Project,
    /// Latest activity first; objects whose status records no time last.
    Activity,
}

impl GitOpsSort {
    /// The words the toolbar says for the order.
    pub fn words(self) -> &'static str {
        match self {
            Self::Urgency => "Most urgent first",
            Self::Name => "Sorted by name",
            Self::Project => "Sorted by project",
            Self::Activity => "Sorted by latest activity",
        }
    }
}

fn tie(a: &GitOpsItem, b: &GitOpsItem) -> Ordering {
    a.name
        .cmp(&b.name)
        .then_with(|| a.kind.cmp(&b.kind))
        .then_with(|| a.namespace.cmp(&b.namespace))
}

/// Sorts `items` by `sort`.
pub fn sort_items(items: &mut [GitOpsItem], sort: GitOpsSort) {
    match sort {
        GitOpsSort::Urgency => sort_by_urgency(items),
        GitOpsSort::Name => sort_by_name(items),
        GitOpsSort::Project => items.sort_by(|a, b| {
            match (&a.project, &b.project) {
                (Some(x), Some(y)) => x.cmp(y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
            .then_with(|| tie(a, b))
        }),
        GitOpsSort::Activity => items.sort_by(|a, b| {
            match (a.activity.at, b.activity.at) {
                (Some(x), Some(y)) => y.cmp(&x),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
            .then_with(|| tie(a, b))
        }),
    }
}
