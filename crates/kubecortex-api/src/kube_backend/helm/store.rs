//! Reading the release Secrets from the API server (rules A1, D5, D7).
//!
//! Lists are paged and reduced page by page. A Secret's content is held only as the bytes of its
//! `release` key; nothing here formats a `Secret` (its `Debug` prints values).

use super::assemble::Gathered;
use super::decode::parse_secret_name;
use super::rows::RawRevision;
use crate::kube_backend::kube_error::{CallError, call};
use kubecortex_core::zero_in_place;
use kubecortex_kube::k8s_openapi::api::core::v1::Secret;
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::ListParams;

/// Why a read of one release's revisions failed.
pub(super) enum ReadFail {
    /// The API call failed.
    Call(CallError),
    /// More revisions than a read will hold: nothing can be said about which is newest.
    TooMany,
}

impl From<CallError> for ReadFail {
    fn from(failure: CallError) -> Self {
        Self::Call(failure)
    }
}

/// The type Helm gives its release Secrets.
pub(super) const RELEASE_TYPE: &str = "helm.sh/release.v1";

/// Secrets per request.
const PAGE: u32 = 250;

/// Pages read before a list stops and says it is partial: 100,000 Secrets.
const MAX_PAGES: usize = 400;

/// The `release` key's bytes, with every other value zeroed. `None` when the key is absent.
pub(super) fn take_release(mut secret: Secret) -> Option<Vec<u8>> {
    let mut data = secret.data.take()?;
    let release = data.remove("release").map(|b| b.0);
    for value in data.values_mut() {
        zero_in_place(&mut value.0);
    }
    release
}

fn is_release(secret: &Secret) -> bool {
    secret.type_.as_deref() == Some(RELEASE_TYPE)
}

/// Reads every page of the Secrets matching `selector` and hands each release Secret to `each`.
/// Returns `true` when the page cap stopped the read before the end.
pub(super) async fn for_each_release_secret(
    api: &Api<Secret>,
    selector: &str,
    mut each: impl FnMut(Secret),
) -> Result<bool, CallError> {
    let mut token: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut params = ListParams::default().labels(selector).limit(PAGE);
        if let Some(t) = &token {
            params = params.continue_token(t);
        }
        let page = call(api.list(&params)).await?;
        let next = page.metadata.continue_.clone().filter(|t| !t.is_empty());
        for secret in page.items {
            if is_release(&secret) {
                each(secret);
            }
        }
        match next {
            Some(t) => token = Some(t),
            None => return Ok(false),
        }
    }
    Ok(true)
}

/// The newest revision of every release in `api`'s scope, and whether the page cap was hit.
pub(super) async fn gather(api: &Api<Secret>) -> Result<(Gathered, bool), CallError> {
    let mut gathered = Gathered::default();
    let namespace_of = |s: &Secret| s.metadata.namespace.clone().unwrap_or_default();
    let capped = for_each_release_secret(api, "owner=helm", |secret| {
        let namespace = namespace_of(&secret);
        let name = secret.metadata.name.clone().unwrap_or_default();
        gathered.add(&namespace, &name, take_release(secret));
    })
    .await?;
    Ok((gathered, capped))
}

/// Every stored revision of one release, oldest first. The Secret's name decides which release a
/// Secret belongs to, whatever its labels say.
pub(super) async fn revisions_of(
    api: &Api<Secret>,
    namespace: &str,
    name: &str,
) -> Result<Vec<RawRevision>, ReadFail> {
    let selector = format!("owner=helm,name={name}");
    let mut found = Vec::new();
    let capped = for_each_release_secret(api, &selector, |secret| {
        let secret_name = secret.metadata.name.clone().unwrap_or_default();
        if let Some((n, revision)) = parse_secret_name(&secret_name)
            && n == name
        {
            found.push(RawRevision {
                namespace: namespace.to_owned(),
                name: name.to_owned(),
                revision,
                labels: secret.metadata.labels.clone().unwrap_or_default(),
                data: take_release(secret),
            });
        }
    })
    .await?;
    if capped {
        return Err(ReadFail::TooMany);
    }
    found.sort_by_key(|r| r.revision);
    Ok(found)
}

/// One revision's Secret by name; `None` when the server has none (404).
pub(super) async fn one_revision(
    api: &Api<Secret>,
    namespace: &str,
    name: &str,
    revision: i64,
) -> Result<Option<RawRevision>, CallError> {
    let secret_name = kubecortex_core::release_secret_name(name, revision);
    match call(api.get(&secret_name)).await {
        Ok(secret) if is_release(&secret) => Ok(Some(RawRevision {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            revision,
            labels: secret.metadata.labels.clone().unwrap_or_default(),
            data: take_release(secret),
        })),
        Ok(_) => Ok(None),
        Err(failure) if failure.status_code() == Some(404) => Ok(None),
        Err(failure) => Err(failure),
    }
}

/// The revision numbers stored for one release, from the Secrets' metadata only (no content).
pub(super) async fn revision_numbers(api: &Api<Secret>, name: &str) -> Result<Vec<i64>, ReadFail> {
    let selector = format!("owner=helm,name={name}");
    let mut numbers = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut params = ListParams::default().labels(&selector).limit(PAGE);
        if let Some(t) = &token {
            params = params.continue_token(t);
        }
        let page = call(api.list_metadata(&params)).await?;
        let next = page.metadata.continue_.clone().filter(|t| !t.is_empty());
        for item in &page.items {
            let secret_name = item.metadata.name.as_deref().unwrap_or_default();
            if let Some((n, revision)) = parse_secret_name(secret_name)
                && n == name
            {
                numbers.push(revision);
            }
        }
        if next.is_some() {
            token = next;
        } else {
            numbers.sort_unstable();
            numbers.dedup();
            return Ok(numbers);
        }
    }
    Err(ReadFail::TooMany)
}
