//! The confirmation dialog driven through the whole app and through `Api` over `FixtureBackend`
//! (rule E4: no network, no wall clock). All data is fictional (rule E7).
//!
//! provenance: derived from `design/mock/index.html` (contract, F5: `openConfirm`, the typed
//! name on protected contexts, "Switching context or namespace cancels this confirmation") and
//! rules A4 (the confirmation names context, namespace, kind, name, effect and shows the dry run
//! first; protected contexts need the name) and A5 (a conflict is reported, never retried;
//! switching cancels). The effect sentence is `Action::effect`'s wording from
//! `docs/plans/wave-2.md`. The fixture backend's summaries are what `FixtureBackend` says, shown
//! verbatim (rule C5), so the tests check that they are shown, not that they are right.

use super::Confirmations;
use crate::app::App;
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{
    ActionBehavior, Api, BackendError, BoxFuture, ClusterBackend, FIXTURE_RESOURCE_VERSION,
    FixtureBackend, LogRequest, LogSink, Scenario, Step, WatchSink, fixture_epoch,
};
use kubecortex_core::{
    Action, ActionOutcome, Clock, ContextId, ContextInfo, DeploymentRow, DeploymentStrategy,
    DryRun, EventRow, NamespacePhase, NamespaceRow, NodeReady, NodeRow, ObjectRef, PodDetail,
    PodPhase, PodRow, QueryError, QueryErrorKind, QueryResult, ReadScope, ReadyCount, ResourceKind,
    ResultScope, RolloutState,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

/// A backend that counts the real calls and remembers the versions they carried, over
/// `FixtureBackend` (the one in kubecortex-api's tests is private to that crate).
pub(super) struct Spy {
    inner: FixtureBackend,
    executes: AtomicUsize,
    versions: Mutex<Vec<String>>,
    /// Every action `prepare` was asked about, in order.
    prepared: Mutex<Vec<Action>>,
    /// Every action `execute` was asked to run, in order.
    executed: Mutex<Vec<Action>>,
}

impl Spy {
    pub(super) fn new(actions: &ActionBehavior) -> Arc<Self> {
        Arc::new(Self {
            inner: FixtureBackend::new(vec![
                (info("lab"), scenario(actions)),
                (info("vault"), scenario(actions)),
            ]),
            executes: AtomicUsize::new(0),
            versions: Mutex::new(Vec::new()),
            prepared: Mutex::new(Vec::new()),
            executed: Mutex::new(Vec::new()),
        })
    }

    pub(super) fn prepared(&self) -> Vec<Action> {
        self.prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn executed(&self) -> Vec<Action> {
        self.executed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn executes(&self) -> usize {
        self.executes.load(Ordering::SeqCst)
    }

    pub(super) fn versions(&self) -> Vec<String> {
        self.versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl ClusterBackend for Spy {
    kubecortex_api::delegate_wave4_reads!(self, inner);
    kubecortex_api::delegate_reveal!(self, inner);
    kubecortex_api::delegate_wave5!(self, inner);
    kubecortex_api::delegate_wave6!(self, inner);

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        self.inner.list_contexts()
    }

    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        self.inner.watch_namespaces(context, sink)
    }

    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        self.inner.watch_pods(context, scope, sink)
    }

    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        self.prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(*action);
        self.inner.prepare(action, target)
    }

    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        self.executes.fetch_add(1, Ordering::SeqCst);
        self.executed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(*action);
        self.versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(resource_version.to_owned());
        self.inner.execute(action, target, resource_version)
    }

    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        self.inner.get_pod(context, namespace, name)
    }

    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        self.inner.get_yaml(target)
    }

    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        self.inner.watch_events(context, scope, involved, sink)
    }

    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        self.inner.watch_deployments(context, scope, sink)
    }

    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        self.inner.watch_nodes(context, sink)
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        self.inner.stream_logs(request, sink)
    }
}

pub(super) fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    }
}

