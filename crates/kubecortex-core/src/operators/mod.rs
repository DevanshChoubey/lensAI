//! Delivery operators (Wave 10): which operator families the cluster has, the closed status
//! values their custom resources report, and who manages an object ("managed by").
//!
//! Everything here is pure: no cluster call, no clock. `kubecortex-api` reads the cluster and passes
//! what it saw to these functions, so every backend answers alike (rules A1, A3, C5).

mod managed;
mod object;
mod presence;
mod status;

pub use managed::{ARGO_DEFAULT_INSTANCE_LABEL, ArgoTracking, FluxKind, ManagedBy, managed_by};
pub use object::{CustomObject, GatedPatchTarget, ObjectLifecycle, OwnerMark};
pub use presence::{CrdSeen, KindProbe, OperatorFamily, OperatorPresence, OperatorStatus};
pub use status::{ArgoHealth, ArgoSync, FluxReady, RolloutPhase, UnknownStatus};
