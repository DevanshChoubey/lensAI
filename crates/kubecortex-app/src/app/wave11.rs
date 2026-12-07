//! What the operator screens of Waves 10 and 11 read, and when the reads open and close.
//!
//! The same rule as [`super::wave4`] keeps them honest (rule D4): every frame
//! [`Running::sync_wave11`] compares what the shown screen needs with what is open. Leaving the
//! screens, switching context or changing the namespace scope closes the old watches and reads
//! and opens new ones. A context switch drops the whole state (`open_context`).
//!
//! - Delivery: the Argo CD, Flux and rollouts watches of `Api::watch_*`, opened per screen (the
//!   Delivery home opens all three for its attention list), and the presence read, asked once
//!   per context and again with F5 or Look again.
//! - Details: one read of the object whose pane is open, asked again when its resource version
//!   changes.
//! - Scaling and External Secrets: snapshots read when their screens open, every 30 seconds and
//!   with F5. The scaling home is `kubecortex_core::scaling_home` of each new answer (rule C5).

use super::Running;
use super::rereading::{Stash, read_at};
use super::wave4::{Opened, Read};
use crate::confirm::{BulkItem, BulkOpen, OpsEnd, OpsOpen, OpsPrep, OpsStart, SyncChoice};
use crate::screens::ops::{
    Detail, DetailKey, FLUX_KINDS, Listing, OpsAsk, OpsFeed, OpsRequest, SNAPSHOT_EVERY, Snap,
};
use crate::shell::{OpsScreen, Screen};
use egui::Context;
use kubecortex_api::{Api, MappedWatch};
use kubecortex_core::esync::EsyncState;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ContextId, CustomObject, FluxDetail, FluxResourceKind, FluxRow,
    NamespaceScope, OperatorStatus, ProtectKind, QueryResult, RefreshKind, RolloutAction,
    RolloutDetail, RolloutRow, ScalingHome, ScalingInputs, SyncOptions, WorkloadRef,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

type Rows<T> = MappedWatch<CustomObject, T>;

mod owned;
#[cfg(test)]
mod tests;

/// A snapshot read with when it started and when it is next due.
struct Snapshot<T> {
    read: Read<QueryResult<T>>,
    started: Option<SystemTime>,
    next: Option<SystemTime>,
    /// Set by a refresh until its read answers: when the answer on screen was read (Wave 18).
    again: Option<SystemTime>,
}

impl<T> Default for Snapshot<T> {
    fn default() -> Self {
        Self {
            read: Read::default(),
            started: None,
            next: None,
            again: None,
        }
    }
}

impl<T> Snapshot<T> {
    /// Polls; asks again with `ask` when due. True when a new answer arrived.
    fn step(
        &mut self,
        egui: &Context,
        now: SystemTime,
        ask: impl FnOnce() -> kubecortex_api::Ticket<QueryResult<T>>,
    ) -> bool {
        let reading = self.read.ticket.is_some();
        self.read.poll();
        let answered = reading && self.read.ticket.is_none();
        if answered {
            self.again = None;
        }
        let due = self.next.is_none_or(|next| now >= next);
        if self.read.ticket.is_none() && due {
            self.read.ticket = Some(ask());
            self.started.get_or_insert(now);
            self.next = Some(now + SNAPSHOT_EVERY);
        }
        if let Some(next) = self.next {
            let wait = next.duration_since(now).unwrap_or_default();
            egui.request_repaint_after(wait.max(Duration::from_millis(100)));
        }
        answered
    }

    /// Reads again at once, keeping the answer on screen and saying so.
    fn refresh(&mut self, now: SystemTime) {
        self.next = None;
        let was = self
            .read
            .result
            .as_ref()
            .and_then(|result| read_at(result, now));
        self.again = self.again.or(was);
    }

    fn feed(&self) -> Snap<'_, T> {
        Snap {
            result: self.read.result.as_ref(),
            started: self.started,
            reading_again: self.again,
        }
    }
}

