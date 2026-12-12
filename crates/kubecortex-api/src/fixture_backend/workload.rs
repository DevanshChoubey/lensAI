//! The fixture's Wave 40 answers: trigger a `CronJob`, suspend or resume it, set an image.
//! Fictional (rule E7); nothing here claims to be observed cluster behaviour. The object read
//! before a change is the YAML the scenario holds for it (`Scenario::objects`), the dry run is the
//! context's scripted [`ActionBehavior`](super::ActionBehavior), and what the user changed is
//! recorded so a test can check it; the scripted lists do not change.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these answers are returned once"
)]

use super::{ActionBehavior, FIXTURE_RESOURCE_VERSION, Scenario};
use crate::workload::{WorkloadPreview, shown};
use kubecortex_core::{
    ActionFacts, ActionOutcome, GatedPatchTarget, QueryError, QueryErrorKind, ResourceKind,
    WorkloadAction, job_from_cronjob, known_kind,
};
use std::sync::{Arc, Mutex, PoisonError};

fn unknown_context(target: &GatedPatchTarget) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: shown(target),
        message: format!("no context {}", target.context),
    }
}

/// What the user changed through a workload action, shared by clones of the backend.
#[derive(Debug, Clone, Default)]
pub(super) struct WorkloadLog(Arc<Mutex<Vec<(WorkloadAction, GatedPatchTarget)>>>);

impl WorkloadLog {
    fn push(&self, action: &WorkloadAction, target: &GatedPatchTarget) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.push((action.clone(), target.clone()));
    }

    fn all(&self) -> Vec<(WorkloadAction, GatedPatchTarget)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl super::FixtureBackend {
    /// The workload actions this backend accepted through `Api::confirm_op`: triggers,
    /// suspends, resumes and image changes.
    pub fn workload_actions(&self) -> Vec<(WorkloadAction, GatedPatchTarget)> {
        self.workload_log.all()
    }
}

/// The trait methods of the fixture backend, expanded inside `impl ClusterBackend for
/// FixtureBackend` so `fixture_backend.rs` gains one line.
macro_rules! workload_fixture_methods {
    () => {
        fn prepare_workload_action(
            &self,
            action: &kubecortex_core::WorkloadAction,
            target: &kubecortex_core::GatedPatchTarget,
        ) -> BoxFuture<Result<crate::workload::WorkloadPreview, QueryError>> {
            let result = workload::prepare(self.scenario(&target.context), action, target);
            Box::pin(async move { result })
        }

        fn execute_workload_action(
            &self,
            action: &kubecortex_core::WorkloadAction,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
        ) -> BoxFuture<ActionOutcome> {
            let scenario = self.scenario(&target.context);
            let outcome = workload::execute(
                scenario,
                &self.workload_log,
                action,
                target,
                resource_version,
            );
            Box::pin(async move { outcome })
        }
    };
}
pub(super) use workload_fixture_methods;

fn key(target: &GatedPatchTarget) -> Option<(ResourceKind, Option<String>, String)> {
    Some((
        known_kind(target)?,
        target.namespace.clone(),
        target.name.clone(),
    ))
}

fn read(scenario: &Scenario, target: &GatedPatchTarget) -> Result<serde_json::Value, QueryError> {
    let missing = |why: String| QueryError {
        kind: QueryErrorKind::Other,
        target: shown(target),
        message: why,
    };
    let text = key(target)
        .and_then(|k| scenario.objects.get(&k))
        .ok_or_else(|| {
            missing(format!(
                "the fixture has no {} {} on {}",
                target.kind, target.name, target.context
            ))
        })?;
    serde_yaml::from_str(text).map_err(|_| missing("the fixture's YAML could not be read".into()))
}

fn version_of(object: &serde_json::Value) -> String {
    object
        .pointer("/metadata/resourceVersion")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(FIXTURE_RESOURCE_VERSION)
        .to_owned()
}

pub(super) fn prepare(
    scenario: Option<&Scenario>,
    action: &WorkloadAction,
    target: &GatedPatchTarget,
) -> Result<WorkloadPreview, QueryError> {
    let scenario = scenario.ok_or_else(|| unknown_context(target))?;
    let object = read(scenario, target)?;
    let shown = shown(target);
    let ns = target.namespace.as_deref().unwrap_or_default();
    let accepted = match action {
        WorkloadAction::TriggerCronJob { job_name } => {
            // The Job is built exactly as the real backend builds it, so a CronJob that cannot
            // make one is refused here too.
            job_from_cronjob(&object, job_name).map_err(|e| QueryError {
                kind: QueryErrorKind::Other,
                target: shown.clone(),
                message: e.to_string(),
            })?;
            format!(
                "accepted. Job {ns}/{job_name} passed validation and admission \
                 and would be created (field manager kubecortex). It checks the request, not \
                 whether the Job's pod will run."
            )
        }
        WorkloadAction::SuspendCronJob | WorkloadAction::ResumeCronJob => format!(
            "accepted. The patch of {} {ns}/{} (spec.suspend, field manager \
             kubecortex) passed validation and admission. It checks the request, not what the \
             controller will do.",
            target.kind, target.name
        ),
        WorkloadAction::SetImage { .. } => format!(
            "accepted. The patch of {} {ns}/{} \
             (spec.template.spec.containers[].image, field manager kubecortex) passed validation \
             and admission. It checks the request, not what the controller will do. It does not \
             check that the image exists or can be pulled.",
            target.kind, target.name
        ),
    };
    Ok(WorkloadPreview {
        resource_version: version_of(&object),
        facts: ActionFacts::read(&object),
        dry_run: super::ops::scripted_dry_run(scenario, &shown, &accepted),
    })
}

