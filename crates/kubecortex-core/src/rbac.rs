//! Permissions (Wave 40, area 2): who has access, computed from the RBAC objects the user may
//! list, and what the API server says about the signed-in user (`SelfSubjectRulesReview`,
//! `SelfSubjectReview`). Pure data and rules; the reads are in `kubecortex-api`, the drawing in
//! the app.
//!
//! Provenance of the rules (read 2026-12-12):
//! - RBAC reference, <https://kubernetes.io/docs/reference/access-authn-authz/rbac/>: permissions
//!   are purely additive; a `RoleBinding` grants inside its namespace even when it names a
//!   `ClusterRole`, a `ClusterRoleBinding` grants cluster-wide; `*` stands for every resource, API
//!   group or verb; an aggregated `ClusterRole`'s `rules` are filled by the control plane from the
//!   `ClusterRoles` its `clusterRoleSelectors` match; `escalate` is on `roles` or `clusterroles` of
//!   `rbac.authorization.k8s.io`; `resourceNames` limit a rule to the named objects.
//! - RBAC good practices, <https://kubernetes.io/docs/concepts/security/rbac-good-practices/>:
//!   `list` and `watch` on Secrets reveal their contents; `get` on `nodes/proxy` reaches the
//!   kubelet API; wildcards also cover resource types created later.
//! - User impersonation, <https://kubernetes.io/docs/reference/access-authn-authz/user-impersonation/>:
//!   `impersonate` on `users`, `groups` and `serviceaccounts` of the core group.

mod effective;
mod flags;
mod model;
mod review;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_flags;

pub use effective::{
    AggregatedFrom, Effective, GrantScope, MergedRule, Unresolved, UnresolvedWhy, UrlRule,
    aggregated_from, effective, find_role, merge_review, role_rules,
};
pub use flags::{Flag, FlagKind, FlagScope, flags};
pub use model::{
    BindingKind, PolicyRule, RbacBinding, RbacKind, RbacObjects, RoleDef, RoleKind, RoleRef,
    ServiceAccountRef, Subject, SubjectKind,
};
pub use review::{Identity, NonResourceRule, ResourceRule, RulesReview};
