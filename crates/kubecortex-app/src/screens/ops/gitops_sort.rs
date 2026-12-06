//! Wave 30: which `GitOps` list headers sort (`W29_SORT` in `design/mock/index.html`: Name,
//! Project and Activity; urgency is the default and comes back through "Most urgent first").
//! The orders themselves are the engine's (`kubecortex_core::sort_items`).

use kubecortex_core::GitOpsSort;

/// The header that carries the arrow for `sort`; none for the default order.
pub(super) fn arrow(sort: GitOpsSort) -> Option<&'static str> {
    match sort {
        GitOpsSort::Urgency => None,
        GitOpsSort::Name => Some("Name"),
        GitOpsSort::Project => Some("Project"),
        GitOpsSort::Activity => Some("Activity"),
    }
}

/// The order a click on the header titled `title` asks for; `None` for a header that does not
/// sort (Sync, Health, Source: the mock sorts none of them).
pub(super) fn of_header(title: Option<&str>) -> Option<GitOpsSort> {
    match title? {
        "Name" => Some(GitOpsSort::Name),
        "Project" => Some(GitOpsSort::Project),
        "Activity" => Some(GitOpsSort::Activity),
        _ => None,
    }
}