pub(super) fn execute(
    scenario: Option<&Scenario>,
    log: &WorkloadLog,
    action: &WorkloadAction,
    target: &GatedPatchTarget,
    version: &str,
) -> ActionOutcome {
    let shown = shown(target);
    let Some(scenario) = scenario else {
        return ActionOutcome::Failed(unknown_context(target));
    };
    let current = match read(scenario, target) {
        Ok(object) => version_of(&object),
        Err(error) => return ActionOutcome::Failed(error),
    };
    // The scripted refusals; the version check is against the object as read, not the fixed
    // version the other operator fixtures use.
    match &scenario.actions {
        ActionBehavior::Reject(..) | ActionBehavior::Conflict => {
            if let Some(refused) =
                super::ops::scripted_answer(&scenario.actions, &shown, version, &target.name)
            {
                return refused;
            }
        }
        ActionBehavior::Accept | ActionBehavior::NoDryRun(_) => {}
    }
    if version != current {
        return ActionOutcome::Conflict {
            confirmed_version: version.to_owned(),
            message: format!(
                "{} {} changed after you opened this confirmation, so nothing was done.",
                target.kind, target.name
            ),
        };
    }
    log.push(action, target);
    let name = &target.name;
    let ns = target.namespace.as_deref().unwrap_or_default();
    let summary = match action {
        WorkloadAction::TriggerCronJob { job_name } => {
            format!("Job {ns}/{job_name} created from CronJob {name}")
        }
        WorkloadAction::SuspendCronJob => format!("CronJob {name} is suspended"),
        WorkloadAction::ResumeCronJob => format!("CronJob {name} is resumed"),
        WorkloadAction::SetImage { .. } => {
            format!(
                "Image of {} {name} patched; the rollout is the controller's",
                target.kind
            )
        }
    };
    ActionOutcome::Done { summary }
}

/// The demo's YAML for the objects the Wave 40 mock acts on (fictional).
pub(super) fn add_demo(scenario: &mut Scenario) {
    let objects = [
        (
            ResourceKind::CronJob,
            "ledger-sync",
            "ledger-export",
            LEDGER_EXPORT,
        ),
        (
            ResourceKind::CronJob,
            "checkout",
            "cart-cleanup",
            CART_CLEANUP,
        ),
        (
            ResourceKind::Deployment,
            "checkout",
            "checkout-api",
            CHECKOUT_API,
        ),
        (
            ResourceKind::Deployment,
            "ingress",
            "edge-proxy",
            EDGE_PROXY,
        ),
        (
            ResourceKind::StatefulSet,
            "payments",
            "fraud-score",
            FRAUD_SCORE,
        ),
        (
            ResourceKind::DaemonSet,
            "monitoring",
            "log-shipper",
            LOG_SHIPPER,
        ),
    ];
    // payments-gateway keeps the Wave 5 YAML (Helm-owned); fraud-score's Wave 24 YAML had no
    // pod template, so this fuller one, with the same two replicas, replaces it.
    for (kind, ns, name, yaml) in objects {
        scenario.objects.insert(
            (kind, Some(ns.to_owned()), name.to_owned()),
            yaml.to_owned(),
        );
    }
}

/// The protected `prod-payments` context's share (Decision 1): the `CronJob` list, and two objects
/// Argo CD owns through the tracking-id annotation, so their pull request drafts find a source
/// (the annotation means ownership whatever the tracking method, which this context cannot read).
pub(super) fn add_prod_demo(scenario: &mut Scenario) {
    let rows: Vec<_> =
        super::demo_kinds::rows(kubecortex_core::KindList::CronJobs, ResourceKind::CronJob)
            .into_iter()
            .filter(|row| row.name == "ledger-export")
            .collect();
    scenario.kinds.insert(
        ResourceKind::CronJob,
        vec![super::Step::Rows(
            rows,
            kubecortex_core::ResultScope::Complete,
        )],
    );
    let owned = [
        (
            ResourceKind::CronJob,
            "ledger-sync",
            "ledger-export",
            "ledger-sync-prod:batch/CronJob:ledger-sync/ledger-export",
            PROD_LEDGER_EXPORT,
        ),
        (
            ResourceKind::Deployment,
            "payments",
            "payments-gateway",
            "payments-gateway-prod:apps/Deployment:payments/payments-gateway",
            PROD_PAYMENTS_GATEWAY,
        ),
    ];
    for (kind, ns, name, tracking, yaml) in owned {
        let key = (kind, Some(ns.to_owned()), name.to_owned());
        scenario.objects.insert(key.clone(), yaml.to_owned());
        let annotations = std::collections::BTreeMap::from([(
            "argocd.argoproj.io/tracking-id".to_owned(),
            tracking.to_owned(),
        )]);
        scenario.delivery.marks.insert(
            key,
            kubecortex_core::ObjectMarks {
                labels: std::collections::BTreeMap::new(),
                annotations,
            },
        );
    }
}

