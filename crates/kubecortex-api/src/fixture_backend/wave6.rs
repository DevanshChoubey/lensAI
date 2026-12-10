//! The fixture backend's Wave 6 behaviour: Helm releases (stateful, so a rollback or uninstall
//! shows when the release is read again) and the topology inputs watch. Fictional (rule E7);
//! the data is the mock's, see `wave6_data`.
//!
//! Helm storage is state: the first read of a context copies its scenario's releases into
//! shared state, and `helm_run` changes that state. "The revision moved" is simulated by
//! `HelmScenario::move_on_prepare`: the fixture adds a newer revision when the plan's changes
//! are worked out, which is the last backend call of `Api::prepare_helm`, so the re-read before
//! the run finds it.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; the fixture returns it as is"
)]

use super::wave6_data::{legacy_batch, mock_scenario, row_of};
use super::{Step, fixture_epoch, run};
use crate::backend::{BoxFuture, WatchSink};
use crate::reveal::RevealPermission;
use kubecortex_core::{
    ChangeBody, ChangeKind, ContextId, HelmBlock, HelmInfo, HelmOp, ManifestLineKind, ObjectChange,
    ObjectKey, PlanChanges, QueryError, QueryErrorKind, QueryResult, ReadScope, ReleaseDetail,
    ReleaseDiff, ReleaseList, ReleaseRef, ReleaseRow, ReleaseStatus, ResultScope, RevisionEntry,
    SecretValue, Snapshot, Target, TopologyInputs,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

/// One stored revision of a fixture release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRevision {
    /// The revision number.
    pub revision: i64,
    /// `false` marks a Secret that did not decode (the mock's revision 12).
    pub readable: bool,
    /// Its status.
    pub status: ReleaseStatus,
    /// The chart name, for example `payments-gateway` (the label adds the version).
    pub chart: String,
    /// The chart version.
    pub chart_version: String,
    /// The app version.
    pub app_version: String,
    /// When it was written.
    pub updated: Option<std::time::SystemTime>,
    /// Helm's description.
    pub description: String,
    /// The user-supplied values as YAML. Fictional.
    pub values: String,
}

/// One fixture release with its revisions (newest first) and the diffs between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRelease {
    /// Namespace.
    pub namespace: String,
    /// Name.
    pub name: String,
    /// The chart's notes.
    pub notes: String,
    /// Revisions, newest first.
    pub revisions: Vec<StoredRevision>,
    /// Every object of the newest revision's manifest, sorted.
    pub objects: Vec<ObjectKey>,
    /// Objects marked to keep on uninstall.
    pub kept: Vec<ObjectKey>,
    /// Diffs by `(from, to)`. The reverse pair is derived when it is missing.
    pub diffs: BTreeMap<(i64, i64), Vec<ObjectChange>>,
    /// Pods of the release's workloads that are not ready now (the list's "pods failing" badge;
    /// the mock shows it on payments-gateway until a rollback or an upgrade). `None` is unread.
    pub pods_failing: Option<u32>,
}

/// Whether `helm` is on PATH.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HelmAvailability {
    /// `helm` v3.19.0 is on PATH.
    #[default]
    OnPath,
    /// It is not; the string is the install hint.
    Missing(String),
}

/// How `helm` answers a rollback or uninstall.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HelmRun {
    /// The dry run passes and the run succeeds.
    #[default]
    Succeed,
    /// The dry run is refused with this text.
    DryRunRefused(String),
    /// The dry run passes; the run fails with this text after Helm wrote a `failed` revision (a
    /// rollback) and the release reads as failed.
    Fail(String),
}

/// What one context shows for Helm and topology.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HelmScenario {
    /// The releases.
    pub releases: Vec<StoredRelease>,
    /// Release Secrets that did not decode, listed from their names.
    pub unreadable: Vec<kubecortex_core::UnreadableRelease>,
    /// Namespaces whose Secrets are forbidden: the list is partial and names them.
    pub forbidden_namespaces: Vec<String>,
    /// When set, listing release Secrets is forbidden altogether, with this text.
    pub secrets_forbidden: Option<String>,
    /// Whether `helm` is on PATH at the start. `helm` is one binary for the whole backend: the
    /// first scenario that says it is missing makes it missing.
    pub helm: HelmAvailability,
    /// How `helm` answers.
    pub run: HelmRun,
    /// When set, the cluster's release moves to a newer revision while the plan is prepared.
    pub move_on_prepare: bool,
    /// When set, `get secrets` is denied for values, with this reason.
    pub values_denied: Option<String>,
    /// The script for the topology inputs watch.
    pub topology: Vec<Step<TopologyInputs>>,
}

