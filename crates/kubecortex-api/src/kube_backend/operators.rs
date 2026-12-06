//! Operator presence (Wave 10): for each family, is its probe CRD there, which versions does it
//! serve, and may the user list its instances (rule A1). Three `get`s and up to three access
//! reviews per call, no CRD list, so a user who may not list CRDs still gets answers.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::access_review::{Verdict, review};
use super::classify::query_error;
use super::kube_error::{CallError, call};
use super::reads::read_value;
use crate::backend::BoxFuture;
use kubecortex_core::{
    Access, ContextId, CrdSeen, OperatorFamily, OperatorPresence, OperatorStatus, QueryResult,
    Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use kubecortex_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use kubecortex_kube::kube::{Api, Client};
use std::sync::Arc;

/// The versions a CRD serves (`served: true`), in the CRD's order.
pub(super) fn served_versions(crd: &CustomResourceDefinition) -> Vec<String> {
    crd.spec
        .versions
        .iter()
        .filter(|v| v.served)
        .map(|v| v.name.clone())
        .collect()
}

fn target_for(context: &ContextId, family: OperatorFamily) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: "CustomResourceDefinition".to_owned(),
        name: Some(family.crd_name().to_owned()),
    }
}

/// One family's presence. `Err` is a failure that is not an answer about presence (the server
/// could not be reached, an access check failed): it is reported as an error, never as a state.
pub(super) async fn probe(
    client: Client,
    context: &ContextId,
    family: OperatorFamily,
) -> Result<OperatorPresence, kubecortex_core::QueryError> {
    let shown = target_for(context, family);
    let crds: Api<CustomResourceDefinition> = Api::all(client.clone());
    let seen = match call(crds.get_opt(family.crd_name())).await {
        Ok(None) => CrdSeen::Absent,
        Ok(Some(crd)) => {
            let served = served_versions(&crd);
            let attributes = ResourceAttributes {
                verb: Some("list".to_owned()),
                group: Some(family.group().to_owned()),
                resource: Some(family.plural().to_owned()),
                ..Default::default()
            };
            match review(client, attributes).await {
                Ok(Ok(Verdict::Allowed)) => CrdSeen::Present {
                    served,
                    access: Access::Listable,
                },
                Ok(Ok(Verdict::Denied { .. })) => CrdSeen::Present {
                    served,
                    access: Access::Forbidden,
                },
                Ok(Err(problem)) => CrdSeen::Unreadable { reason: problem },
                Err(failure) => return Err(failure.to_query_error(&shown)),
            }
        }
        Err(error) => return unreadable_or_error(&error, &shown),
    };
    Ok(OperatorPresence::judge(family, seen))
}

/// A 403 on the CRD lookup means presence cannot be told (`NotReadable`); any other failure is
/// an error.
pub(super) fn unreadable_or_error(
    error: &CallError,
    shown: &Target,
) -> Result<OperatorPresence, kubecortex_core::QueryError> {
    if error.status_code() == Some(403) {
        Ok(OperatorPresence::NotReadable {
            reason: format!(
                "the user may not read the CustomResourceDefinition {}, so it cannot be told \
                 whether the operator is installed",
                shown.name.as_deref().unwrap_or("")
            ),
        })
    } else {
        Err(error.to_query_error(shown))
    }
}

/// The presence of every family on `context`, in `OperatorFamily::ALL` order.
pub(super) fn operator_presence(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<OperatorStatus>>> {
    let context = context.clone();
    Box::pin(async move {
        let first = Target {
            context: context.clone(),
            namespace: None,
            kind: "CustomResourceDefinition".to_owned(),
            name: None,
        };
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&first, &message)),
        };
        let mut out = Vec::new();
        for family in OperatorFamily::ALL {
            match probe(client.clone(), &context, family).await {
                Ok(presence) => out.push(OperatorStatus { family, presence }),
                Err(error) => return QueryResult::Error(error),
            }
        }
        read_value(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::{
        CustomResourceDefinitionNames, CustomResourceDefinitionSpec,
        CustomResourceDefinitionVersion,
    };
    use kubecortex_kube::kube;
    use kubecortex_kube::kube::core::Status;

    fn version(name: &str, served: bool) -> CustomResourceDefinitionVersion {
        CustomResourceDefinitionVersion {
            name: name.to_owned(),
            served,
            storage: false,
            ..Default::default()
        }
    }

    #[test]
    fn only_served_versions_count() {
        // derived: CustomResourceDefinitionVersion.served is "whether this version should be
        // served via the REST APIs" (Kubernetes API reference, apiextensions.k8s.io/v1, read
        // 2026-11-30); a version with served=false cannot be listed.
        let crd = CustomResourceDefinition {
            spec: CustomResourceDefinitionSpec {
                group: "argoproj.io".into(),
                names: CustomResourceDefinitionNames::default(),
                scope: "Namespaced".into(),
                versions: vec![version("v1alpha1", true), version("v1beta1", false)],
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(served_versions(&crd), vec!["v1alpha1".to_owned()]);
    }

    fn api_error(code: u16) -> CallError {
        CallError::Kube(kube::Error::Api(Box::new(
            Status::failure("no", "Forbidden").with_code(code),
        )))
    }

    #[test]
    fn a_403_on_the_crd_lookup_is_not_readable_and_other_failures_are_errors() {
        // derived: wave-10.md "Done when" (NotReadable) and rule A1 ("connection failed" is
        // distinct from every presence state): 403 is RBAC, a 500 is not an answer about presence.
        let shown = target_for(&ContextId("staging-eu".into()), OperatorFamily::Flux);
        let got = unreadable_or_error(&api_error(403), &shown).unwrap();
        assert!(matches!(got, OperatorPresence::NotReadable { .. }));
        assert!(unreadable_or_error(&api_error(500), &shown).is_err());
        assert!(unreadable_or_error(&CallError::TimedOut, &shown).is_err());
    }
}
