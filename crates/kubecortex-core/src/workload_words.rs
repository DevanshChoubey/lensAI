//! What the Wave 40 workload confirmations say, worked out from the object as it was read (rule
//! A4): the effect, the notes, the rows of the table and the rollout a new image starts. Only
//! what was read is stated: a revision number, a strategy or a count that is not in the object is
//! left out, never guessed (rule A1).

use crate::{
    GatedPatchTarget, ImageChange, ManagedBy, ManagedByReading, ObjectFacts, ResourceKind,
    WorkloadAction, known_kind,
};
use serde_json::Value;

/// One container as read from a pod template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerImage {
    /// Its name.
    pub name: String,
    /// Its image.
    pub image: String,
}

/// What a workload confirmation needs to know about the object, read just before the dry run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActionFacts {
    /// The facts every object confirmation uses (owner, update strategy, partition).
    pub object: ObjectFacts,
    /// `spec.schedule` of a `CronJob`.
    pub schedule: Option<String>,
    /// `spec.suspend` of a `CronJob`; absent reads as false.
    pub suspended: bool,
    /// `spec.concurrencyPolicy` of a `CronJob`, when set.
    pub concurrency: Option<String>,
    /// `spec.startingDeadlineSeconds` of a `CronJob`, when set.
    pub starting_deadline: Option<i64>,
    /// The containers of the pod template (of the job template for a `CronJob`).
    pub containers: Vec<ContainerImage>,
    /// `spec.strategy.type` of a Deployment.
    pub strategy_type: Option<String>,
    /// `maxUnavailable` of the rolling update (a Deployment's or a `DaemonSet`'s), as written.
    pub max_unavailable: Option<String>,
    /// `maxSurge` of a Deployment's rolling update, as written.
    pub max_surge: Option<String>,
    /// The `deployment.kubernetes.io/revision` annotation, when it was read.
    pub revision: Option<String>,
    /// The `meta.helm.sh/release-name` annotation: Helm installed it, even when Argo CD or Flux
    /// owns it now (an Argo CD Application of a chart carries both).
    pub helm_release: Option<String>,
}

fn int_or_text(value: Option<&Value>) -> Option<String> {
    let value = value?;
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_i64().map(|n| n.to_string()))
}

impl ActionFacts {
    /// Reads the facts out of an object as the API returned it.
    pub fn read(object: &Value) -> Self {
        let text = |pointer: &str| object.pointer(pointer).and_then(Value::as_str);
        let cron = object.pointer("/spec/jobTemplate").is_some();
        let containers_at = if cron {
            "/spec/jobTemplate/spec/template/spec/containers"
        } else {
            "/spec/template/spec/containers"
        };
        let containers = object
            .pointer(containers_at)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some(ContainerImage {
                    name: c.get("name")?.as_str()?.to_owned(),
                    image: c.get("image")?.as_str()?.to_owned(),
                })
            })
            .collect();
        let rolling = |field: &str| {
            int_or_text(object.pointer(&format!("/spec/strategy/rollingUpdate/{field}"))).or_else(
                || {
                    int_or_text(
                        object.pointer(&format!("/spec/updateStrategy/rollingUpdate/{field}")),
                    )
                },
            )
        };
        Self {
            object: ObjectFacts::read(object),
            schedule: text("/spec/schedule").map(str::to_owned),
            suspended: object.pointer("/spec/suspend").and_then(Value::as_bool) == Some(true),
            concurrency: text("/spec/concurrencyPolicy").map(str::to_owned),
            starting_deadline: object
                .pointer("/spec/startingDeadlineSeconds")
                .and_then(Value::as_i64),
            containers,
            strategy_type: text("/spec/strategy/type").map(str::to_owned),
            max_unavailable: rolling("maxUnavailable"),
            max_surge: rolling("maxSurge"),
            revision: text("/metadata/annotations/deployment.kubernetes.io~1revision")
                .or_else(|| {
                    object
                        .pointer("/metadata/annotations")?
                        .get("deployment.kubernetes.io/revision")?
                        .as_str()
                })
                .map(str::to_owned),
            helm_release: object
                .pointer("/metadata/annotations")
                .and_then(|a| a.get("meta.helm.sh/release-name"))
                .and_then(Value::as_str)
                .filter(|r| !r.is_empty())
                .map(str::to_owned),
        }
    }
}