impl HelmScenario {
    /// The mock's four releases and its eight-node topology.
    pub fn mock() -> Self {
        mock_scenario()
    }

    /// The mock's "unreadable" state: `legacy-batch` listed from its name, and revision 12 of
    /// `payments-gateway` marked.
    #[must_use]
    pub fn with_unreadable(mut self) -> Self {
        self.unreadable.push(legacy_batch());
        for release in &mut self.releases {
            if release.name == "payments-gateway" {
                for revision in &mut release.revisions {
                    if revision.revision == 12 {
                        revision.readable = false;
                    }
                }
            }
        }
        self
    }
}

/// The shared, changing state of every context's releases.
#[derive(Debug, Default)]
struct State {
    seeded: BTreeSet<ContextId>,
    releases: BTreeMap<ContextId, Vec<StoredRelease>>,
    moved: BTreeSet<ReleaseRef>,
}

/// The Wave 6 half of the fixture backend. The methods have the shape of the `ClusterBackend`
/// ones, which the backend's `delegate_wave6!` calls.
#[derive(Debug, Clone, Default)]
pub(super) struct Wave6 {
    scenarios: Vec<(ContextId, HelmScenario)>,
    state: Arc<Mutex<State>>,
    helm: Arc<Mutex<HelmAvailability>>,
    /// While closed, the snapshot reads wait (`FixtureBackend::hold_snapshots`).
    hold: Arc<Mutex<Option<super::Gate>>>,
}

fn target(context: &ContextId, namespace: Option<String>, name: Option<String>) -> Target {
    Target {
        context: context.clone(),
        namespace,
        kind: "HelmRelease".to_owned(),
        name,
    }
}

fn error(release: &ReleaseRef, kind: QueryErrorKind, message: impl Into<String>) -> QueryError {
    QueryError {
        kind,
        target: target(
            &release.context,
            Some(release.namespace.clone()),
            Some(release.name.clone()),
        ),
        message: message.into(),
    }
}

fn snapshot<T>(value: T, scope: ResultScope) -> QueryResult<T> {
    QueryResult::Value(Snapshot {
        value,
        freshness: kubecortex_core::Freshness::Snapshot {
            at: fixture_epoch(),
        },
        scope,
    })
}

fn reverse(changes: &[ObjectChange]) -> Vec<ObjectChange> {
    changes
        .iter()
        .map(|c| ObjectChange {
            change: match c.change {
                ChangeKind::Added => ChangeKind::Removed,
                ChangeKind::Removed => ChangeKind::Added,
                ChangeKind::Changed => ChangeKind::Changed,
                ChangeKind::Unchanged => ChangeKind::Unchanged,
            },
            body: match &c.body {
                ChangeBody::Lines(lines) => ChangeBody::Lines(
                    lines
                        .iter()
                        .map(|l| kubecortex_core::ManifestLine {
                            kind: match l.kind {
                                ManifestLineKind::Added => ManifestLineKind::Removed,
                                ManifestLineKind::Removed => ManifestLineKind::Added,
                                ManifestLineKind::Same => ManifestLineKind::Same,
                                ManifestLineKind::Redacted => ManifestLineKind::Redacted,
                            },
                            text: l.text.clone(),
                        })
                        .collect(),
                ),
                ChangeBody::SecretKeys {
                    added,
                    removed,
                    changed,
                } => ChangeBody::SecretKeys {
                    added: removed.clone(),
                    removed: added.clone(),
                    changed: changed.clone(),
                },
                ChangeBody::None => ChangeBody::None,
            },
            ..c.clone()
        })
        .collect()
}

