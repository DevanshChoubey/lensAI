//! The Permissions read (Wave 40, IR-16): `roles`, `clusterroles`, `rolebindings`,
//! `clusterrolebindings` and `serviceaccounts`, once. Only names, rules, role references and
//! subjects are kept; a `ServiceAccount`'s secrets and token references are not read into
//! anything (rule D7). A list that cannot be read is named, and when neither binding list can be
//! read the answer is an error (Forbidden stays Forbidden), never an empty list (rule A1).

use super::check_reads::selector_of;
use super::kube_error::CallError;
use super::references::{failure, pages};
use crate::backend::BoxFuture;
use kubecortex_core::{
    BindingKind, ContextId, PolicyRule, QueryError, QueryErrorKind, QueryResult, RbacBinding,
    RbacKind, RbacObjects, ReadScope, ResultScope, RoleDef, RoleKind, RoleRef, ServiceAccountRef,
    Subject, SubjectKind, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::ServiceAccount;
use kubecortex_kube::k8s_openapi::api::rbac::v1 as rbac;
use kubecortex_kube::kube::Api;
use std::sync::Arc;

fn rule_of(r: &rbac::PolicyRule) -> PolicyRule {
    PolicyRule {
        api_groups: r.api_groups.clone().unwrap_or_default(),
        resources: r.resources.clone().unwrap_or_default(),
        resource_names: r.resource_names.clone().unwrap_or_default(),
        verbs: r.verbs.clone(),
        non_resource_urls: r.non_resource_urls.clone().unwrap_or_default(),
    }
}

fn subject_of(s: &rbac::Subject) -> Option<Subject> {
    let kind = match s.kind.as_str() {
        "ServiceAccount" => SubjectKind::ServiceAccount,
        "User" => SubjectKind::User,
        "Group" => SubjectKind::Group,
        // RBAC validation admits these three kinds only (RBAC reference, "Referring to
        // subjects"); a binding that names anything else grants nobody we can name.
        _ => return None,
    };
    Some(Subject {
        kind,
        name: s.name.clone(),
        namespace: match kind {
            SubjectKind::ServiceAccount => s.namespace.clone(),
            SubjectKind::User | SubjectKind::Group => None,
        },
    })
}

fn role_ref_of(r: &rbac::RoleRef) -> Option<RoleRef> {
    let kind = match r.kind.as_str() {
        "Role" => RoleKind::Role,
        "ClusterRole" => RoleKind::ClusterRole,
        _ => return None,
    };
    Some(RoleRef {
        kind,
        name: r.name.clone(),
    })
}

fn subjects_of(list: Option<&[rbac::Subject]>) -> Vec<Subject> {
    list.iter()
        .copied()
        .flatten()
        .filter_map(subject_of)
        .collect()
}

pub(super) fn role_binding(b: &rbac::RoleBinding) -> Option<RbacBinding> {
    Some(RbacBinding {
        kind: BindingKind::RoleBinding,
        name: b.metadata.name.clone()?,
        namespace: Some(b.metadata.namespace.clone()?),
        role: role_ref_of(&b.role_ref)?,
        subjects: subjects_of(b.subjects.as_deref()),
    })
}

pub(super) fn cluster_role_binding(b: &rbac::ClusterRoleBinding) -> Option<RbacBinding> {
    Some(RbacBinding {
        kind: BindingKind::ClusterRoleBinding,
        name: b.metadata.name.clone()?,
        namespace: None,
        role: role_ref_of(&b.role_ref)?,
        subjects: subjects_of(b.subjects.as_deref()),
    })
}

pub(super) fn role(r: &rbac::Role) -> Option<RoleDef> {
    Some(RoleDef {
        kind: RoleKind::Role,
        name: r.metadata.name.clone()?,
        namespace: Some(r.metadata.namespace.clone()?),
        labels: r.metadata.labels.clone().unwrap_or_default(),
        rules: r.rules.iter().flatten().map(rule_of).collect(),
        aggregation: None,
    })
}

/// A `ClusterRole`. A selector operator this app does not know is an error, never a guess.
pub(super) fn cluster_role(r: &rbac::ClusterRole) -> Result<Option<RoleDef>, String> {
    let Some(name) = r.metadata.name.clone() else {
        return Ok(None);
    };
    let aggregation = match &r.aggregation_rule {
        None => None,
        Some(rule) => Some(
            rule.cluster_role_selectors
                .iter()
                .flatten()
                .map(selector_of)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|why| format!("ClusterRole {name}: {why}"))?,
        ),
    };
    Ok(Some(RoleDef {
        kind: RoleKind::ClusterRole,
        name,
        namespace: None,
        labels: r.metadata.labels.clone().unwrap_or_default(),
        rules: r.rules.iter().flatten().map(rule_of).collect(),
        aggregation,
    }))
}

