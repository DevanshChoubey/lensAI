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
//!   with F5. The scaling home is `lensai_core::scaling_home` of each new answer (rule C5).

use super::Running;
use super::wave4::{Opened, Read};
use crate::confirm::{BulkItem, BulkOpen, OpsEnd, OpsOpen, OpsPrep, OpsStart};
use crate::screens::ops::{
    Detail, DetailKey, FLUX_KINDS, Listing, OpsAsk, OpsFeed, OpsRequest, SNAPSHOT_EVERY, Snap,
};
use crate::shell::{OpsScreen, Screen};
use egui::Context;
use lensai_api::{Api, MappedWatch};
use lensai_core::esync::EsyncState;
use lensai_core::{
    ArgoAppDetail, ArgoAppRow, ContextId, CustomObject, FluxDetail, FluxResourceKind, FluxRow,
    NamespaceScope, OperatorStatus, ProtectKind, QueryResult, RolloutAction, RolloutDetail,
    RolloutRow, ScalingHome, ScalingInputs, SyncOptions, WorkloadRef,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

type Rows<T> = MappedWatch<CustomObject, T>;

/// A snapshot read with when it started and when it is next due.
struct Snapshot<T> {
    read: Read<QueryResult<T>>,
    started: Option<SystemTime>,
    next: Option<SystemTime>,
}

impl<T> Default for Snapshot<T> {
    fn default() -> Self {
        Self {
            read: Read::default(),
            started: None,
            next: None,
        }
    }
}

impl<T> Snapshot<T> {
    /// Polls; asks again with `ask` when due. True when a new answer arrived.
    fn step(
        &mut self,
        egui: &Context,
        now: SystemTime,
        ask: impl FnOnce() -> lensai_api::Ticket<QueryResult<T>>,
    ) -> bool {
        let reading = self.read.ticket.is_some();
        self.read.poll();
        let answered = reading && self.read.ticket.is_none();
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

    fn feed(&self) -> Snap<'_, T> {
        Snap {
            result: self.read.result.as_ref(),
            started: self.started,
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
    argo_detail: Option<(DetailKey, Read<QueryResult<ArgoAppDetail>>)>,
    flux_detail: Option<(DetailKey, Read<QueryResult<FluxDetail>>)>,
    rollout_detail: Option<(DetailKey, Read<QueryResult<RolloutDetail>>)>,
    scaling: Snapshot<ScalingInputs>,
    home: Option<ScalingHome>,
    esync: Snapshot<EsyncState>,
    esync_scope: Option<NamespaceScope>,
    /// The watches' latest answers, taken once a frame in [`Wave11::sync`].
    latest: Latest11,
}

/// One Flux kind's latest answer and when its watch started.
type FluxLatest = (
    FluxResourceKind,
    Option<Arc<QueryResult<Vec<FluxRow>>>>,
    SystemTime,
);

/// The watches' latest answers, held for the frame so the feed can borrow them.
#[derive(Default)]
pub(super) struct Latest11 {
    argo: Option<Arc<QueryResult<Vec<ArgoAppRow>>>>,
    flux: Vec<FluxLatest>,
    rollouts: Option<Arc<QueryResult<Vec<RolloutRow>>>>,
}

/// Which watches a screen needs: Argo CD, Flux, rollouts.
fn wants(screen: Screen) -> (bool, bool, bool) {
    let Screen::Ops(screen) = screen else {
        return (false, false, false);
    };
    match screen {
        OpsScreen::DeliveryHome => (true, true, true),
        OpsScreen::ArgoApps => (true, false, false),
        OpsScreen::Flux => (false, true, false),
        OpsScreen::Rollouts => (false, false, true),
        OpsScreen::ScalingHome
        | OpsScreen::Keda
        | OpsScreen::Vpa
        | OpsScreen::Karpenter
        | OpsScreen::SecretSync => (false, false, false),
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
    pub(super) fn refresh(&mut self) {
        self.argo = None;
        self.flux.clear();
        self.rollouts = None;
        self.scaling.next = None;
        self.esync.next = None;
        self.presence_asked = false;
    }

    /// The latest answers of the open watches.
    fn read_latest(&self) -> Latest11 {
        Latest11 {
            argo: self.argo.as_ref().and_then(|o| o.watch.latest()),
            flux: self
                .flux
                .iter()
                .map(|(kind, o)| (*kind, o.watch.latest(), o.started))
                .collect(),
            rollouts: self.rollouts.as_ref().and_then(|o| o.watch.latest()),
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
            argo: self.argo.as_ref().map(|o| Listing {
                result: latest.argo.as_deref(),
                started: Some(o.started),
            }),
            flux: latest
                .flux
                .iter()
                .map(|(kind, result, started)| {
                    (
                        *kind,
                        Listing {
                            result: result.as_deref(),
                            started: Some(*started),
                        },
                    )
                })
                .collect(),
            rollouts: self.rollouts.as_ref().map(|o| Listing {
                result: latest.rollouts.as_deref(),
                started: Some(o.started),
            }),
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
        }
        if !flux {
            self.flux_detail = None;
        }
        if !rollouts {
            self.rollout_detail = None;
        }
        self.sync_snapshots(api, egui, context, run);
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
                        Some(lensai_core::scaling_home(&snapshot.value))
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
    fn shown_esync(&self) -> Option<&lensai_core::esync::EsyncView> {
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
type PatchPrep = Result<lensai_api::MergePatchPlan, lensai_core::QueryError>;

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
            self.w11.refresh();
        }
    }

    /// Takes a request of an operator screen.
    pub(super) fn ops_request(&mut self, request: OpsRequest) -> bool {
        let Some(context) = self.current.clone() else {
            return false;
        };
        match request {
            OpsRequest::Refresh => {
                self.w11.refresh();
                true
            }
            OpsRequest::Read(key) => {
                self.w11.want_detail(&self.api, &context, key);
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
                        .prepare_argo_sync_many(&context, &apps, SyncOptions { prune: false });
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

    fn ops_open(&self, context: ContextId, ask: OpsAsk) -> OpsOpen {
        let api = &self.api;
        let mut warnings = Vec::new();
        let ((verb, namespace, kind, name), start) = match ask {
            OpsAsk::ArgoSync { namespace, name } => {
                let t = api.prepare_argo_sync(
                    &context,
                    &namespace,
                    &name,
                    SyncOptions { prune: false },
                );
                (
                    at("Sync application", Some(namespace), "Application", name),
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
        make: impl FnOnce(&ScalingInputs) -> lensai_api::Ticket<PatchPrep>,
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
            Some(Err(lensai_core::esync::ForceSyncRefused::NotFound)) => OpsStart::Refused(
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