/// One namespace `web` with one pod `api-1`; actions end as `actions` says.
fn scenario(actions: &ActionBehavior) -> Scenario {
    let pod = PodRow {
        namespace: "web".to_owned(),
        name: "api-1".to_owned(),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: Some("node-a.example.com".to_owned()),
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    };
    let namespace = NamespaceRow {
        name: "web".to_owned(),
        phase: NamespacePhase::Active,
        created: fixture_epoch().checked_sub(Duration::from_hours(48)),
    };
    Scenario {
        namespaces: vec![
            Step::Rows(vec![namespace], ResultScope::Complete),
            Step::Hang,
        ],
        pods: vec![Step::Rows(vec![pod], ResultScope::Complete), Step::Hang],
        deployments: vec![Step::Rows(vec![deployment()], ResultScope::Complete)],
        nodes: vec![Step::Rows(vec![node()], ResultScope::Complete)],
        // A budget keeps `api-1` on `node-a`, so draining it ends as `Partial`.
        drain_blocked: std::collections::BTreeMap::from([(
            "node-a.example.com".to_owned(),
            vec!["web/api-1".to_owned()],
        )]),
        actions: actions.clone(),
        ..Scenario::default()
    }
}

/// `web/api`: three of three replicas, rolled out.
fn deployment() -> DeploymentRow {
    DeploymentRow {
        namespace: "web".to_owned(),
        name: "api".to_owned(),
        desired: 3,
        ready: 3,
        updated: 3,
        available: 3,
        rollout: RolloutState::Complete,
        paused: false,
        strategy: DeploymentStrategy::Recreate,
        images: vec!["registry.example.com/api:1.0".to_owned()],
        conditions: Vec::new(),
        created: fixture_epoch().checked_sub(Duration::from_hours(48)),
    }
}

fn node() -> NodeRow {
    NodeRow {
        name: "node-a.example.com".to_owned(),
        ready: NodeReady::Ready,
        roles: Vec::new(),
        unschedulable: false,
        kubelet_version: Some("v1.34.2".to_owned()),
        internal_ip: None,
        zone: None,
        allocatable_pods: Some(110),
        allocatable_cpu_millis: None,
        allocatable_memory_bytes: None,
        taints: Vec::new(),
        pressures: Vec::new(),
        conditions: Vec::new(),
        created: fixture_epoch().checked_sub(Duration::from_hours(48)),
    }
}

