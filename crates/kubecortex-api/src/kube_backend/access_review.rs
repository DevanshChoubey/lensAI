//! `SelfSubjectAccessReview`: asking the server whether the signed-in user may do something,
//! for the secret reveal (`get secrets`) and for custom resource access (`list`).

use super::kube_error::{CallError, call};
use kubecortex_core::{Identity, NonResourceRule, ResourceRule, RulesReview};
use kubecortex_kube::k8s_openapi::api::authentication::v1::SelfSubjectReview;
use kubecortex_kube::k8s_openapi::api::authorization::v1::{
    ResourceAttributes, SelfSubjectAccessReview, SelfSubjectAccessReviewSpec,
    SelfSubjectRulesReview, SelfSubjectRulesReviewSpec, SubjectAccessReviewStatus,
    SubjectRulesReviewStatus,
};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kubecortex_kube::kube::api::PostParams;
use kubecortex_kube::kube::{Api, Client};

/// What the server answered to one review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    /// The user may do it.
    Allowed,
    /// The user may not; `reason` is the server's words, possibly empty.
    Denied { reason: String },
}

/// Turns the answer's status into a verdict. A missing status is an error, not a denial: the
/// server said nothing.
pub(super) fn verdict(status: Option<SubjectAccessReviewStatus>) -> Result<Verdict, String> {
    let status = status.ok_or("the server returned no answer to the access review")?;
    if status.allowed {
        Ok(Verdict::Allowed)
    } else {
        Ok(Verdict::Denied {
            reason: status.reason.unwrap_or_default(),
        })
    }
}

/// Asks whether the current user may do what `attributes` describes.
pub(super) async fn review(
    client: Client,
    attributes: ResourceAttributes,
) -> Result<Result<Verdict, String>, CallError> {
    let body = SelfSubjectAccessReview {
        metadata: ObjectMeta::default(),
        spec: SelfSubjectAccessReviewSpec {
            resource_attributes: Some(attributes),
            non_resource_attributes: None,
        },
        status: None,
    };
    let api: Api<SelfSubjectAccessReview> = Api::all(client);
    let answer = call(api.create(&PostParams::default(), &body)).await?;
    Ok(verdict(answer.status))
}

/// Turns a rules review's status into the answer for `namespace`. A missing status is an error:
/// the server said nothing, which is not "no rules".
pub(super) fn rules_of(
    namespace: &str,
    status: Option<SubjectRulesReviewStatus>,
) -> Result<RulesReview, String> {
    let status = status.ok_or("the server returned no answer to the rules review")?;
    Ok(RulesReview {
        namespace: namespace.to_owned(),
        resource_rules: status
            .resource_rules
            .into_iter()
            .map(|r| ResourceRule {
                verbs: r.verbs,
                api_groups: r.api_groups.unwrap_or_default(),
                resources: r.resources.unwrap_or_default(),
                resource_names: r.resource_names.unwrap_or_default(),
            })
            .collect(),
        non_resource_rules: status
            .non_resource_rules
            .into_iter()
            .map(|r| NonResourceRule {
                verbs: r.verbs,
                urls: r.non_resource_urls.unwrap_or_default(),
            })
            .collect(),
        incomplete: status.incomplete,
        evaluation_error: status.evaluation_error.filter(|e| !e.is_empty()),
    })
}

/// Asks what the current user may do in `namespace` (`SelfSubjectRulesReview`). The server
/// answers for one namespace at a time and may mark the answer incomplete.
pub(super) async fn rules_review(
    client: Client,
    namespace: &str,
) -> Result<Result<RulesReview, String>, CallError> {
    let body = SelfSubjectRulesReview {
        metadata: ObjectMeta::default(),
        spec: SelfSubjectRulesReviewSpec {
            namespace: Some(namespace.to_owned()),
        },
        status: None,
    };
    let api: Api<SelfSubjectRulesReview> = Api::all(client);
    let answer = call(api.create(&PostParams::default(), &body)).await?;
    Ok(rules_of(namespace, answer.status))
}

