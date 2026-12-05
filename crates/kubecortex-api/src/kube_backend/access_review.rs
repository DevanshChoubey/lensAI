//! `SelfSubjectAccessReview`: asking the server whether the signed-in user may do something,
//! for the secret reveal (`get secrets`) and for custom resource access (`list`).

use super::kube_error::{CallError, call};
use kubecortex_kube::k8s_openapi::api::authorization::v1::{
    ResourceAttributes, SelfSubjectAccessReview, SelfSubjectAccessReviewSpec,
    SubjectAccessReviewStatus,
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
}