/// Steps until `ready` holds, in real time but only up to a bound; it never decides the outcome.
pub(super) fn wait<S>(
    h: &mut Harness<'static, S>,
    what: &str,
    ready: impl Fn(&Harness<'static, S>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Any match counts: a production context shows the A11 reason both in the dialog and in the
/// hint that replaces Delete selected (UXW12-2).
pub(super) fn has<S>(h: &Harness<'static, S>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

type H = Harness<'static, App>;

/// The app over `spy`, with `vault` protected, 1440x900 so the Node column fits.
fn app(spy: &Arc<Spy>) -> H {
    let backend: Arc<dyn ClusterBackend> = Arc::clone(spy) as Arc<dyn ClusterBackend>;
    let app = App::new(backend, Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_protected([ContextId("vault".to_owned())]);
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .build_ui_state(
            |ui, app: &mut App| {
                if crate::test_support::ready(ui.ctx()) {
                    app.show(ui);
                }
            },
            app,
        )
}

/// Opens context `key` (Alt+1 is `lab`, Alt+2 is `vault`) and the Pods screen.
fn open_pods(spy: &Arc<Spy>, key: egui::Key) -> H {
    let mut h = app(spy);
    wait(&mut h, "the context list", |h| has(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait(&mut h, "the namespaces", |h| has(h, "Live, watching"));
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry in the sidebar")
        .click();
    wait(&mut h, "the pod", |h| has(h, "Live, watching 1 pod"));
    h
}

/// Like [`open_pods`], then selects `api-1`.
fn select_pod(spy: &Arc<Spy>, key: egui::Key) -> H {
    let mut h = open_pods(spy, key);
    crate::test_support::wait_still(&mut h, "the row api-1", |h| {
        h.query_by_label("api-1").map(|n| n.rect())
    });
    h.get_by_label("api-1").click();
    h.run_steps(2);
    assert_eq!(h.state().selected_pod(), Some(("web", "api-1")));
    h
}

/// Presses Delete on the selected pod and waits for a plan.
fn press_delete(h: &mut H) {
    h.key_press(egui::Key::Delete);
    wait(h, "the dialog", |h| has(h, "Delete pod?"));
    wait(h, "the plan", |h| !has(h, "Preparing..."));
}

fn go_is_disabled(h: &H) -> bool {
    h.get_by_label("Delete pod").accesskit_node().is_disabled()
}

/// Presses Evict on the selected pod (in the pane, or in its More menu when the pane is narrow)
/// and waits for a plan.
fn press_evict(h: &mut H) {
    // The pane slides in after the row is picked: while it moves, its width (so whether Evict
    // sits in the pane or in More) and the button's place are not final.
    crate::test_support::wait_still(h, "the pane's Evict or More", |h| {
        h.query_by_label("Evict\u{2026}")
            .or_else(|| h.query_by_label("More"))
            .map(|n| n.rect())
    });
    if h.query_by_label("Evict\u{2026}").is_none() {
        h.get_by_label("More").click();
        // The menu opens over the next frames; wait for its entry instead of counting frames.
        wait(h, "the More menu's Evict entry", |h| {
            h.query_by_label("Evict\u{2026}").is_some()
        });
    }
    h.get_by_label("Evict\u{2026}").click();
    wait(h, "the dialog", |h| has(h, "Evict pod?"));
    wait(h, "the plan", |h| !has(h, "Preparing..."));
}

#[test]
fn evict_opens_a_dialog_naming_the_target_the_effect_and_what_the_dry_run_said() {
    // provenance: derived from design/mock/index.html `CONFIRMS.evict` (verb "Evict pod", effect
    // "Eviction respects PodDisruptionBudgets. If a budget blocks it, nothing happens and you see
    // why.") and rule A4; the dry-run summary is the fixture backend's, shown verbatim (C5).
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_evict(&mut h);
    // The dry run answers after the dialog opens; wait for its line before reading the dialog.
    wait(&mut h, "the dry run", |h| {
        has(h, "the eviction of pod api-1 would be allowed")
    });
    h.get_by_label("Evict pod?");
    h.get_by_label_contains("Evicts pod api-1 in web on lab through the eviction API.");
    h.get_by_label_contains("PodDisruptionBudget can refuse it; then nothing happens");
    h.get_by_label_contains("the eviction of pod api-1 would be allowed");
    assert!(!h.get_by_label("Evict pod").accesskit_node().is_disabled());
    assert_eq!(spy.prepared(), vec![Action::EvictPod]);
    assert_eq!(spy.executes(), 0, "opening the dialog evicts nothing");
}

#[test]
fn a_refused_eviction_dry_run_shows_the_servers_reason_and_cannot_be_confirmed() {
    // derived: the mock's words ("If a budget blocks it, nothing happens and you see why") and
    // rule A4: a rejected dry run disables the button and shows the server's own reason.
    let reason = "Cannot evict pod as it would violate the pod's disruption budget.";
    let spy = Spy::new(&ActionBehavior::Reject(
        QueryErrorKind::Refused,
        reason.to_owned(),
    ));
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_evict(&mut h);
    wait(&mut h, "the dry run's refusal", |h| has(h, reason));
    h.get_by_label_contains(reason);
    assert!(h.get_by_label("Evict pod").accesskit_node().is_disabled());
    assert_eq!(spy.executes(), 0);
}

#[test]
fn confirming_an_eviction_runs_it_once_and_toasts_the_result() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_evict(&mut h);
    h.get_by_label("Evict pod").click();
    wait(&mut h, "the toast", |h| has(h, "pod api-1 was evicted"));
    assert_eq!(spy.executed(), vec![Action::EvictPod]);
}

#[test]
fn delete_on_a_selected_pod_opens_a_dialog_naming_the_target_and_the_effect() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.get_by_label("Delete pod?");
    h.get_by_label("Check the target before you confirm.");
    for (label, value) in [
        ("Context", "lab"),
        ("Namespace", "web"),
        ("Kind", "Pod"),
        ("Name", "api-1"),
    ] {
        assert!(h.get_all_by_label(label).count() >= 1, "{label} is shown");
        assert!(h.get_all_by_label(value).count() >= 1, "{value} is shown");
    }
    h.get_by_label_contains("Deletes pod api-1 in web on lab.");
    h.get_by_label("Dry run: allowed.");
    h.get_by_label_contains("pod api-1 would be deleted");
    assert!(
        !go_is_disabled(&h),
        "an unprotected, accepted plan can be confirmed"
    );
    assert_eq!(spy.executes(), 0, "opening the dialog changes nothing");
}

#[test]
fn an_accepted_delete_closes_the_dialog_and_toasts_the_backends_words_without_removing_the_row() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.get_by_label("Delete pod").click();
    wait(&mut h, "the toast", |h| has(h, "pod api-1 was deleted"));
    assert!(!has(&h, "Delete pod?"), "the dialog closed");
    assert_eq!(spy.executes(), 1);
    assert_eq!(spy.versions(), vec![FIXTURE_RESOURCE_VERSION.to_owned()]);
    // The list changes only when the watch says so (rule C5): the pod is still there.
    // derived: a row click opens its pane (owner's feedback), so the pod is named twice: its row
    // and the pane's header.
    assert_eq!(h.get_all_by_label("api-1").count(), 2);
    h.get_by_label("Live, watching 1 pod");
}

#[test]
fn a_rejected_dry_run_shows_the_reason_and_disables_the_button() {
    let reason = "pods \"api-1\" is forbidden: the user cannot delete pods in web";
    let spy = Spy::new(&ActionBehavior::Reject(
        QueryErrorKind::Forbidden,
        reason.to_owned(),
    ));
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.get_by_label_contains(reason);
    h.get_by_label_contains("the button is disabled");
    assert!(go_is_disabled(&h));
    assert_eq!(spy.executes(), 0);
}

#[test]
fn an_action_with_a_dry_run_is_refused_when_the_server_offered_none() {
    let spy = Spy::new(&ActionBehavior::NoDryRun(
        "the server does not support dry run for pods".to_owned(),
    ));
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.get_by_label_contains("no dry run was offered");
    h.get_by_label_contains("the server does not support dry run for pods");
    assert!(go_is_disabled(&h));
    assert_eq!(spy.executes(), 0);
}

#[test]
fn the_switching_note_is_shown_before_confirming_and_hidden_once_an_outcome_is_shown() {
    // derived: the note says a context or namespace switch cancels the confirmation; after the
    // user confirmed and an outcome is on screen there is nothing left to cancel.
    const NOTE: &str = "Switching context or namespace cancels this confirmation.";
    let spy = Spy::new(&ActionBehavior::Conflict);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.get_by_label(NOTE);
    h.get_by_label("Delete pod").click();
    wait(&mut h, "the conflict", |h| has(h, "The pod changed"));
    assert!(h.query_by_label(NOTE).is_none());
}

#[test]
fn a_conflict_says_the_pod_changed_and_is_never_retried() {
    let spy = Spy::new(&ActionBehavior::Conflict);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.get_by_label("Delete pod").click();
    wait(&mut h, "the conflict", |h| has(h, "The pod changed"));
    h.get_by_label_contains("changed since you confirmed");
    h.get_by_label_contains("Nothing was changed, and it was not retried.");
    h.get_by_label_contains(FIXTURE_RESOURCE_VERSION);
    // Only a way out is left: no button that would send it again.
    assert!(h.query_by_label("Delete pod").is_none());
    h.get_by_label("Close Esc");
    h.run_steps(5);
    assert_eq!(
        spy.executes(),
        1,
        "the backend was called once and never retried (A5)"
    );
}

#[test]
fn a_protected_context_needs_the_exact_name_typed() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num2);
    press_delete(&mut h);
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: the typed-name field, then "pod api-1 was deleted" after the
    // exact name; now vault is production, so the dialog shows the A11 refusal and no name
    // can delete the pod.
    wait(&mut h, "the A11 refusal", |h| has(h, "(A11)"));
    assert!(!has(&h, "pod api-1 was deleted"));
    assert_eq!(spy.executes(), 0);
}

// derived: rule A11 (delete is not offered on production) and Wave 19 U10 (design/mock/NOTES.md):
// on a protected context the Pods list has no tick column and no bulk delete, and says why in the
// approved words. (Was UXW12-2: a disabled "Delete selected" with the gate's reason, after a tick.)
#[test]
fn delete_selected_is_not_offered_on_a_protected_context() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = open_pods(&spy, egui::Key::Num2);
    h.run_steps(4);
    assert!(
        h.query_by_label("Select api-1").is_none(),
        "no tick column on production"
    );
    assert!(
        h.query_by_label("Delete selected").is_none(),
        "no bulk delete on production"
    );
    h.get_by_label_contains("No bulk delete on production: changes go through a pull request.");
    assert_eq!(spy.prepared(), Vec::<Action>::new(), "nothing was prepared");
}