const PROD_LEDGER_EXPORT: &str = "apiVersion: batch/v1
kind: CronJob
metadata:
  name: ledger-export
  namespace: ledger-sync
  uid: 6d1c1f0e-0000-4000-8000-00000000b001
  resourceVersion: \"70011\"
  annotations:
    argocd.argoproj.io/tracking-id: ledger-sync-prod:batch/CronJob:ledger-sync/ledger-export
spec:
  schedule: \"0 * * * *\"
  concurrencyPolicy: Forbid
  suspend: false
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: Never
          containers:
            - name: ledger-export
              image: registry.example.com/ledger-export:1.0.0
";

const PROD_PAYMENTS_GATEWAY: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: payments-gateway
  namespace: payments
  resourceVersion: \"70031\"
  annotations:
    argocd.argoproj.io/tracking-id: payments-gateway-prod:apps/Deployment:payments/payments-gateway
    deployment.kubernetes.io/revision: \"15\"
spec:
  replicas: 1
  template:
    spec:
      containers:
        - name: gateway
          image: registry.example.com/payments-gateway:7.0.0
";

const EDGE_PROXY: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: edge-proxy
  namespace: ingress
  resourceVersion: \"90071\"
  annotations:
    meta.helm.sh/release-name: edge-proxy
    deployment.kubernetes.io/revision: \"4\"
spec:
  replicas: 1
  strategy:
    type: RollingUpdate
    rollingUpdate:
      maxUnavailable: 25%
      maxSurge: 25%
  template:
    spec:
      containers:
        - name: edge-proxy
          image: registry.example.com/edge-proxy:1.27.3
";

const LEDGER_EXPORT: &str = "apiVersion: batch/v1
kind: CronJob
metadata:
  name: ledger-export
  namespace: ledger-sync
  uid: 6d1c1f0e-0000-4000-8000-00000000a001
  resourceVersion: \"90011\"
  annotations:
    meta.helm.sh/release-name: ledger-sync
spec:
  schedule: \"0 * * * *\"
  concurrencyPolicy: Forbid
  suspend: false
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: Never
          containers:
            - name: ledger-export
              image: registry.example.com/ledger-export:1.0.0
";

const CART_CLEANUP: &str = "apiVersion: batch/v1
kind: CronJob
metadata:
  name: cart-cleanup
  namespace: checkout
  uid: 6d1c1f0e-0000-4000-8000-00000000a002
  resourceVersion: \"90021\"
  labels:
    kustomize.toolkit.fluxcd.io/name: checkout
    kustomize.toolkit.fluxcd.io/namespace: flux-system
spec:
  schedule: \"30 2 * * *\"
  concurrencyPolicy: Allow
  suspend: true
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: OnFailure
          containers:
            - name: cart-cleanup
              image: registry.example.com/cart-cleanup:1.0.0
";

const CHECKOUT_API: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: checkout-api
  namespace: checkout
  resourceVersion: \"90031\"
  annotations:
    deployment.kubernetes.io/revision: \"12\"
  labels:
    app: checkout-api
    kustomize.toolkit.fluxcd.io/name: checkout
    kustomize.toolkit.fluxcd.io/namespace: flux-system
spec:
  replicas: 3
  selector:
    matchLabels:
      app: checkout-api
  strategy:
    type: RollingUpdate
    rollingUpdate:
      maxUnavailable: 25%
      maxSurge: 25%
  template:
    metadata:
      labels:
        app: checkout-api
    spec:
      containers:
        - name: api
          image: registry.example.com/checkout-api:4.12.0
        - name: envoy
          image: registry.example.com/envoy-sidecar:1.31.2
";

const FRAUD_SCORE: &str = "apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: fraud-score
  namespace: payments
  resourceVersion: \"90041\"
spec:
  replicas: 2
  updateStrategy:
    type: RollingUpdate
    rollingUpdate:
      partition: 0
  template:
    spec:
      containers:
        - name: fraud-score
          image: registry.example.com/fraud-score:1.0.0
";

const LOG_SHIPPER: &str = "apiVersion: apps/v1
kind: DaemonSet
metadata:
  name: log-shipper
  namespace: monitoring
  resourceVersion: \"90051\"
spec:
  updateStrategy:
    type: RollingUpdate
    rollingUpdate:
      maxUnavailable: 1
  template:
    spec:
      containers:
        - name: log-shipper
          image: registry.example.com/log-shipper:1.0.0
";
