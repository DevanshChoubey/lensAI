//! The generic lists from `StatefulSets` to Roles: watches, row converters and detail panels
//! (Wave 4, task P). Cells follow `KindList::columns`, every tone is decided here (rule C5), and
//! a value that cannot be shown exactly is `Cell::Unknown` with its reason (rule A1).

mod access_rows;
pub(in crate::kube_backend) mod common;
mod config_rows;
mod detail;
mod detail_sections;
#[cfg(test)]
mod detail_tests;
mod join;
mod network_rows;
mod rows;
mod storage_rows;
mod watch;

#[cfg(test)]
mod tests;
mod workload_rows;

pub(super) use detail::{failure_reason, get_kind_detail};
pub(super) use watch::watch_kind;
