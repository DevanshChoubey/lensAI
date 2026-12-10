//! The hooks of one stored Helm revision (Wave 39, IR-14). The release document has a `hooks`
//! array next to `manifest` (Helm `pkg/release/release.go`), so hooks are read from it and not
//! guessed from annotations in the manifest, which does not hold them. Only name, kind, path,
//! events, weight, delete policies and the last run leave this module: not the hook's own manifest,
//! not values, not notes (rule D7).

use super::decode::{Unreadable, decode};
use super::store::one_revision;
use super::{client_for, secrets};
use crate::backend::BoxFuture;
use crate::helm::release_error;
use crate::kube_backend::convert::parse_time;
use kubecortex_core::{
    HookPhase, QueryError, QueryErrorKind, QueryResult, ReleaseHook, ReleaseHooks, ReleaseRef,
};
use kubecortex_kube::client_cache::ClientCache;
use serde::Deserialize;
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Deserialize)]
struct HooksDoc {
    name: Option<String>,
    version: Option<i64>,
    hooks: Option<Vec<RawHook>>,
}

#[derive(Deserialize)]
struct RawHook {
    name: Option<String>,
    kind: Option<String>,
    path: Option<String>,
    events: Option<Vec<String>>,
    weight: Option<i64>,
    delete_policies: Option<Vec<String>>,
    last_run: Option<RawRun>,
}

#[derive(Deserialize)]
struct RawRun {
    started_at: Option<String>,
    completed_at: Option<String>,
    phase: Option<String>,
}

/// Helm writes a zero Go time as `0001-01-01T00:00:00Z` for "not set".
fn time_of(text: Option<&str>) -> Option<SystemTime> {
    let text = text.filter(|t| !t.starts_with("0001-01-01"))?;
    parse_time(text)
}

/// The hooks of a decoded release document, by weight then name.
fn hooks_of(doc: HooksDoc) -> Vec<ReleaseHook> {
    let mut out: Vec<ReleaseHook> = doc
        .hooks
        .unwrap_or_default()
        .into_iter()
        .map(|h| {
            let run = h.last_run;
            ReleaseHook {
                name: h.name.unwrap_or_default(),
                kind: h.kind.unwrap_or_default(),
                path: h.path.unwrap_or_default(),
                events: h.events.unwrap_or_default(),
                weight: h
                    .weight
                    .and_then(|w| i32::try_from(w).ok())
                    .unwrap_or_default(),
                delete_policies: h.delete_policies.unwrap_or_default(),
                phase: HookPhase::from_helm(
                    run.as_ref().and_then(|r| r.phase.as_deref()).unwrap_or(""),
                ),
                started_at: time_of(run.as_ref().and_then(|r| r.started_at.as_deref())),
                completed_at: time_of(run.as_ref().and_then(|r| r.completed_at.as_deref())),
            }
        })
        .collect();
    out.sort_by(|a, b| (a.weight, &a.name).cmp(&(b.weight, &b.name)));
    out
}

/// Decodes `stored` as revision `revision` of release `name` and returns its hooks.
pub(super) fn hooks_from(
    stored: &[u8],
    name: &str,
    revision: i64,
) -> Result<Vec<ReleaseHook>, Unreadable> {
    let doc: HooksDoc = decode(stored)?;
    if doc.name.as_deref() != Some(name) || doc.version != Some(revision) {
        return Err(Unreadable::Mismatch);
    }
    Ok(hooks_of(doc))
}

fn other(release: &ReleaseRef, message: String) -> QueryError {
    release_error(release, QueryErrorKind::Other, message)
}

/// Reads the hooks of one revision.
pub(in crate::kube_backend) fn release_hooks(
    cache: Arc<ClientCache>,
    release: &ReleaseRef,
    revision: i64,
) -> BoxFuture<QueryResult<ReleaseHooks>> {
    let release = release.clone();
    Box::pin(async move {
        let client = match client_for(&cache, &release.context, Some(&release.namespace)).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(e),
        };
        let api = secrets(client, &release);
        let raw = match one_revision(&api, &release.namespace, &release.name, revision).await {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                return QueryResult::Error(other(
                    &release,
                    format!(
                        "revision {revision} of release {} is not stored",
                        release.name
                    ),
                ));
            }
            Err(failure) => {
                return QueryResult::Error(
                    failure.to_query_error(&crate::helm::release_target(&release)),
                );
            }
        };
        let read = match raw.data.as_deref() {
            Some(data) => hooks_from(data, &release.name, revision),
            None => Err(Unreadable::NoRelease),
        };
        super::assemble::wipe(raw);
        match read {
            Ok(hooks) => crate::kube_backend::reads::read_scoped(
                ReleaseHooks {
                    release,
                    revision,
                    hooks,
                },
                kubecortex_core::ResultScope::Complete,
            ),
            Err(why) => QueryResult::Error(other(
                &release,
                format!("revision {revision} could not be read: {}", why.reason()),
            )),
        }
    })
}