/// Everything the operator screens read, and the handles behind it.
#[derive(Default)]
pub(super) struct Wave11 {
    presence: Read<QueryResult<Vec<OperatorStatus>>>,
    presence_asked: bool,
    argo: Option<Opened<Rows<ArgoAppRow>>>,
    flux: Vec<(FluxResourceKind, Opened<Rows<FluxRow>>)>,
    rollouts: Option<Opened<Rows<RolloutRow>>>,
    /// The rows each list showed before a refresh restarted its watch, until the new one
    /// answers (Wave 18).
    kept: Kept,
    argo_detail: Option<(DetailKey, Read<QueryResult<ArgoAppDetail>>)>,
    flux_detail: Option<(DetailKey, Read<QueryResult<FluxDetail>>)>,
    rollout_detail: Option<(DetailKey, Read<QueryResult<RolloutDetail>>)>,
    scaling: Snapshot<ScalingInputs>,
    home: Option<ScalingHome>,
    esync: Snapshot<EsyncState>,
    esync_scope: Option<NamespaceScope>,
    /// The watches' latest answers, taken once a frame in [`Wave11::sync`].
    latest: Latest11,
    /// Wave 29: `ApplicationSets`, `AppProjects` and the Flux sources.
    w29: super::wave29::Wave29,
    /// Wave 30: what the application page's Tree and Changes read in its destination namespace.
    owned: owned::Owned,
}

/// The rows of the lists a refresh restarted.
#[derive(Default)]
struct Kept {
    argo: Stash<ArgoAppRow>,
    flux: Vec<(FluxResourceKind, Stash<FluxRow>)>,
    rollouts: Stash<RolloutRow>,
}

/// A watch's answer to show: the latest, or the rows kept for a refresh with when they were read.
type Held<T> = (Arc<QueryResult<Vec<T>>>, Option<SystemTime>);

type Answer<T> = Option<Held<T>>;

/// One Flux kind's answer, when its watch started.
type FluxLatest = (FluxResourceKind, Answer<FluxRow>, SystemTime);

/// The answer to show for a watch with `latest`, and forgets the kept rows once it has one.
fn answer<T>(latest: Option<Arc<QueryResult<Vec<T>>>>, kept: &mut Stash<T>) -> Answer<T> {
    if latest.is_some() {
        kept.clear();
        return latest.map(|result| (result, None));
    }
    kept.kept().map(|(result, at)| (result, Some(at)))
}

/// The watches' latest answers, held for the frame so the feed can borrow them.
#[derive(Default)]
pub(super) struct Latest11 {
    argo: Answer<ArgoAppRow>,
    flux: Vec<FluxLatest>,
    rollouts: Answer<RolloutRow>,
}

/// Which watches a screen needs: Argo CD, Flux, rollouts.
fn wants(screen: Screen) -> (bool, bool, bool) {
    let Screen::Ops(screen) = screen else {
        return (false, false, false);
    };
    match screen {
        OpsScreen::DeliveryHome => (true, true, true),
        // Wave 29: the GitOps applications list shows Flux Kustomizations and HelmReleases too.
        OpsScreen::ArgoApps => (true, true, false),
        OpsScreen::Flux => (false, true, false),
        OpsScreen::Rollouts => (false, false, true),
        OpsScreen::ScalingHome
        | OpsScreen::Keda
        | OpsScreen::Vpa
        | OpsScreen::Karpenter
        | OpsScreen::SecretSync => (false, false, false),
    }
}

/// One watch's answer as an operator screen sees it.
fn listing<T>(shown: Option<&Held<T>>, started: SystemTime) -> Listing<'_, T> {
    Listing {
        result: shown.map(|(result, _)| &**result),
        started: Some(started),
        reading_again: shown.and_then(|(_, again)| *again),
    }
}