type Listed<K> = Result<Vec<K>, CallError>;

fn target(context: &ContextId, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: kind.to_owned(),
        name: None,
    }
}

/// What the five reads returned, before they are put together.
struct Lists {
    roles: Listed<rbac::Role>,
    cluster_roles: Listed<rbac::ClusterRole>,
    role_bindings: Listed<rbac::RoleBinding>,
    cluster_role_bindings: Listed<rbac::ClusterRoleBinding>,
    service_accounts: Listed<ServiceAccount>,
}

/// Adds the `ClusterRoles`; the failure is the words to name, whether the list or a selector.
fn add_cluster_roles(out: &mut RbacObjects, list: Listed<rbac::ClusterRole>) -> Result<(), String> {
    let list = list.map_err(|e| failure(&e, "clusterroles", &ReadScope::All))?;
    let roles: Vec<Option<RoleDef>> = list.iter().map(cluster_role).collect::<Result<_, _>>()?;
    out.roles.extend(roles.into_iter().flatten());
    Ok(())
}

/// Puts the lists together. A failed list is `unread` and named in the scope; a `ClusterRole` list
/// with a selector this app cannot read counts as unread too.
fn assemble(context: &ContextId, lists: Lists) -> QueryResult<RbacObjects> {
    let scope = ReadScope::All;
    let (mut out, mut named) = (RbacObjects::default(), Vec::new());
    let mut first_binding_error: Option<(RbacKind, CallError)> = None;
    let mut miss = |out: &mut RbacObjects, kind: RbacKind, why: String| {
        out.unread.push(kind);
        named.push(why);
    };
    match lists.roles {
        Ok(list) => out.roles.extend(list.iter().filter_map(role)),
        Err(e) => miss(&mut out, RbacKind::Roles, failure(&e, "roles", &scope)),
    }
    if let Err(why) = add_cluster_roles(&mut out, lists.cluster_roles) {
        miss(&mut out, RbacKind::ClusterRoles, why);
    }
    match lists.role_bindings {
        Ok(list) => out.bindings.extend(list.iter().filter_map(role_binding)),
        Err(e) => {
            miss(
                &mut out,
                RbacKind::RoleBindings,
                failure(&e, "rolebindings", &scope),
            );
            first_binding_error = Some((RbacKind::RoleBindings, e));
        }
    }
    match lists.cluster_role_bindings {
        Ok(list) => out
            .bindings
            .extend(list.iter().filter_map(cluster_role_binding)),
        Err(e) => {
            miss(
                &mut out,
                RbacKind::ClusterRoleBindings,
                failure(&e, "clusterrolebindings", &scope),
            );
            first_binding_error.get_or_insert((RbacKind::ClusterRoleBindings, e));
        }
    }
    match lists.service_accounts {
        Ok(list) => out.service_accounts.extend(list.iter().filter_map(|sa| {
            Some(ServiceAccountRef {
                namespace: sa.metadata.namespace.clone()?,
                name: sa.metadata.name.clone()?,
            })
        })),
        Err(e) => miss(
            &mut out,
            RbacKind::ServiceAccounts,
            failure(&e, "serviceaccounts", &scope),
        ),
    }
    if out.is_unread(RbacKind::RoleBindings) && out.is_unread(RbacKind::ClusterRoleBindings) {
        // Nothing says who is bound to what. The failure keeps its kind: 403 is Forbidden.
        if let Some((_, error)) = first_binding_error {
            let t = target(context, "rolebindings and clusterrolebindings");
            return QueryResult::Error(error.to_query_error(&t));
        }
    }
    out.unread.sort();
    out.bindings
        .sort_by(|a, b| (a.kind, &a.namespace, &a.name).cmp(&(b.kind, &b.namespace, &b.name)));
    out.roles
        .sort_by(|a, b| (a.kind, &a.namespace, &a.name).cmp(&(b.kind, &b.namespace, &b.name)));
    out.service_accounts.sort();
    named.sort();
    let scope = if named.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing: named }
    };
    super::reads::read_scoped(out, scope)
}