fn key_of(change: &ObjectChange) -> ObjectKey {
    ObjectKey {
        kind: change.kind.clone(),
        namespace: change.namespace.clone(),
        name: change.name.clone(),
    }
}

impl StoredRelease {
    fn matches(&self, release: &ReleaseRef) -> bool {
        self.namespace == release.namespace && self.name == release.name
    }

    fn revision(&self, number: i64) -> Option<&StoredRevision> {
        self.revisions.iter().find(|r| r.revision == number)
    }

    fn diff(&self, from: i64, to: i64) -> Option<Vec<ObjectChange>> {
        self.diffs
            .get(&(from, to))
            .cloned()
            .or_else(|| self.diffs.get(&(to, from)).map(|d| reverse(d)))
    }

    fn detail(&self) -> Option<ReleaseDetail> {
        let history = self
            .revisions
            .iter()
            .map(|r| {
                if r.readable {
                    RevisionEntry {
                        revision: r.revision,
                        readable: true,
                        status: Some(r.status.clone()),
                        chart_version: Some(r.chart_version.clone()),
                        updated: r.updated,
                        description: Some(r.description.clone()),
                    }
                } else {
                    RevisionEntry {
                        revision: r.revision,
                        readable: false,
                        status: None,
                        chart_version: None,
                        updated: None,
                        description: None,
                    }
                }
            })
            .collect();
        Some(ReleaseDetail {
            row: row_of(self)?,
            history,
            notes: self.notes.clone(),
            details: super::details_custom::release_details(self),
        })
    }
}

impl Wave6 {
    pub(super) fn new(scenarios: Vec<(ContextId, HelmScenario)>) -> Self {
        let helm = scenarios
            .iter()
            .map(|(_, s)| s.helm.clone())
            .find(|h| *h != HelmAvailability::OnPath)
            .unwrap_or_default();
        Self {
            scenarios,
            state: Arc::default(),
            helm: Arc::new(Mutex::new(helm)),
            hold: Arc::default(),
        }
    }

    /// Makes the snapshot reads wait on `gate`, or not.
    pub(super) fn set_hold(&self, gate: Option<super::Gate>) {
        if let Ok(mut held) = self.hold.lock() {
            *held = gate;
        }
    }

    /// The gate the snapshot reads wait on, if any.
    pub(super) fn held(&self) -> Option<super::Gate> {
        self.hold.lock().ok().and_then(|held| held.clone())
    }

    fn scenario(&self, context: &ContextId) -> Option<&HelmScenario> {
        self.scenarios
            .iter()
            .find(|(id, _)| id == context)
            .map(|(_, s)| s)
    }

    /// Runs `f` on the context's releases, seeding them from the scenario on first use.
    fn with_releases<T>(
        &self,
        context: &ContextId,
        f: impl FnOnce(&mut Vec<StoredRelease>, &mut BTreeSet<ReleaseRef>) -> T,
    ) -> Option<T> {
        let scenario = self.scenario(context)?;
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *guard;
        if state.seeded.insert(context.clone()) {
            state
                .releases
                .insert(context.clone(), scenario.releases.clone());
        }
        let releases = state.releases.entry(context.clone()).or_default();
        Some(f(releases, &mut state.moved))
    }

    fn unknown(release: &ReleaseRef) -> QueryError {
        error(
            release,
            QueryErrorKind::BadKubeconfig,
            format!(
                "no context named {} in the fixture scenarios",
                release.context
            ),
        )
    }

    fn stored(&self, release: &ReleaseRef) -> Option<StoredRelease> {
        self.with_releases(&release.context, |all, _| {
            all.iter().find(|r| r.matches(release)).cloned()
        })
        .flatten()
    }

    /// Whether the demo holds this revision of the release.
    pub(super) fn release_exists(&self, release: &ReleaseRef, revision: i64) -> bool {
        self.stored(release)
            .and_then(|s| s.detail())
            .is_some_and(|d| d.history.iter().any(|h| h.revision == revision))
    }

