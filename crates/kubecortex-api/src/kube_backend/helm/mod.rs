//! Helm releases over the API server and the user's `helm` (Wave 6 task H1).
//!
//! Reads come from the `sh.helm.release.v1` Secrets, not from `helm`, so they need no binary
//! (rules A1, D5, D7; why KubeCortex's own read functions are not used is in
//! `docs/plans/wave-6.md`). Writes run `helm` through [`runner`], so a confirmed run can outlive
//! the app. `Api` owns the gate, the per-release lock and the check after a run; this module
//! answers the `ClusterBackend` questions only.
//!
//! Nothing here puts chart values, notes, manifests, Secret data or Helm's text in a tracing
//! field or a log line.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

mod args;
mod assemble;
mod decode;
mod diff;
mod hooks_read;
mod info;
mod list;
mod manifest;
mod mask;
mod pods;
mod rows;
mod run;
mod runner;
mod store;
mod stored;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_diff;
#[cfg(test)]
mod tests_list;
#[cfg(test)]
mod tests_run;
mod upgrade_read;
mod values;

use super::classify::query_error;
use super::kube_error::CallError;
use super::reads::read_value;
use crate::backend::BoxFuture;
use crate::helm::{release_error, release_target};
use crate::reveal::RevealPermission;
pub(super) use hooks_read::release_hooks;
use kubecortex_core::{
    ContextId, HelmBlock, HelmInfo, HelmOp, PlanChanges, QueryError, QueryErrorKind, QueryResult,
    ReadScope, ReleaseDetail, ReleaseDiff, ReleaseList, ReleaseRef, ReleaseRow, SecretValue,
    Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::{Namespace, Secret};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client};
pub(super) use mask::has_userinfo;
use rows::{RawRevision, entry_of, newest_row, row_of, summary};
use std::sync::{Arc, Once};
use store::ReadFail;
pub(super) use upgrade_read::helm_manifests;

/// Removes scoped kubeconfigs an earlier run left behind (an app that quit while `helm` ran).
/// Done once per process; KubeCortex only removes files older than an hour.
pub(super) fn sweep_once() {
    static ONCE: Once = Once::new();
    ONCE.call_once(kubecortex_kube::helm_cli::sweep_stale_temp_files);
}

async fn client_for(
    cache: &ClientCache,
    context: &ContextId,
    namespace: Option<&str>,
) -> Result<Client, QueryError> {
    cache.get(&context.0).await.map_err(|message| {
        let target = Target {
            context: context.clone(),
            namespace: namespace.map(str::to_owned),
            kind: "Secret".to_owned(),
            name: None,
        };
        query_error(&target, &message)
    })
}

async fn release_client(cache: &ClientCache, release: &ReleaseRef) -> Result<Client, QueryError> {
    cache
        .get(&release.context.0)
        .await
        .map_err(|message| query_error(&release_target(release), &message))
}

fn secrets(client: Client, release: &ReleaseRef) -> Api<Secret> {
    Api::namespaced(client, &release.namespace)
}

fn call_error(release: &ReleaseRef, failure: &CallError) -> QueryError {
    failure.to_query_error(&release_target(release))
}

fn read_error(release: &ReleaseRef, failure: &ReadFail) -> QueryError {
    match failure {
        ReadFail::Call(call) => call_error(release, call),
        ReadFail::TooMany => release_error(
            release,
            QueryErrorKind::Other,
            "the release has more stored revisions than KubeCortex AI reads, so it cannot say which \
             is newest",
        ),
    }
}

fn not_stored(release: &ReleaseRef) -> QueryError {
    release_error(
        release,
        QueryErrorKind::Other,
        format!(
            "no release {} in {}: it has no revision Secret",
            release.name, release.namespace
        ),
    )
}

fn newest_unreadable(release: &ReleaseRef, revision: i64, why: &str) -> QueryError {
    release_error(
        release,
        QueryErrorKind::Other,
        format!(
            "revision {revision}, the newest of release {}, could not be read: {why}",
            release.name
        ),
    )
}