fn detail<T>(slot: Option<&(DetailKey, Read<QueryResult<T>>)>) -> Option<Detail<'_, T>> {
    slot.map(|(key, read)| Detail {
        key,
        result: read.result.as_ref(),
    })
}

impl Wave11 {
    /// Makes the snapshots due now and asks the presence again (F5, Refresh, Look again).
    ///
    /// The watches are opened again by the next sync; the rows they showed stay on screen,
    /// marked as read earlier, until the new ones answer (Wave 18).
    pub(super) fn refresh(&mut self, now: SystemTime) {
        if let Some(o) = self.argo.take() {
            self.kept.argo.hold(o.watch.latest(), now);
        }
        for (kind, o) in self.flux.drain(..) {
            let at = self.kept.flux.iter().position(|(of, _)| *of == kind);
            let slot = if let Some(at) = at {
                at
            } else {
                self.kept.flux.push((kind, Stash::default()));
                self.kept.flux.len().saturating_sub(1)
            };
            if let Some((_, stash)) = self.kept.flux.get_mut(slot) {
                stash.hold(o.watch.latest(), now);
            }
        }
        if let Some(o) = self.rollouts.take() {
            self.kept.rollouts.hold(o.watch.latest(), now);
        }
        self.scaling.refresh(now);
        self.esync.refresh(now);
        self.w29.refresh();
        self.owned.clear();
        self.presence_asked = false;
    }

    /// The answers of the open watches: the latest, or what a refresh kept until it answers.
    fn read_latest(&mut self) -> Latest11 {
        let kept = &mut self.kept;
        let flux = self
            .flux
            .iter()
            .map(|(kind, o)| {
                let stash = match kept.flux.iter().position(|(of, _)| of == kind) {
                    Some(at) => kept.flux.get_mut(at),
                    None => None,
                };
                let shown = match stash {
                    Some((_, stash)) => answer(o.watch.latest(), stash),
                    None => o.watch.latest().map(|result| (result, None)),
                };
                (*kind, shown, o.started)
            })
            .collect();
        Latest11 {
            argo: match &self.argo {
                Some(o) => answer(o.watch.latest(), &mut kept.argo),
                None => kept.argo.kept().map(|(r, at)| (r, Some(at))),
            },
            flux,
            rollouts: match &self.rollouts {
                Some(o) => answer(o.watch.latest(), &mut kept.rollouts),
                None => kept.rollouts.kept().map(|(r, at)| (r, Some(at))),
            },
        }
    }