/// One row of the table of images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRow {
    /// The container.
    pub container: String,
    /// Its image now.
    pub current: String,
    /// The image it gets; `None` when it stays as it is.
    pub new: Option<String>,
}

/// What a workload confirmation shows besides the effect and the notes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkloadView {
    /// Label and value pairs ("Creates", "Runs").
    pub rows: Vec<(String, String)>,
    /// A Set image table: every container, changed or not.
    pub images: Vec<ImageRow>,
    /// "The rollout it starts", for Set image.
    pub rollout: Option<String>,
    /// A quiet line under the table (a trigger's suspended and concurrency note).
    pub muted: Option<String>,
    /// Plain notices that are not warnings (a trigger's "Created outside Git").
    pub notes: Vec<String>,
}

/// What the confirmation says about a workload action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkloadWords {
    /// What happens.
    pub effect: String,
    /// What else to know first: ownership, suspended state, concurrency.
    pub notes: Vec<String>,
    /// The table and rollout text.
    pub view: WorkloadView,
}

fn place(target: &GatedPatchTarget) -> String {
    match &target.namespace {
        Some(ns) => format!("{ns}/{}", target.name),
        None => target.name.clone(),
    }
}

/// What `action` does to `target`, given what was read about it (rule A4).
pub fn workload_words(
    action: &WorkloadAction,
    target: &GatedPatchTarget,
    facts: &ActionFacts,
) -> WorkloadWords {
    match action {
        WorkloadAction::TriggerCronJob { job_name } => trigger_words(job_name, target, facts),
        WorkloadAction::SuspendCronJob => suspend_words(true, target, facts),
        WorkloadAction::ResumeCronJob => suspend_words(false, target, facts),
        WorkloadAction::SetImage { changes } => set_image_words(changes, target, facts),
    }
}

fn schedule_of(facts: &ActionFacts) -> String {
    facts
        .schedule
        .as_deref()
        .map_or_else(|| "its schedule".to_owned(), |s| format!("({s})"))
}