/// Turns a `SelfSubjectReview` status into who the server says the caller is. Only the name and
/// groups are kept: extra attributes may carry credentials of an auth plugin (rule D7).
pub(super) fn identity_of(
    status: Option<kubecortex_kube::k8s_openapi::api::authentication::v1::SelfSubjectReviewStatus>,
) -> Result<Identity, String> {
    let info = status
        .and_then(|s| s.user_info)
        .ok_or("the server returned no user info")?;
    Ok(Identity {
        username: info.username.unwrap_or_default(),
        groups: info.groups.unwrap_or_default(),
    })
}

/// Asks who the API server thinks the current user is (`SelfSubjectReview`, Kubernetes 1.28 and
/// newer).
pub(super) async fn self_identity(client: Client) -> Result<Result<Identity, String>, CallError> {
    let body = SelfSubjectReview {
        metadata: ObjectMeta::default(),
        status: None,
    };
    let api: Api<SelfSubjectReview> = Api::all(client);
    let answer = call(api.create(&PostParams::default(), &body)).await?;
    Ok(identity_of(answer.status))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(allowed: bool, reason: Option<&str>) -> SubjectAccessReviewStatus {
        SubjectAccessReviewStatus {
            allowed,
            denied: None,
            evaluation_error: None,
            reason: reason.map(str::to_owned),
        }
    }

    #[test]
    fn a_verdict_follows_status_allowed_and_a_missing_status_is_an_error() {
        // provenance: derived from the authorization.k8s.io/v1 SubjectAccessReviewStatus
        // reference: `allowed` is required and is the answer; `reason` is free text. No status
        // means the server did not answer, which must not read as "denied".
        assert_eq!(verdict(Some(status(true, None))), Ok(Verdict::Allowed));
        assert_eq!(
            verdict(Some(status(false, Some("no rule")))),
            Ok(Verdict::Denied {
                reason: "no rule".to_owned()
            })
        );
        assert_eq!(
            verdict(Some(status(false, None))),
            Ok(Verdict::Denied {
                reason: String::new()
            })
        );
        assert!(verdict(None).is_err());
    }

    #[test]
    fn a_rules_review_keeps_incomplete_and_the_evaluation_error() {
        // provenance: derived from the authorization.k8s.io/v1 SubjectRulesReviewStatus
        // reference: resourceRules and nonResourceRules, `incomplete` (true when the rules may be
        // missing some) and `evaluationError` (free text). Absent lists are empty; no status is an
        // error, not an empty answer.
        let status = SubjectRulesReviewStatus {
            resource_rules: vec![
                kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceRule {
                    verbs: vec!["get".to_owned()],
                    api_groups: Some(vec![String::new()]),
                    resources: Some(vec!["pods".to_owned()]),
                    resource_names: None,
                },
            ],
            non_resource_rules: Vec::new(),
            incomplete: true,
            evaluation_error: Some("authorizer cannot list rules".to_owned()),
        };
        let got = rules_of("checkout", Some(status)).unwrap();
        assert_eq!(got.namespace, "checkout");
        assert!(got.incomplete);
        assert_eq!(
            got.evaluation_error.as_deref(),
            Some("authorizer cannot list rules")
        );
        assert_eq!(got.resource_rules[0].resources, vec!["pods"]);
        assert_eq!(got.resource_rules[0].resource_names.len(), 0);
        assert!(rules_of("checkout", None).is_err());
    }

    #[test]
    fn an_identity_keeps_the_name_and_groups_only() {
        // provenance: derived from authentication.k8s.io/v1 SelfSubjectReviewStatus.userInfo
        // (username, uid, groups, extra). `extra` is not kept: it may hold credential material.
        use kubecortex_kube::k8s_openapi::api::authentication::v1::{
            SelfSubjectReviewStatus, UserInfo,
        };
        let status = SelfSubjectReviewStatus {
            user_info: Some(UserInfo {
                username: Some("dev@example.com".to_owned()),
                groups: Some(vec!["system:authenticated".to_owned()]),
                uid: Some("u-1".to_owned()),
                extra: Some(std::collections::BTreeMap::from([(
                    "token".to_owned(),
                    vec!["SENTINEL".to_owned()],
                )])),
            }),
        };
        let got = identity_of(Some(status)).unwrap();
        assert_eq!(got.username, "dev@example.com");
        assert_eq!(got.groups, vec!["system:authenticated"]);
        assert!(!format!("{got:?}").contains("SENTINEL"));
        assert!(identity_of(None).is_err());
    }
}