    /// The feed of this frame; `None` unless an operator screen is shown.
    pub(super) fn feeds<'a>(
        &'a self,
        screen: Screen,
        api: &'a Api,
        current: Option<&'a ContextId>,
    ) -> Option<OpsFeed<'a>> {
        let Screen::Ops(_) = screen else {
            return None;
        };
        let latest = &self.latest;
        Some(OpsFeed {
            presence: self.presence.result.as_ref(),
            argo: self
                .argo
                .as_ref()
                .map(|o| listing(latest.argo.as_ref(), o.started)),
            flux: latest
                .flux
                .iter()
                .map(|(kind, shown, started)| (*kind, listing(shown.as_ref(), *started)))
                .collect(),
            rollouts: self
                .rollouts
                .as_ref()
                .map(|o| listing(latest.rollouts.as_ref(), o.started)),
            argo_detail: detail(self.argo_detail.as_ref()),
            flux_detail: detail(self.flux_detail.as_ref()),
            rollout_detail: detail(self.rollout_detail.as_ref()),
            scaling: matches!(
                screen,
                Screen::Ops(
                    OpsScreen::ScalingHome
                        | OpsScreen::Keda
                        | OpsScreen::Vpa
                        | OpsScreen::Karpenter
                )
            )
            .then(|| self.scaling.feed()),
            scaling_home: self.home.as_ref(),
            esync: matches!(screen, Screen::Ops(OpsScreen::SecretSync)).then(|| self.esync.feed()),
            api: current.map(|context| (api, context)),
            argo_sets: self.w29.sets(),
            argo_projects: self.w29.projects(),
            flux_sources: self.w29.sources(),
            owned: self.owned.feed(),
        })
    }

    /// Reads the detail of `key` unless it is the one already read.
    fn want_detail(&mut self, api: &Api, context: &ContextId, key: DetailKey) {
        match &key {
            DetailKey::Argo {
                namespace, name, ..
            } => {
                if self.argo_detail.as_ref().is_none_or(|(k, _)| *k != key) {
                    let ticket = api.get_argo_app(context, namespace, name);
                    self.argo_detail = Some((
                        key,
                        Read {
                            ticket: Some(ticket),
                            result: None,
                        },
                    ));
                }
            }
            DetailKey::Flux {
                kind,
                namespace,
                name,
                ..
            } => {
                if self.flux_detail.as_ref().is_none_or(|(k, _)| *k != key) {
                    let ticket = api.get_flux(context, *kind, namespace, name);
                    self.flux_detail = Some((
                        key,
                        Read {
                            ticket: Some(ticket),
                            result: None,
                        },
                    ));
                }
            }
            DetailKey::Rollout {
                namespace, name, ..
            } => {
                if self.rollout_detail.as_ref().is_none_or(|(k, _)| *k != key) {
                    let ticket = api.get_rollout(context, namespace, name);
                    self.rollout_detail = Some((
                        key,
                        Read {
                            ticket: Some(ticket),
                            result: None,
                        },
                    ));
                }
            }
        }
    }

    /// Polls the open detail reads and closes those whose screen is not shown; the
    /// application page's owned-object reads follow the Argo CD screen.
    fn poll_details(&mut self, (argo, flux, rollouts): (bool, bool, bool)) {
        if let Some((_, read)) = &mut self.argo_detail {
            read.poll();
        }
        if let Some((_, read)) = &mut self.flux_detail {
            read.poll();
        }
        if let Some((_, read)) = &mut self.rollout_detail {
            read.poll();
        }
        if !argo {
            self.argo_detail = None;
            self.owned.clear();
        }
        self.owned.sync();
        if !flux {
            self.flux_detail = None;
        }
        if !rollouts {
            self.rollout_detail = None;
        }
    }

    fn sync(
        &mut self,
        api: &Api,
        egui: &Context,
        context: &ContextId,
        run: (Screen, &NamespaceScope, SystemTime),
    ) {
        let (screen, scope, now) = run;
        let (argo, flux, rollouts) = wants(screen);
        let on_ops = matches!(screen, Screen::Ops(_));
        if on_ops && !self.presence_asked {
            self.presence.ticket = Some(api.operator_presence(context));
            self.presence_asked = true;
        }
        self.presence.poll();
        if !argo || self.argo.as_ref().is_some_and(|o| o.scope != *scope) {
            self.argo = None;
            self.kept.argo.clear();
        }
        if argo && self.argo.is_none() {
            self.argo = Some(Opened {
                watch: api.watch_argo_apps(context, scope.clone()),
                scope: scope.clone(),
                started: now,
            });
        }
        if !flux || self.flux.iter().any(|(_, o)| o.scope != *scope) {
            self.flux.clear();
            self.kept.flux.clear();
        }
        if flux && self.flux.is_empty() {
            self.flux = FLUX_KINDS
                .iter()
                .map(|kind| {
                    (
                        *kind,
                        Opened {
                            watch: api.watch_flux(context, *kind, scope.clone()),
                            scope: scope.clone(),
                            started: now,
                        },
                    )
                })
                .collect();
        }
        if !rollouts || self.rollouts.as_ref().is_some_and(|o| o.scope != *scope) {
            self.rollouts = None;
            self.kept.rollouts.clear();
        }
        if rollouts && self.rollouts.is_none() {
            self.rollouts = Some(Opened {
                watch: api.watch_rollouts(context, scope.clone()),
                scope: scope.clone(),
                started: now,
            });
        }
        let waits = [
            self.argo.as_ref().and_then(|o| o.watch.next_change_in()),
            self.rollouts
                .as_ref()
                .and_then(|o| o.watch.next_change_in()),
        ];
        for wait in waits.into_iter().flatten() {
            egui.request_repaint_after(wait);
        }
        self.poll_details((argo, flux, rollouts));
        self.sync_snapshots(api, egui, context, run);
        self.w29.sync(api, context, run);
        self.latest = self.read_latest();
    }

    /// The scaling and External Secrets snapshots: read while their screens are shown.
    fn sync_snapshots(
        &mut self,
        api: &Api,
        egui: &Context,
        context: &ContextId,
        (screen, scope, now): (Screen, &NamespaceScope, SystemTime),
    ) {
        let scaling = matches!(
            screen,
            Screen::Ops(
                OpsScreen::ScalingHome | OpsScreen::Keda | OpsScreen::Vpa | OpsScreen::Karpenter
            )
        );
        if scaling {
            if self.scaling.step(egui, now, || api.scaling_inputs(context)) {
                self.home = match &self.scaling.read.result {
                    Some(QueryResult::Value(snapshot)) => {
                        Some(kubecortex_core::scaling_home(&snapshot.value))
                    }
                    Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
                };
            }
        } else {
            self.scaling = Snapshot::default();
            self.home = None;
        }
        let esync = matches!(screen, Screen::Ops(OpsScreen::SecretSync));
        if !esync || self.esync_scope.as_ref() != Some(scope) {
            self.esync = Snapshot::default();
            self.esync_scope = esync.then(|| scope.clone());
        }
        if esync {
            self.esync
                .step(egui, now, || api.esync(context, scope.clone()));
        }
    }

    /// The scaling snapshot the screens showed, which a scaling write is bound to.
    fn shown_scaling(&self) -> Option<&ScalingInputs> {
        match &self.scaling.read.result {
            Some(QueryResult::Value(snapshot)) => Some(&snapshot.value),
            Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
        }
    }

    /// The External Secrets view the screen showed.
    fn shown_esync(&self) -> Option<&kubecortex_core::esync::EsyncView> {
        match &self.esync.read.result {
            Some(QueryResult::Value(snapshot)) => match &snapshot.value {
                EsyncState::Installed(view) => Some(view),
                EsyncState::NotInstalled { .. }
                | EsyncState::NotReadable { .. }
                | EsyncState::UnsupportedVersion { .. } => None,
            },
            Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
        }
    }
}

