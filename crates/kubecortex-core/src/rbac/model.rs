//! The RBAC objects as read: bindings, roles and the subjects they name.

use crate::LabelSelector;
use std::collections::BTreeMap;

/// What a binding's subject is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubjectKind {
    /// A `ServiceAccount`; has a namespace.
    ServiceAccount,
    /// A `User`, named by the identity provider.
    User,
    /// A `Group`, named by the identity provider.
    Group,
}

impl SubjectKind {
    /// The kind as the API spells it.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::ServiceAccount => "ServiceAccount",
            Self::User => "User",
            Self::Group => "Group",
        }
    }
}

/// Who a binding grants to, or who the screen asks about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Subject {
    /// The kind.
    pub kind: SubjectKind,
    /// The name.
    pub name: String,
    /// The namespace of a `ServiceAccount`; `None` for users and groups.
    pub namespace: Option<String>,
}

impl Subject {
    /// A short label: `payments/payments-gateway` for a `ServiceAccount`, the name otherwise.
    #[must_use]
    pub fn label(&self) -> String {
        match &self.namespace {
            Some(ns) => format!("{ns}/{}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Role or `ClusterRole`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoleKind {
    /// A namespaced `Role`.
    Role,
    /// A `ClusterRole`.
    ClusterRole,
}

impl RoleKind {
    /// The kind as the API spells it.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Role => "Role",
            Self::ClusterRole => "ClusterRole",
        }
    }
}

/// A binding's `roleRef`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoleRef {
    /// Role or `ClusterRole`.
    pub kind: RoleKind,
    /// The name.
    pub name: String,
}

/// `RoleBinding` or `ClusterRoleBinding`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BindingKind {
    /// Grants inside its namespace.
    RoleBinding,
    /// Grants in every namespace.
    ClusterRoleBinding,
}

impl BindingKind {
    /// The kind as the API spells it.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::RoleBinding => "RoleBinding",
            Self::ClusterRoleBinding => "ClusterRoleBinding",
        }
    }
}

/// One binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RbacBinding {
    /// `RoleBinding` or `ClusterRoleBinding`.
    pub kind: BindingKind,
    /// Its name.
    pub name: String,
    /// Its namespace; `None` for a `ClusterRoleBinding`.
    pub namespace: Option<String>,
    /// The role it names.
    pub role: RoleRef,
    /// Who it grants to.
    pub subjects: Vec<Subject>,
}

/// One rule of a role, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolicyRule {
    /// `apiGroups`; `""` is the core group.
    pub api_groups: Vec<String>,
    /// `resources`, subresources as `pods/exec`.
    pub resources: Vec<String>,
    /// `resourceNames`; empty means every object.
    pub resource_names: Vec<String>,
    /// `verbs`.
    pub verbs: Vec<String>,
    /// `nonResourceURLs`.
    pub non_resource_urls: Vec<String>,
}

/// A Role or `ClusterRole`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleDef {
    /// Role or `ClusterRole`.
    pub kind: RoleKind,
    /// Its name.
    pub name: String,
    /// The namespace of a Role.
    pub namespace: Option<String>,
    /// Its labels (the selectors of aggregated roles match them).
    pub labels: BTreeMap<String, String>,
    /// Its rules; for an aggregated role, the ones the control plane copied in.
    pub rules: Vec<PolicyRule>,
    /// `aggregationRule.clusterRoleSelectors`; `Some` marks an aggregated `ClusterRole`.
    pub aggregation: Option<Vec<LabelSelector>>,
}

/// A `ServiceAccount` that exists.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServiceAccountRef {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
}

/// The five lists the screen reads (a closed set: a new one must fail to compile where it is
/// matched).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RbacKind {
    /// `roles`.
    Roles,
    /// `clusterroles`.
    ClusterRoles,
    /// `rolebindings`.
    RoleBindings,
    /// `clusterrolebindings`.
    ClusterRoleBindings,
    /// `serviceaccounts`.
    ServiceAccounts,
}

impl RbacKind {
    /// The resource name, as in a RBAC rule.
    #[must_use]
    pub fn resource(self) -> &'static str {
        match self {
            Self::Roles => "roles",
            Self::ClusterRoles => "clusterroles",
            Self::RoleBindings => "rolebindings",
            Self::ClusterRoleBindings => "clusterrolebindings",
            Self::ServiceAccounts => "serviceaccounts",
        }
    }
}

/// What the read of the RBAC objects returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RbacObjects {
    /// Every binding of both kinds, sorted by kind, namespace and name.
    pub bindings: Vec<RbacBinding>,
    /// Every Role and `ClusterRole`, sorted.
    pub roles: Vec<RoleDef>,
    /// The `ServiceAccounts`, sorted.
    pub service_accounts: Vec<ServiceAccountRef>,
    /// Lists that could not be read (forbidden or failed), sorted. What is computed from the
    /// others says so; it never treats an unread list as empty.
    pub unread: Vec<RbacKind>,
}

impl RbacObjects {
    /// Whether `kind` could not be listed.
    #[must_use]
    pub fn is_unread(&self, kind: RbacKind) -> bool {
        self.unread.contains(&kind)
    }

    /// The subjects the screen can ask about: every `ServiceAccount` that exists and every
    /// subject a binding names, once each, sorted.
    #[must_use]
    pub fn subjects(&self) -> Vec<Subject> {
        let mut all: std::collections::BTreeSet<Subject> = self
            .service_accounts
            .iter()
            .map(|sa| Subject {
                kind: SubjectKind::ServiceAccount,
                name: sa.name.clone(),
                namespace: Some(sa.namespace.clone()),
            })
            .collect();
        all.extend(
            self.bindings
                .iter()
                .flat_map(|b| b.subjects.iter().cloned()),
        );
        let mut out: Vec<Subject> = all.into_iter().collect();
        out.sort_by(|a, b| (a.kind, &a.namespace, &a.name).cmp(&(b.kind, &b.namespace, &b.name)));
        out
    }
}