    fn missing(release: &ReleaseRef) -> QueryError {
        error(
            release,
            QueryErrorKind::Other,
            format!("no release {} in {}", release.name, release.namespace),
        )
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the shape of the ClusterBackend method this one stands for"
    )]
    pub(super) fn list_releases(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<ReleaseList>> {
        let result = self.list(context, &scope);
        let hold = self.held();
        Box::pin(async move {
            if let Some(gate) = hold {
                gate.opened().await;
            }
            result
        })
    }

    fn list(&self, context: &ContextId, scope: &ReadScope) -> QueryResult<ReleaseList> {
        let Some(scenario) = self.scenario(context) else {
            return QueryResult::Error(QueryError {
                kind: QueryErrorKind::BadKubeconfig,
                target: target(context, None, None),
                message: format!("no context named {context} in the fixture scenarios"),
            });
        };
        if let Some(text) = &scenario.secrets_forbidden {
            return QueryResult::Error(QueryError {
                kind: QueryErrorKind::Forbidden,
                target: target(context, None, None),
                message: text.clone(),
            });
        }
        let in_scope = |namespace: &str| match scope {
            ReadScope::All => true,
            ReadScope::One(one) => one == namespace,
        };
        let visible = |namespace: &str| {
            in_scope(namespace) && !scenario.forbidden_namespaces.iter().any(|n| n == namespace)
        };
        let mut rows: Vec<ReleaseRow> = self
            .with_releases(context, |all, _| {
                all.iter()
                    .filter(|r| visible(&r.namespace))
                    .filter_map(row_of)
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        let mut unreadable: Vec<_> = scenario
            .unreadable
            .iter()
            .filter(|u| visible(&u.namespace))
            .cloned()
            .collect();
        unreadable.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        let mut missing: Vec<String> = scenario
            .forbidden_namespaces
            .iter()
            .filter(|n| in_scope(n))
            .cloned()
            .collect();
        missing.sort();
        let result_scope = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        snapshot(ReleaseList { rows, unreadable }, result_scope)
    }

    pub(super) fn get_release(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<QueryResult<ReleaseDetail>> {
        let result = match (self.scenario(&release.context), self.stored(release)) {
            (None, _) => QueryResult::Error(Self::unknown(release)),
            (Some(_), None) => QueryResult::Error(Self::missing(release)),
            (Some(_), Some(stored)) => match stored.detail() {
                Some(detail) => snapshot(detail, ResultScope::Complete),
                None => QueryResult::Error(Self::missing(release)),
            },
        };
        Box::pin(async move { result })
    }

    pub(super) fn get_release_diff(
        &self,
        release: &ReleaseRef,
        from: i64,
        to: i64,
    ) -> BoxFuture<QueryResult<ReleaseDiff>> {
        let result = match self.stored(release) {
            None => QueryResult::Error(Self::missing(release)),
            Some(stored) => match stored.diff(from, to) {
                Some(objects) => snapshot(ReleaseDiff { from, to, objects }, ResultScope::Complete),
                None => QueryResult::Unsupported {
                    reason: format!(
                        "the fixture holds no manifests to compare revisions {from} and {to} of {}",
                        release.name
                    ),
                },
            },
        };
        Box::pin(async move { result })
    }

    pub(super) fn release_now(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<Result<Option<ReleaseRow>, QueryError>> {
        let result = match self.scenario(&release.context) {
            None => Err(Self::unknown(release)),
            Some(_) => Ok(self.stored(release).and_then(|s| row_of(&s))),
        };
        Box::pin(async move { result })
    }

    pub(super) fn release_plan_changes(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<PlanChanges, QueryError>> {
        let result = self.plan_changes(release, op);
        Box::pin(async move { result })
    }

    fn plan_changes(&self, release: &ReleaseRef, op: HelmOp) -> Result<PlanChanges, QueryError> {
        let stored = self.stored(release).ok_or_else(|| Self::missing(release))?;
        let current = stored.revisions.first().map_or(0, |r| r.revision);
        let planned = match op {
            HelmOp::Rollback { to } => {
                let diff = stored.diff(current, to).ok_or_else(|| {
                    error(
                        release,
                        QueryErrorKind::Other,
                        format!(
                            "the fixture holds no manifests to compare revisions {current} and {to}"
                        ),
                    )
                })?;
                let changed: Vec<ObjectKey> = diff
                    .iter()
                    .filter(|c| c.change != ChangeKind::Unchanged)
                    .map(key_of)
                    .collect();
                let total = u32::try_from(stored.objects.len()).unwrap_or(u32::MAX);
                let moved = u32::try_from(changed.len()).unwrap_or(u32::MAX);
                PlanChanges::Rollback {
                    unchanged: total.saturating_sub(moved),
                    changed,
                }
            }
            HelmOp::Uninstall => PlanChanges::Uninstall {
                objects: stored
                    .objects
                    .iter()
                    .filter(|o| !stored.kept.contains(o))
                    .cloned()
                    .collect(),
                kept: stored.kept.clone(),
                revisions: u32::try_from(stored.revisions.len()).unwrap_or(u32::MAX),
            },
        };
        self.maybe_move(release);
        Ok(planned)
    }

    /// The mock's "revision moved": once per release, a newer revision appears.
    fn maybe_move(&self, release: &ReleaseRef) {
        let wanted = self
            .scenario(&release.context)
            .is_some_and(|s| s.move_on_prepare);
        if !wanted {
            return;
        }
        self.with_releases(&release.context, |all, moved| {
            if !moved.insert(release.clone()) {
                return;
            }
            if let Some(stored) = all.iter_mut().find(|r| r.matches(release))
                && let Some(newest) = stored.revisions.first().cloned()
            {
                let mut next = newest.clone();
                next.revision += 1;
                next.status = ReleaseStatus::Deployed;
                "7.0.1".clone_into(&mut next.chart_version);
                "7.0.1".clone_into(&mut next.app_version);
                "Upgrade complete".clone_into(&mut next.description);
                next.updated = Some(fixture_epoch());
                if let Some(first) = stored.revisions.first_mut() {
                    first.status = ReleaseStatus::Superseded;
                }
                stored.revisions.insert(0, next);
                stored.pods_failing = Some(0);
            }
        });
    }

    pub(super) fn values_permission(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<Result<RevealPermission, QueryError>> {
        let result = match self.scenario(&release.context) {
            None => Err(Self::unknown(release)),
            Some(s) => Ok(match &s.values_denied {
                Some(reason) => RevealPermission::Denied {
                    reason: reason.clone(),
                },
                None => RevealPermission::Allowed,
            }),
        };
        Box::pin(async move { result })
    }

    pub(super) fn read_values(
        &self,
        release: &ReleaseRef,
        revision: i64,
    ) -> BoxFuture<Result<SecretValue, QueryError>> {
        let result = self
            .stored(release)
            .ok_or_else(|| Self::missing(release))
            .and_then(|stored| match stored.revision(revision) {
                Some(r) if r.readable => Ok(SecretValue::new(r.values.clone().into_bytes())),
                Some(_) => Err(error(
                    release,
                    QueryErrorKind::Conflict,
                    format!("revision {revision} could not be read"),
                )),
                None => Err(error(
                    release,
                    QueryErrorKind::Conflict,
                    format!("revision {revision} is not stored"),
                )),
            });
        Box::pin(async move { result })
    }

    /// What `helm_info` answers: `helm` is one binary for the whole app, so this is not per
    /// context. Tests change it with `FixtureBackend::set_helm_availability`.
    pub(super) fn helm_info(&self) -> BoxFuture<Result<HelmInfo, HelmBlock>> {
        let availability = self
            .helm
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let result = match availability {
            HelmAvailability::Missing(hint) => Err(HelmBlock::NoHelm { install_hint: hint }),
            HelmAvailability::OnPath => Ok(HelmInfo {
                path: "/usr/local/bin/helm".to_owned(),
                major: 3,
                version: "v3.19.0".to_owned(),
            }),
        };
        Box::pin(async move { result })
    }

    pub(super) fn set_helm(&self, availability: HelmAvailability) {
        *self.helm.lock().unwrap_or_else(PoisonError::into_inner) = availability;
    }

    pub(super) fn helm_dry_run(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<String, QueryError>> {
        let result = match self.scenario(&release.context).map(|s| &s.run) {
            None => Err(Self::unknown(release)),
            Some(HelmRun::DryRunRefused(text)) => {
                Err(error(release, QueryErrorKind::Refused, text.clone()))
            }
            Some(HelmRun::Succeed | HelmRun::Fail(_)) => Ok(match op {
                HelmOp::Rollback { to } => {
                    format!(
                        "Helm accepts a rollback of {} to revision {to}",
                        release.name
                    )
                }
                HelmOp::Uninstall => format!("Helm accepts an uninstall of {}", release.name),
            }),
        };
        Box::pin(async move { result })
    }

    pub(super) fn helm_run(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<String, QueryError>> {
        let result = self.run_helm(release, op);
        Box::pin(async move { result })
    }

    fn run_helm(&self, release: &ReleaseRef, op: HelmOp) -> Result<String, QueryError> {
        let behavior = self
            .scenario(&release.context)
            .map(|s| s.run.clone())
            .ok_or_else(|| Self::unknown(release))?;
        if let HelmRun::DryRunRefused(text) = &behavior {
            return Err(error(release, QueryErrorKind::Refused, text.clone()));
        }
        let outcome = self
            .with_releases(&release.context, |all, _| {
                let at = all.iter().position(|r| r.matches(release))?;
                match op {
                    HelmOp::Uninstall => {
                        all.remove(at);
                        Some(Ok(()))
                    }
                    HelmOp::Rollback { to } => all
                        .get_mut(at)
                        .map(|stored| roll_back(stored, to, &behavior)),
                }
            })
            .flatten()
            .ok_or_else(|| Self::missing(release))?;
        outcome.map(|()| "done".to_owned()).map_err(|text| {
            error(
                release,
                QueryErrorKind::Other,
                format!("helm exited with code 1. {text}"),
            )
        })
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the shape of the ClusterBackend method this one stands for"
    )]
    pub(super) fn watch_topology_inputs(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<TopologyInputs>,
    ) -> crate::backend::BoxFuture {
        let namespace = match &scope {
            ReadScope::All => None,
            ReadScope::One(ns) => Some(ns.clone()),
        };
        let steps = self
            .scenario(&context)
            .map_or_else(Vec::new, |s| s.topology.clone());
        let target = Target {
            context,
            namespace: namespace.clone(),
            kind: "Topology".to_owned(),
            name: None,
        };
        if steps.is_empty() {
            return Box::pin(async move {
                sink.unsupported("the fixture has no script for topology".to_owned());
                std::future::pending::<()>().await;
            });
        }
        run(steps, target, sink, move |rows| match &namespace {
            None => rows,
            Some(ns) => rows.into_iter().map(|r| inputs_of(r, ns)).collect(),
        })
    }
}

/// What the topology watches of one namespace list.
fn inputs_of(mut inputs: TopologyInputs, ns: &str) -> TopologyInputs {
    inputs.ingresses.retain(|r| r.namespace == ns);
    inputs.services.retain(|r| r.namespace == ns);
    inputs.workloads.retain(|r| r.namespace == ns);
    inputs.endpoints.retain(|r| r.namespace == ns);
    inputs
}

/// A rollback in the fixture: a new revision copied from `to`, or a `failed` one.
fn roll_back(stored: &mut StoredRelease, to: i64, behavior: &HelmRun) -> Result<(), String> {
    let Some(target) = stored.revision(to).cloned() else {
        return Err(format!("Error: release has no revision {to}"));
    };
    let current = stored.revisions.first().map_or(0, |r| r.revision);
    let mut next = target;
    next.revision = current + 1;
    next.description = format!("Rollback to {to}");
    next.updated = Some(fixture_epoch());
    let mut failure = None;
    if let HelmRun::Fail(text) = behavior {
        next.status = ReleaseStatus::Failed;
        failure = Some(text.clone());
    } else {
        next.status = ReleaseStatus::Deployed;
        stored.pods_failing = Some(0);
        if let Some(first) = stored.revisions.first_mut() {
            first.status = ReleaseStatus::Superseded;
        }
        if let Some(diff) = stored.diff(current, to) {
            stored.diffs.insert((current, current + 1), diff);
        }
    }
    stored.revisions.insert(0, next);
    failure.map_or(Ok(()), Err)
}