/// What the dialog opens on when the screen's snapshot is gone.
/// What a confirmation names: verb, namespace, kind, name.
type Named = (String, Option<String>, String, String);

/// What a scaling or External Secrets prepare answers.
type PatchPrep = Result<kubecortex_api::MergePatchPlan, kubecortex_core::QueryError>;

fn at(verb: &str, namespace: Option<String>, kind: &str, name: String) -> Named {
    (verb.to_owned(), namespace, kind.to_owned(), name)
}

const NOT_SHOWN: &str =
    "The snapshot this was asked from is no longer on screen. Read it again with F5.";

impl Running {
    /// Opens and drops the operator watches and reads to match the shown screen, the scope and
    /// the open context, and polls them. Called at the start of every frame.
    pub(super) fn sync_wave11(&mut self, egui: &Context) {
        let Some(context) = self.current.clone() else {
            return;
        };
        let screen = self.shell.current().screen();
        let now = self.clock.now();
        self.w11
            .sync(&self.api, egui, &context, (screen, &self.scope, now));
    }

    /// How the operator dialog ended: a write that went through reads the snapshots again.
    pub(super) fn ops_step(&mut self) {
        if let Some(OpsEnd::Done) = self.confirm.take_ops_end() {
            self.w11.refresh(self.clock.now());
            self.w24.change_done();
        }
    }