fn trigger_words(job: &str, target: &GatedPatchTarget, facts: &ActionFacts) -> WorkloadWords {
    let (cron, ns) = (
        &target.name,
        target.namespace.as_deref().unwrap_or_default(),
    );
    let sched = facts.schedule.as_deref().map_or_else(
        || "the template its schedule uses".to_owned(),
        |s| format!("the template its schedule ({s}) uses"),
    );
    let effect = format!(
        "Creates Job {ns}/{job} from spec.jobTemplate of CronJob {cron}, {sched}. The Job is \
         owned by the CronJob and carries the annotation {}: manual, so it is removed with the \
         CronJob. The CronJob's schedule, suspend setting and last run time do not change.",
        crate::INSTANTIATE_ANNOTATION
    );
    let mut said = String::new();
    if facts.suspended {
        said.push_str(
            "This CronJob is suspended. That stops scheduled runs only; the Job is created \
             anyway and the CronJob stays suspended. ",
        );
    }
    match facts.concurrency.as_deref() {
        Some(policy) => {
            said.push_str("concurrencyPolicy ");
            said.push_str(policy);
            said.push_str(
                " applies to scheduled runs; this Job starts even if a scheduled one is still \
                 running.",
            );
        }
        None => said.push_str(
            "concurrencyPolicy applies to scheduled runs; this Job starts even if a scheduled \
             one is still running.",
        ),
    }
    let notes = facts
        .object
        .managed_by
        .as_ref()
        .map(created_outside_git)
        .into_iter()
        .collect();
    let runs = facts
        .containers
        .iter()
        .map(|c| c.image.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut rows = vec![("Creates".to_owned(), format!("Job {ns}/{job}"))];
    if !runs.is_empty() {
        rows.push(("Runs".to_owned(), runs));
    }
    WorkloadWords {
        effect,
        notes: Vec::new(),
        view: WorkloadView {
            rows,
            muted: Some(said),
            notes,
            ..WorkloadView::default()
        },
    }
}

fn created_outside_git(m: &ManagedBy) -> String {
    let owner = match m {
        ManagedBy::Helm { release } => format!("Helm release {release}'s manifest"),
        ManagedBy::ArgoCd { app } => format!("Argo CD Application {app}'s source"),
        ManagedBy::Flux { name, .. } => format!("the source of Flux object {name}"),
        ManagedBy::None => "Git".to_owned(),
    };
    format!(
        "Created outside Git: the Job is not in {owner}. It is owned by the CronJob, so nothing \
         in Git or Helm changes and nothing there will remove it before the CronJob does."
    )
}

fn suspend_words(suspend: bool, target: &GatedPatchTarget, facts: &ActionFacts) -> WorkloadWords {
    let at = place(target);
    let sched = schedule_of(facts);
    let effect = if suspend {
        format!(
            "Sets spec.suspend to true on CronJob {at}. No Job is created on schedule {sched} \
             until it is resumed. Jobs already running are not stopped. Reversible with Resume."
        )
    } else if facts.starting_deadline.is_none() {
        format!(
            "Sets spec.suspend to false on CronJob {at}. It schedules from {sched} again. It has \
             no startingDeadlineSeconds, so Kubernetes may start one run for the most recent \
             time missed while it was suspended, right after resuming."
        )
    } else {
        format!(
            "Sets spec.suspend to false on CronJob {at}. It schedules from {sched} again. Runs \
             missed while it was suspended are counted against its startingDeadlineSeconds."
        )
    };
    let lead = if suspend {
        "Suspending here is a live change, not a Git or chart change."
    } else {
        "Resuming here is a live change, not a Git or chart change."
    };
    WorkloadWords {
        effect,
        notes: owner_notes(
            facts,
            lead,
            "a field the chart does not change keeps the value set here; one it changes is replaced",
        ),
        view: WorkloadView::default(),
    }
}

/// The ownership warnings: what each owner does with a live change. An object Argo CD or Flux
/// owns that Helm also installed gets the Helm note too.
fn owner_notes(facts: &ActionFacts, lead: &str, helm_merge: &str) -> Vec<String> {
    let Some(m) = &facts.object.managed_by else {
        return Vec::new();
    };
    let helm_tail = format!(
        " helm upgrade merges the chart's old and new manifests into the live object: {helm_merge}."
    );
    let warning = ManagedByReading::warning_for(m).unwrap_or_default();
    let mut notes = Vec::new();
    match m {
        ManagedBy::Helm { .. } => notes.push(format!("{lead} {warning}{helm_tail}")),
        ManagedBy::ArgoCd { .. } | ManagedBy::Flux { .. } => {
            notes.push(format!("{lead} {warning}"));
            if let Some(release) = &facts.helm_release {
                let helm = ManagedBy::Helm {
                    release: release.clone(),
                };
                let also = ManagedByReading::warning_for(&helm).unwrap_or_default();
                notes.push(format!("{also}{helm_tail}"));
            }
        }
        ManagedBy::None => {}
    }
    notes
}

fn set_image_words(
    changes: &[ImageChange],
    target: &GatedPatchTarget,
    facts: &ActionFacts,
) -> WorkloadWords {
    let kind = target.kind.as_str();
    let at = place(target);
    let subject = match changes {
        [one] => format!("container {}", one.container),
        many => format!("{} containers", many.len()),
    };
    let effect = format!(
        "Changes the image of {subject} in the pod template of {kind} {at}. The pod template \
         changes, so the controller starts a rollout. Nothing else in the spec changes."
    );
    let images = facts
        .containers
        .iter()
        .map(|c| ImageRow {
            container: c.name.clone(),
            current: c.image.clone(),
            new: changes
                .iter()
                .find(|ch| ch.container == c.name)
                .map(|ch| ch.to.clone()),
        })
        .collect();
    let lead = "The image you set here is a live change, not a Git or chart change.";
    let notes = owner_notes(
        facts,
        lead,
        "the image comes from the chart's values; the next helm upgrade that changes it replaces \
         yours, and helm rollback restores the stored revision's image",
    );
    WorkloadWords {
        effect,
        notes,
        view: WorkloadView {
            rows: Vec::new(),
            images,
            rollout: Some(rollout_words(known_kind(target), target, facts)),
            muted: None,
            notes: Vec::new(),
        },
    }
}

fn rollout_words(kind: Option<ResourceKind>, target: &GatedPatchTarget, f: &ActionFacts) -> String {
    let tail = " KubeCortex AI patches and stops; the pane shows the rollout as the controller reports it.";
    let name = &target.name;
    let body = match kind {
        Some(ResourceKind::Deployment) => deployment_rollout(f),
        Some(ResourceKind::StatefulSet) => {
            if f.object.on_delete {
                on_delete_rollout()
            } else if let Some(p) = f.object.partition {
                format!(
                    "Only pods numbered {p} and up are replaced: the update strategy has \
                     partition {p}. A new ControllerRevision is recorded."
                )
            } else {
                format!(
                    "Pods are replaced one at a time from the highest ordinal down ({name}-1 \
                     before {name}-0 for two replicas), and the next waits until the previous \
                     is Ready. A new ControllerRevision is recorded. A pod that cannot pull the \
                     image stops the rollout there."
                )
            }
        }
        Some(ResourceKind::DaemonSet) => {
            if f.object.on_delete {
                on_delete_rollout()
            } else {
                let mu = f.max_unavailable.as_deref().map_or_else(
                    || "its maxUnavailable".to_owned(),
                    |m| format!("maxUnavailable {m}"),
                );
                format!(
                    "Pods are replaced node by node ({mu}). A new ControllerRevision is \
                     recorded. A node whose pod cannot pull the image keeps the rollout waiting."
                )
            }
        }
        // Set image is refused for every other kind before this is reached.
        Some(
            ResourceKind::Pod
            | ResourceKind::Namespace
            | ResourceKind::Event
            | ResourceKind::Node
            | ResourceKind::Job
            | ResourceKind::CronJob
            | ResourceKind::Service
            | ResourceKind::Ingress
            | ResourceKind::NetworkPolicy
            | ResourceKind::ConfigMap
            | ResourceKind::Secret
            | ResourceKind::HorizontalPodAutoscaler
            | ResourceKind::PersistentVolumeClaim
            | ResourceKind::PersistentVolume
            | ResourceKind::StorageClass
            | ResourceKind::ServiceAccount
            | ResourceKind::RoleBinding
            | ResourceKind::ClusterRoleBinding,
        )
        | None => "The controller decides how its pods are replaced.".to_owned(),
    };
    format!("{body}{tail}")
}

fn on_delete_rollout() -> String {
    "The pod template is changed, but no pod is replaced now: the update strategy is OnDelete, \
     so each pod gets the new image only when you delete it. A new ControllerRevision is recorded."
        .to_owned()
}

fn deployment_rollout(f: &ActionFacts) -> String {
    let next = f
        .revision
        .as_deref()
        .and_then(|r| r.parse::<u64>().ok())
        .map(|r| (r, r.saturating_add(1)));
    let revision = |n: Option<u64>| n.map_or_else(String::new, |n| format!(" (revision {n})"));
    if f.strategy_type.as_deref() == Some("Recreate") {
        return format!(
            "A new ReplicaSet{} is created. The update strategy is Recreate: every old pod is \
             stopped first, so nothing serves until the new pods are Ready. The old ReplicaSet{} \
             stays, so Roll back works. A wrong tag shows as ImagePullBackOff and nothing serves.",
            revision(next.map(|n| n.1)),
            revision(next.map(|n| n.0)),
        );
    }
    let count = f
        .object
        .replicas
        .map_or_else(|| "its".to_owned(), |n| format!("the {n}"));
    // An unset field is the API's documented default, 25% for both (Deployment API reference,
    // DeploymentStrategy.rollingUpdate), and is said to be the default rather than read.
    let mu = f.max_unavailable.as_deref().unwrap_or("25%, the default");
    let ms = f.max_surge.as_deref().unwrap_or("25%, the default");
    format!(
        "A new ReplicaSet{} is created and {count} pods are replaced gradually (maxUnavailable \
         {mu}, maxSurge {ms}). The old ReplicaSet{} stays, so Roll back works. The image is \
         pulled when each new pod starts: a wrong tag shows as ImagePullBackOff on the new pods \
         while the old ones keep serving.",
        revision(next.map(|n| n.1)),
        revision(next.map(|n| n.0)),
    )
}

#[cfg(test)]
mod tests;