// derived: rule A11 (a pod delete and a pod shell are not offered on production; a local
// shell and the Pods bar follow the gate's verdict) and UXW12-2. The bar lists Delete on a
// context that offers it, and not on production; the pod side pane draws Shell and Delete off.
#[test]
fn the_hint_bar_and_the_pod_pane_offer_no_delete_or_shell_on_production() {
    let spy = Spy::new(&ActionBehavior::Accept);
    // Wave 19 U24: Delete is a key of a selection, so a pod is selected first.
    let mut open = select_pod(&spy, egui::Key::Num1);
    open.run_steps(4);
    assert!(
        has(&open, "Del: Delete"),
        "a context that offers delete lists the key"
    );

    let mut h = select_pod(&spy, egui::Key::Num2);
    h.run_steps(4);
    assert!(h.state().open_detail().is_some(), "the pod pane opened");
    // W14: the Pods bar names `/` "Filter" (it was "Search"); the bar is the same bar.
    assert!(has(&h, ": Filter"), "the bar is drawn");
    assert!(
        !has(&h, "Del: Delete"),
        "production's bar does not list Delete"
    );
    assert!(
        h.get_by_label("Shell").accesskit_node().is_disabled(),
        "the pane's Shell is off on production"
    );
    // Wave 19 U7 (approved mock): a protected pane has no More menu and no Evict or Delete
    // button, and a note under the buttons says why (A11's own words).
    for gone in ["More", "Evict\u{2026}", "Delete\u{2026}", "Delete"] {
        assert!(
            h.query_by_label(gone).is_none(),
            "{gone} is absent on a protected pod pane"
        );
    }
    assert!(
        has(&h, "a pod delete"),
        "the note says why there is no Delete"
    );
    assert_eq!(spy.prepared(), Vec::<Action>::new(), "nothing was prepared");
}

