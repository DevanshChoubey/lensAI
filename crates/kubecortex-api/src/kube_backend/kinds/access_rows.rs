//! Rows for Service accounts and Roles (role bindings and cluster role bindings).

use super::common::{Meta, age_cell, name_cell, namespace_cell, text, unknown};
use kubecortex_core::Cell;
use kubecortex_kube::k8s_openapi::api::core::v1::ServiceAccount;
use kubecortex_kube::k8s_openapi::api::rbac::v1::{
    ClusterRoleBinding, RoleBinding, RoleRef, Subject,
};

/// What a binding says that a service account's "Bound roles" count needs: the role it grants
/// and the service accounts it grants it to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BindingFacts {
    /// `Role/name` or `ClusterRole/name`.
    pub(super) role: String,
    /// `(namespace, name)` of each `ServiceAccount` subject.
    pub(super) service_accounts: Vec<(String, String)>,
}

fn role_text(role: &RoleRef) -> String {
    format!("{}/{}", role.kind, role.name)
}

fn service_accounts(subjects: Option<&Vec<Subject>>) -> Vec<(String, String)> {
    subjects
        .into_iter()
        .flatten()
        .filter(|s| s.kind == "ServiceAccount")
        // A service account subject must name its namespace (RBAC v1 reference, `Subject`).
        .filter_map(|s| Some((s.namespace.clone()?, s.name.clone())))
        .collect()
}

/// The facts of a role binding.
pub(super) fn role_binding_facts(binding: &RoleBinding) -> BindingFacts {
    BindingFacts {
        role: role_text(&binding.role_ref),
        service_accounts: service_accounts(binding.subjects.as_ref()),
    }
}

/// The facts of a cluster role binding.
pub(super) fn cluster_role_binding_facts(binding: &ClusterRoleBinding) -> BindingFacts {
    BindingFacts {
        role: role_text(&binding.role_ref),
        service_accounts: service_accounts(binding.subjects.as_ref()),
    }
}

/// The distinct roles (role or cluster role) that the bindings grant to the service account.
/// Only direct service account subjects count: a group such as `system:serviceaccounts` is not
/// expanded.
pub(super) fn bound_roles(namespace: &str, name: &str, bindings: &[BindingFacts]) -> u64 {
    let mut roles: Vec<&str> = bindings
        .iter()
        .filter(|b| {
            b.service_accounts
                .iter()
                .any(|(ns, n)| ns == namespace && n == name)
        })
        .map(|b| b.role.as_str())
        .collect();
    roles.sort_unstable();
    roles.dedup();
    u64::try_from(roles.len()).unwrap_or(u64::MAX)
}

/// Service accounts: Name, Namespace, Bound roles, Age. `bound` is the count from the bindings,
/// or the reason it could not be worked out.
pub(super) fn service_account_cells(_sa: &ServiceAccount, m: &Meta, bound: Cell) -> Vec<Cell> {
    vec![name_cell(m), namespace_cell(m), bound, age_cell(m)]
}

/// One subject as the mock writes it: `group payments-oncall`, `sa kube-system/deploy-bot`,
/// `user dana`; any other kind keeps its kind word.
pub(super) fn subject_text(subject: &Subject) -> Result<String, String> {
    Ok(match subject.kind.as_str() {
        "User" => format!("user {}", subject.name),
        "Group" => format!("group {}", subject.name),
        "ServiceAccount" => {
            let ns = subject.namespace.as_deref().ok_or_else(|| {
                format!("service account subject {} has no namespace", subject.name)
            })?;
            format!("sa {ns}/{}", subject.name)
        }
        other => format!("{} {}", other.to_ascii_lowercase(), subject.name),
    })
}

fn subjects_cell(subjects: Option<&Vec<Subject>>) -> Result<Cell, String> {
    let Some(list) = subjects.filter(|l| !l.is_empty()) else {
        return Ok(Cell::None);
    };
    let texts = list
        .iter()
        .map(subject_text)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(text(texts.join(", ")))
}

/// Roles: Name, Kind, Namespace, Role, Subjects, for a role binding.
pub(super) fn role_binding_cells(binding: &RoleBinding, m: &Meta) -> Result<Vec<Cell>, String> {
    Ok(vec![
        name_cell(m),
        text("RoleBinding"),
        namespace_cell(m),
        text(binding.role_ref.name.clone()),
        subjects_cell(binding.subjects.as_ref())?,
    ])
}

/// Roles: Name, Kind, Namespace, Role, Subjects, for a cluster role binding.
pub(super) fn cluster_role_binding_cells(
    binding: &ClusterRoleBinding,
    m: &Meta,
) -> Result<Vec<Cell>, String> {
    Ok(vec![
        name_cell(m),
        text("ClusterRoleBinding"),
        Cell::None,
        text(binding.role_ref.name.clone()),
        subjects_cell(binding.subjects.as_ref())?,
    ])
}

/// The "Bound roles" cell when the bindings could not be listed.
pub(super) fn bound_roles_unknown(why: &str) -> Cell {
    unknown(format!("bound roles need the role bindings: {why}"))
}