/// Lists the releases of `scope`.
pub(in crate::kube_backend) fn list_releases(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<ReleaseList>> {
    Box::pin(async move {
        let by_ns = |ns: Option<String>| {
            let (cache, context) = (Arc::clone(&cache), context.clone());
            async move {
                let target = |namespace: Option<&str>| Target {
                    context: context.clone(),
                    namespace: namespace.map(str::to_owned),
                    kind: "Secret".to_owned(),
                    name: None,
                };
                let client = client_for(&cache, &context, ns.as_deref()).await?;
                let api: Api<Secret> = match &ns {
                    Some(ns) => Api::namespaced(client, ns),
                    None => Api::all(client),
                };
                store::gather(&api)
                    .await
                    .map_err(|failure| failure.to_query_error(&target(ns.as_deref())))
            }
        };
        let namespaces = || {
            let (cache, context) = (Arc::clone(&cache), context.clone());
            async move {
                let client = client_for(&cache, &context, None).await?;
                let api: Api<Namespace> = Api::all(client);
                let target = Target {
                    context: context.clone(),
                    namespace: None,
                    kind: "Namespace".to_owned(),
                    name: None,
                };
                let page = super::kube_error::call(api.list(&ListParams::default()))
                    .await
                    .map_err(|failure| failure.to_query_error(&target))?;
                Ok(page
                    .items
                    .into_iter()
                    .filter_map(|n| n.metadata.name)
                    .collect())
            }
        };
        let (mut result, named) = list::list_scoped_named(&context, scope, by_ns, namespaces).await;
        if let QueryResult::Value(snapshot) = &mut result {
            pods::fill(&cache, &context.0, &mut snapshot.value, &named).await;
        }
        result
    })
}

/// Reads one release's history and notes.
pub(in crate::kube_backend) fn get_release(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
) -> BoxFuture<QueryResult<ReleaseDetail>> {
    let release = release.clone();
    Box::pin(async move {
        match detail(&cache, &release).await {
            Ok(detail) => read_value(detail),
            Err(error) => QueryResult::Error(error),
        }
    })
}

async fn all_revisions(
    cache: &ClientCache,
    release: &ReleaseRef,
) -> Result<Vec<RawRevision>, QueryError> {
    let client = release_client(cache, release).await?;
    let api = secrets(client, release);
    store::revisions_of(&api, &release.namespace, &release.name)
        .await
        .map_err(|failure| read_error(release, &failure))
}

async fn detail(cache: &ClientCache, release: &ReleaseRef) -> Result<ReleaseDetail, QueryError> {
    let revisions = all_revisions(cache, release).await?;
    let (number, row) = newest_row(&revisions).ok_or_else(|| not_stored(release))?;
    let row = row.map_err(|why| newest_unreadable(release, number, why.reason()))?;
    let newest = revisions
        .iter()
        .find(|r| r.revision == number)
        .ok_or_else(|| not_stored(release))?;
    let notes =
        values::notes_of(newest).map_err(|why| newest_unreadable(release, number, why.reason()))?;
    let details = values::details_of(newest)
        .map_err(|why| newest_unreadable(release, number, why.reason()))?;
    let mut ordered: Vec<&RawRevision> = revisions.iter().collect();
    ordered.sort_by_key(|r| std::cmp::Reverse(r.revision));
    let history = ordered.into_iter().map(entry_of).collect();
    Ok(ReleaseDetail {
        row,
        history,
        notes,
        details,
    })
}

/// The newest revision's row, `None` when the release has no revision Secret. An unreadable
/// newest revision is an error, never replaced by an older one (rule A5).
pub(in crate::kube_backend) fn release_now(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
) -> BoxFuture<Result<Option<ReleaseRow>, QueryError>> {
    let release = release.clone();
    Box::pin(async move {
        let client = release_client(&cache, &release).await?;
        let api = secrets(client, &release);
        let numbers = store::revision_numbers(&api, &release.name)
            .await
            .map_err(|failure| read_error(&release, &failure))?;
        let Some(newest) = numbers.last().copied() else {
            return Ok(None);
        };
        let raw = store::one_revision(&api, &release.namespace, &release.name, newest)
            .await
            .map_err(|failure| call_error(&release, &failure))?;
        let Some(raw) = raw else {
            return Err(release_error(
                &release,
                QueryErrorKind::Conflict,
                "the newest revision's Secret disappeared while it was being read",
            ));
        };
        let doc = summary(&raw).map_err(|why| newest_unreadable(&release, newest, why.reason()))?;
        let row = row_of(&raw, &doc).ok_or_else(|| {
            newest_unreadable(&release, newest, decode::Unreadable::NoStatus.reason())
        })?;
        assemble::wipe(raw);
        Ok(Some(row))
    })
}

/// Compares the manifests of two revisions.
pub(in crate::kube_backend) fn get_release_diff(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
    from: i64,
    to: i64,
) -> BoxFuture<QueryResult<ReleaseDiff>> {
    let release = release.clone();
    Box::pin(async move {
        let result = async {
            let client = release_client(&cache, &release).await?;
            let api = secrets(client, &release);
            let old = values::manifest_at(&api, &release, from).await?;
            let new = values::manifest_at(&api, &release, to).await?;
            let objects = diff::diff(&old, &new)
                .map_err(|why| release_error(&release, QueryErrorKind::Other, why.reason()))?;
            Ok::<_, QueryError>(ReleaseDiff { from, to, objects })
        }
        .await;
        match result {
            Ok(diff) => read_value(diff),
            Err(error) => QueryResult::Error(error),
        }
    })
}

/// What `op` would change, worked out from the stored manifests.
pub(in crate::kube_backend) fn release_plan_changes(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
    op: HelmOp,
) -> BoxFuture<Result<PlanChanges, QueryError>> {
    let release = release.clone();
    Box::pin(async move {
        let client = release_client(&cache, &release).await?;
        let api = secrets(client, &release);
        let numbers = store::revision_numbers(&api, &release.name)
            .await
            .map_err(|failure| read_error(&release, &failure))?;
        let newest = numbers
            .last()
            .copied()
            .ok_or_else(|| not_stored(&release))?;
        let current = values::manifest_at(&api, &release, newest).await?;
        let wrong = |why: manifest::ManifestError| {
            release_error(&release, QueryErrorKind::Other, why.reason())
        };
        match op {
            HelmOp::Rollback { to } => {
                let target = values::manifest_at(&api, &release, to).await?;
                diff::rollback_changes(&current, &target).map_err(wrong)
            }
            HelmOp::Uninstall => {
                let revisions = u32::try_from(numbers.len()).unwrap_or(u32::MAX);
                diff::uninstall_changes(&current, revisions).map_err(wrong)
            }
        }
    })
}

/// Asks whether `get secrets` is allowed in the release's namespace. Reads no value.
pub(in crate::kube_backend) fn values_permission(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
) -> BoxFuture<Result<RevealPermission, QueryError>> {
    let release = release.clone();
    Box::pin(async move {
        let client = release_client(&cache, &release).await?;
        Ok(values::permission(client, &release.namespace).await)
    })
}

/// Reads the values the user supplied for one revision, as YAML.
pub(in crate::kube_backend) fn read_values(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
    revision: i64,
) -> BoxFuture<Result<SecretValue, QueryError>> {
    let release = release.clone();
    Box::pin(async move {
        let client = release_client(&cache, &release).await?;
        let api = secrets(client, &release);
        values::read(&api, &release, revision).await
    })
}

/// Finds `helm` on PATH now and reads its version.
pub(in crate::kube_backend) fn helm_info() -> BoxFuture<Result<HelmInfo, HelmBlock>> {
    Box::pin(async {
        let path = std::env::var_os("PATH").unwrap_or_default();
        info::find(&path).await.map(|(info, _tool)| info)
    })
}

async fn tool_and_config(
    cache: &ClientCache,
    release: &ReleaseRef,
    op: HelmOp,
) -> Result<(info::Tool, std::path::PathBuf), QueryError> {
    args::validate(release, op)
        .map_err(|why| release_error(release, QueryErrorKind::Other, why))?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let (_, tool) = info::find(&path)
        .await
        .map_err(|block| release_error(release, QueryErrorKind::Unsupported, block.reason()))?;
    let paths = cache.paths().await;
    let file =
        kubecortex_kube::connect::write_single_context_kubeconfig(&paths, &release.context.0)
            .map_err(|message| query_error(&release_target(release), &message))?;
    Ok((tool, file))
}

/// The dry run: cancellable, and its kubeconfig is removed however it ends.
pub(in crate::kube_backend) fn helm_dry_run(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
    op: HelmOp,
) -> BoxFuture<Result<String, QueryError>> {
    let release = release.clone();
    Box::pin(async move {
        let (tool, path) = tool_and_config(&cache, &release, op).await?;
        let config = kubecortex_kube::helm_cli::TempFile(path);
        run::dry_run(&tool, &release, op, config.path()).await
    })
}

/// The real run. `kill_on_drop` is off and the child is in its own process group, so it outlives
/// the app. Its kubeconfig is removed by the runner when the child exits, not before.
pub(in crate::kube_backend) fn helm_run(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
    op: HelmOp,
) -> BoxFuture<Result<String, QueryError>> {
    let release = release.clone();
    Box::pin(async move {
        // No guard on the file: dropping this future is the app quitting while helm runs, and the
        // runner removes the file when the child exits.
        let (tool, path) = tool_and_config(&cache, &release, op).await?;
        run::run(&tool, &release, op, &path).await
    })
}