#[test]
fn switching_context_while_the_dialog_is_open_closes_it_and_sends_nothing() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait(&mut h, "the dialog to close", |h| !has(h, "Delete pod?"));
    assert_eq!(spy.executes(), 0);
}

#[test]
fn escape_closes_the_dialog_and_sends_nothing() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = select_pod(&spy, egui::Key::Num1);
    press_delete(&mut h);
    h.key_press(egui::Key::Escape);
    wait(&mut h, "the dialog to close", |h| !has(h, "Delete pod?"));
    assert_eq!(spy.executes(), 0);
}

#[test]
fn delete_without_a_selected_pod_opens_nothing() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = open_pods(&spy, egui::Key::Num1);
    assert_eq!(h.state().selected_pod(), None);
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    assert!(!has(&h, "Delete pod?"));
}

/// A dialog and an `Api` over `spy`, without the app around them.
pub(super) struct Host {
    pub(super) api: Api,
    pub(super) confirm: Confirmations,
}

pub(super) fn host(spy: &Arc<Spy>) -> Harness<'static, Host> {
    let backend: Arc<dyn ClusterBackend> = Arc::clone(spy) as Arc<dyn ClusterBackend>;
    let api = Api::new(backend, Arc::new(FixedClock), Arc::new(|| {})).expect("a runtime");
    let host = Host {
        api,
        confirm: Confirmations::new(),
    };
    Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(
            |ui, host: &mut Host| {
                if crate::test_support::ready(ui.ctx()) {
                    host.confirm
                        .show(ui.ctx(), &Theme::light(), &host.api, fixture_epoch());
                }
            },
            host,
        )
}

fn pod_ref(context: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId(context.to_owned()),
        namespace: Some("web".to_owned()),
        kind: ResourceKind::Pod,
        name: name.to_owned(),
    }
}

#[test]
fn a_dialog_left_open_after_the_context_was_cancelled_is_refused_by_the_gate() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = host(&spy);
    h.step();
    let target = pod_ref("lab", "api-1");
    let Host { api, confirm } = h.state_mut();
    assert!(confirm.request(api, Action::DeletePod, target));
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    // The switch happened behind the dialog's back: only the gate knows.
    let lab = ContextId("lab".to_owned());
    h.state().api.cancel_pending(&lab);
    h.get_by_label("Delete pod").click();
    wait(&mut h, "the refusal", |h| has(h, "Cancelled"));
    h.get_by_label_contains("changed after this confirmation was prepared");
    h.get_by_label_contains("nothing was changed on lab");
    assert_eq!(spy.executes(), 0, "the gate stopped it before the backend");
}

#[test]
fn a_pod_the_backend_cannot_prepare_shows_why_and_cannot_be_confirmed() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = host(&spy);
    h.step();
    let target = pod_ref("lab", "no-such-pod");
    let Host { api, confirm } = h.state_mut();
    assert!(confirm.request(api, Action::DeletePod, target));
    wait(&mut h, "the failure", |h| has(h, "cannot be confirmed:"));
    h.get_by_label_contains("no pod web/no-such-pod");
    h.get_by_label_contains("Nothing was changed.");
    assert!(go_is_disabled_host(&h));
    assert_eq!(spy.executes(), 0);
}

fn go_is_disabled_host(h: &Harness<'static, Host>) -> bool {
    h.get_by_label("Delete pod").accesskit_node().is_disabled()
}