#[cfg(test)]
mod tests {
    //! Provenance: `observed` 2026-12-10. The document shape is Helm's: `release.go` v3.19.0
    //! (`hooks`), `hook.go` v3.19.0 and v4.0.0 (fields, phases). The JSON below is hand-written in
    //! that shape (fictional names), packed the way Helm stores it (gzip, base64).
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write as _;
    use std::time::UNIX_EPOCH;

    fn pack(json: &str) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(json.as_bytes()).unwrap();
        STANDARD.encode(gz.finish().unwrap()).into_bytes()
    }

    const DOC: &str = r#"{"name":"ledger-sync","version":3,"manifest":"SENTINEL-MANIFEST",
      "config":{"password":"SENTINEL-VALUE"},
      "hooks":[
       {"name":"ledger-smoke-test","kind":"Pod","path":"ledger/templates/smoke.yaml",
        "manifest":"SENTINEL-HOOK-MANIFEST","events":["post-upgrade"],"weight":5,
        "delete_policies":["hook-succeeded"],"last_run":{"started_at":"0001-01-01T00:00:00Z","completed_at":"0001-01-01T00:00:00Z","phase":""}},
       {"name":"ledger-migrate","kind":"Job","path":"ledger/templates/migrate.yaml",
        "events":["post-upgrade","post-install"],"weight":-5,
        "delete_policies":["before-hook-creation"],
        "last_run":{"started_at":"2026-12-09T13:58:20Z","completed_at":"2026-12-09T14:06:02Z","phase":"Failed"}}]}"#;

    #[test]
    fn hooks_come_from_the_hooks_array_sorted_by_weight() {
        let hooks = hooks_from(&pack(DOC), "ledger-sync", 3).unwrap();
        let names: Vec<&str> = hooks.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["ledger-migrate", "ledger-smoke-test"]);
        let migrate = &hooks[0];
        assert_eq!(migrate.kind, "Job");
        assert_eq!(migrate.weight, -5);
        assert_eq!(migrate.events, ["post-upgrade", "post-install"]);
        assert_eq!(migrate.delete_policies, ["before-hook-creation"]);
        assert_eq!(migrate.phase, HookPhase::Failed);
        // 2026-12-09 is day 20_796 since 1970-01-01: 56 years (1970 to 2025) of 365 days plus 14 leap
        // days (1972, 1976, ..., 2024) is 20_454, plus 334 days of January to November 2026 and 8
        // more days of December.
        let days = 20_796_u64;
        let at = |h: u64, m: u64, s: u64| {
            UNIX_EPOCH + std::time::Duration::from_secs(days * 86_400 + h * 3600 + m * 60 + s)
        };
        assert_eq!(migrate.started_at, Some(at(13, 58, 20)));
        assert_eq!(migrate.completed_at, Some(at(14, 6, 2)));
    }

    #[test]
    fn a_hook_that_never_ran_is_not_run_and_has_no_times() {
        let hooks = hooks_from(&pack(DOC), "ledger-sync", 3).unwrap();
        let smoke = &hooks[1];
        assert_eq!(smoke.phase, HookPhase::NotRun);
        assert_eq!((smoke.started_at, smoke.completed_at), (None, None));
    }

    #[test]
    fn no_manifest_value_or_config_leaves_the_module() {
        let hooks = hooks_from(&pack(DOC), "ledger-sync", 3).unwrap();
        let text = format!("{hooks:?}");
        for s in [
            "SENTINEL-MANIFEST",
            "SENTINEL-VALUE",
            "SENTINEL-HOOK-MANIFEST",
        ] {
            assert!(!text.contains(s), "{s}");
        }
    }

    #[test]
    fn a_release_without_hooks_has_none_and_a_wrong_name_or_revision_is_unreadable() {
        let none = r#"{"name":"web","version":1}"#;
        assert_eq!(hooks_from(&pack(none), "web", 1).unwrap(), Vec::new());
        assert_eq!(hooks_from(&pack(none), "web", 2), Err(Unreadable::Mismatch));
        assert_eq!(
            hooks_from(&pack(none), "other", 1),
            Err(Unreadable::Mismatch)
        );
    }
}