/// The RBAC objects of the whole cluster.
pub(super) fn rbac_objects(
    cache: Arc<ClientCache>,
    context: ContextId,
) -> BoxFuture<QueryResult<RbacObjects>> {
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(message) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::ConnectionFailed,
                    target: target(&context, "rolebindings"),
                    message,
                });
            }
        };
        let (roles, cluster_roles, role_bindings, cluster_role_bindings, service_accounts) = futures::join!(
            pages(Api::<rbac::Role>::all(client.clone())),
            pages(Api::<rbac::ClusterRole>::all(client.clone())),
            pages(Api::<rbac::RoleBinding>::all(client.clone())),
            pages(Api::<rbac::ClusterRoleBinding>::all(client.clone())),
            pages(Api::<ServiceAccount>::all(client.clone())),
        );
        assemble(
            &context,
            Lists {
                roles,
                cluster_roles,
                role_bindings,
                cluster_role_bindings,
                service_accounts,
            },
        )
    })
}

async fn client_of(
    cache: &ClientCache,
    context: &ContextId,
    kind: &str,
) -> Result<kubecortex_kube::kube::Client, Box<QueryError>> {
    cache.get(&context.0).await.map_err(|message| {
        Box::new(QueryError {
            kind: QueryErrorKind::ConnectionFailed,
            target: target(context, kind),
            message,
        })
    })
}

fn other(context: &ContextId, kind: &str, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target(context, kind),
        message,
    }
}

/// `SelfSubjectRulesReview` for `namespace`, with its `incomplete` and `evaluationError`.
pub(super) fn rules_review(
    cache: Arc<ClientCache>,
    context: ContextId,
    namespace: String,
) -> BoxFuture<QueryResult<kubecortex_core::RulesReview>> {
    Box::pin(async move {
        let kind = "SelfSubjectRulesReview";
        let client = match client_of(&cache, &context, kind).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        match super::access_review::rules_review(client, &namespace).await {
            Ok(Ok(review)) => super::reads::read_scoped(review, ResultScope::Complete),
            Ok(Err(message)) => QueryResult::Error(other(&context, kind, message)),
            Err(e) => QueryResult::Error(e.to_query_error(&target(&context, kind))),
        }
    })
}

/// `SelfSubjectReview`: who the API server says the caller is. A server that does not serve it
/// (before Kubernetes 1.28) answers 404, which is `NotServed`, not a failure.
pub(super) fn identity(
    cache: Arc<ClientCache>,
    context: ContextId,
) -> BoxFuture<QueryResult<kubecortex_core::Identity>> {
    Box::pin(async move {
        let kind = "SelfSubjectReview";
        let client = match client_of(&cache, &context, kind).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        match super::access_review::self_identity(client).await {
            Ok(Ok(who)) => super::reads::read_scoped(who, ResultScope::Complete),
            Ok(Err(message)) => QueryResult::Error(other(&context, kind, message)),
            Err(e) if e.status_code() == Some(404) => QueryResult::Error(QueryError {
                kind: QueryErrorKind::NotServed,
                target: target(&context, kind),
                message: "the API server does not serve SelfSubjectReview (Kubernetes 1.28 or \
                          newer)"
                    .to_owned(),
            }),
            Err(e) => QueryResult::Error(e.to_query_error(&target(&context, kind))),
        }
    })
}

#[cfg(test)]
mod tests;
