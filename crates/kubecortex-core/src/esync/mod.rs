//! Secret sync (Wave 11, External Secrets): the pure engine. A backend reads the cluster and
//! hands over [`EsyncRead`]; everything a screen shows (state, stale, attention, the trace, the
//! "Synced by" mark, the force-sync patch, the create template) is worked out here, so every
//! backend answers alike (rules A1, C5). Key names only: no Secret value is read, held, logged
//! or shown (rule D7).

#![expect(
    clippy::doc_markdown,
    reason = "ExternalSecret, SecretStore and the other kind names are Kubernetes words used in prose, not code"
)]

mod inputs;
mod kinds;
mod pods;
mod refresh;
mod rows;
mod status;
mod template;
mod time;
mod trace;
mod view;

#[cfg(test)]
mod tests;

pub use inputs::{EsyncInputs, EsyncRead, Listed, OwnerRef, SecretMeta};
pub use kinds::{EsoKind, EsoVersion, FORCE_SYNC_ANNOTATION, GROUP};
pub use pods::{PodSecretUses, SecretUse, UseHow, secret_uses};
pub use refresh::{ForceSync, ForceSyncRefused};
pub use rows::{
    ClusterEsRow, CreationPolicy, EsRow, KeyNames, ProviderName, StoreRef, StoreRow, TargetSecret,
    TargetSource,
};
pub use status::{NotPeriodic, Ready, RefreshState};
pub use template::{CreateTarget, DataEntry, ExternalSecretForm, FormProblem, PolicyChoice};
pub use time::{parse_go_duration, parse_rfc3339};
pub use trace::{
    Link, OTHER_USERS_PENDING, Ownership, PODS_SOURCE, PodUse, SecretExists, SecretNode, SyncedBy,
    Trace, sets_owner,
};
pub use view::{Attention, EsyncState, EsyncView, PUSH_SECRET_NOT_READ, Severity, Why};