    /// Takes a request of an operator screen.
    pub(super) fn ops_request(&mut self, request: OpsRequest) -> bool {
        let Some(context) = self.current.clone() else {
            return false;
        };
        match request {
            OpsRequest::Refresh => {
                self.w11.refresh(self.clock.now());
                true
            }
            OpsRequest::Read(key) => {
                self.w11.want_detail(&self.api, &context, key);
                false
            }
            OpsRequest::Owned(namespace) => {
                let now = self.clock.now();
                self.w11.owned.want(&self.api, &context, &namespace, now);
                false
            }
            OpsRequest::Confirm(ask) => {
                let open = self.ops_open(context, ask);
                self.confirm.request_ops(open);
                true
            }
            OpsRequest::SyncMany(apps) => {
                let tickets =
                    self.api
                        .prepare_argo_sync_many(&context, &apps, SyncOptions::default());
                // The Api answers in the order asked; each ticket keeps its own namespace.
                let items = apps
                    .into_iter()
                    .zip(tickets)
                    .map(|((namespace, name), (_, prep))| BulkItem {
                        namespace,
                        name,
                        prep,
                    })
                    .collect();
                self.confirm.request_bulk(BulkOpen { context, items });
                true
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm per request the Delivery screens can ask for"
    )]
    fn ops_open(&self, context: ContextId, ask: OpsAsk) -> OpsOpen {
        let api = &self.api;
        let mut warnings = Vec::new();
        let ((verb, namespace, kind, name), start) = match ask {
            OpsAsk::ArgoSync { namespace, name } => {
                let t = api.prepare_argo_sync(&context, &namespace, &name, SyncOptions::default());
                (
                    at("Sync application", Some(namespace), "Application", name),
                    OpsStart::Sync(SyncChoice::default(), OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::ArgoSyncSelected {
                namespace,
                name,
                resources,
            } => {
                let t = api.prepare_argo_sync_selected(
                    &context,
                    (&namespace, &name),
                    SyncOptions::default(),
                    resources.clone(),
                );
                let choice = SyncChoice {
                    options: SyncOptions::default(),
                    resources,
                };
                (
                    at("Sync resources", Some(namespace), "Application", name),
                    OpsStart::Sync(choice, OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::ArgoRefresh {
                namespace,
                name,
                hard,
            } => {
                let kind = if hard {
                    RefreshKind::Hard
                } else {
                    RefreshKind::Normal
                };
                let t = api.prepare_argo_refresh(&context, &namespace, &name, kind);
                let verb = if hard { "Hard refresh" } else { "Refresh" };
                (
                    at(verb, Some(namespace), "Application", name),
                    OpsStart::Prepared(OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::ArgoTerminate { namespace, name } => {
                let t = api.prepare_argo_terminate(&context, &namespace, &name);
                (
                    at("Terminate operation", Some(namespace), "Application", name),
                    OpsStart::Prepared(OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::ArgoAutoSync {
                namespace,
                name,
                on,
            } => {
                let t = api.prepare_argo_auto_sync(&context, &namespace, &name, on);
                let verb = if on {
                    "Enable auto-sync"
                } else {
                    "Suspend auto-sync"
                };
                (
                    at(verb, Some(namespace), "Application", name),
                    OpsStart::Prepared(OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::ArgoRollback {
                namespace,
                name,
                id,
            } => {
                let t = api.prepare_argo_rollback(&context, (&namespace, &name), id, false);
                (
                    at(
                        "Roll back application",
                        Some(namespace),
                        "Application",
                        name,
                    ),
                    OpsStart::Prepared(OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::FluxReconcile {
                kind,
                namespace,
                name,
            } => {
                let t = api.prepare_flux_reconcile(&context, kind, &namespace, &name);
                (
                    at("Reconcile", Some(namespace), kind.kind_name(), name),
                    OpsStart::Prepared(OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::RolloutPromote { namespace, name } => {
                let t = api.prepare_rollout(&context, &namespace, &name, RolloutAction::Promote);
                (
                    at("Promote rollout", Some(namespace), "Rollout", name),
                    OpsStart::Prepared(OpsPrep::Delivery(t)),
                )
            }
            OpsAsk::PinReplicas { workload, current } => self.pin_start(workload, current),
            OpsAsk::KedaPause {
                namespace,
                name,
                pause,
            } => self.keda_start(&context, namespace, name, pause),
            OpsAsk::Protect { what, name, on } => self.protect_start(&context, what, name, on),
            OpsAsk::ForceRefresh { namespace, name } => {
                self.force_start(&context, namespace, name, &mut warnings)
            }
        };
        OpsOpen {
            context,
            verb,
            namespace,
            kind,
            name,
            warnings,
            start,
        }
    }

    /// A scaling patch prepared against the snapshot on screen, or refused without one.
    fn patch(
        &self,
        make: impl FnOnce(&ScalingInputs) -> kubecortex_api::Ticket<PatchPrep>,
    ) -> OpsStart {
        self.w11.shown_scaling().map_or_else(
            || OpsStart::Refused(NOT_SHOWN.to_owned()),
            |s| OpsStart::Prepared(OpsPrep::Patch(make(s))),
        )
    }

    fn pin_start(&self, workload: WorkloadRef, current: u32) -> (Named, OpsStart) {
        let target = at(
            "Pin replicas",
            Some(workload.namespace.clone()),
            workload.kind.kind_name(),
            workload.name.clone(),
        );
        let start = self.w11.shown_scaling().map_or_else(
            || OpsStart::Refused(NOT_SHOWN.to_owned()),
            |s| OpsStart::Pin {
                shown: Box::new(s.clone()),
                workload,
                current,
            },
        );
        (target, start)
    }

    fn keda_start(
        &self,
        context: &ContextId,
        namespace: String,
        name: String,
        pause: bool,
    ) -> (Named, OpsStart) {
        let verb = if pause {
            "Pause ScaledObject"
        } else {
            "Resume ScaledObject"
        };
        let start = self.patch(|s| {
            self.api
                .prepare_pause_scaled_object(context, s, &namespace, &name, pause)
        });
        (at(verb, Some(namespace), "ScaledObject", name), start)
    }

    fn protect_start(
        &self,
        context: &ContextId,
        what: ProtectKind,
        name: String,
        on: bool,
    ) -> (Named, OpsStart) {
        let verb = if on {
            "Protect from disruption"
        } else {
            "Allow disruption"
        };
        let kind = match what {
            ProtectKind::Node => "Node",
            ProtectKind::Pod => "Pod",
            ProtectKind::NodeClaim => "NodeClaim",
        };
        let start = self.patch(|s| self.api.prepare_protect(context, s, what, &name, on));
        (at(verb, None, kind, name), start)
    }

    fn force_start(
        &self,
        context: &ContextId,
        namespace: String,
        name: String,
        warnings: &mut Vec<String>,
    ) -> (Named, OpsStart) {
        let api = &self.api;
        let start = match self
            .w11
            .shown_esync()
            .map(|v| api.force_sync_of(v, &namespace, &name))
        {
            None => OpsStart::Refused(NOT_SHOWN.to_owned()),
            Some(Err(kubecortex_core::esync::ForceSyncRefused::NotFound)) => OpsStart::Refused(
                format!("{namespace}/{name} is not in the External Secrets snapshot on screen."),
            ),
            Some(Ok(force)) => {
                warnings.clone_from(&force.warnings);
                OpsStart::Prepared(OpsPrep::Patch(api.prepare_force_sync(context, &force)))
            }
        };
        (
            at("Force refresh", Some(namespace), "ExternalSecret", name),
            start,
        )
    }
}
