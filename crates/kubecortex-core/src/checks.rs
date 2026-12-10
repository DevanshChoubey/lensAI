//! Best practice checks (Wave 39, feature 9): a closed list of rules over what a workload's spec
//! says, and the per-object skip. Pure data and rules; the reads are in `kubecortex-api` and the
//! drawing in the app. A rule says only what the spec shows: "runs as root" is not knowable from a
//! spec, so the rule is "not required to run as non-root" (Pod Security restricted).
//!
//! Provenance of the rules (observed 2026-12-10): Pod Security Standards
//! (<https://kubernetes.io/docs/concepts/security/pod-security-standards/>), the images page
//! (<https://kubernetes.io/docs/concepts/containers/images/>), the Pod `QoS` page, the probes task
//! page, the PDB task page and API reference, and the labels page (selector semantics).

use std::collections::{BTreeMap, BTreeSet};

/// A check. The list is closed; a new check is a new variant and a new row of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckId {
    /// One replica.
    Replica,
    /// No disruption budget selects the pods.
    Pdb,
    /// A container without a readiness probe.
    Probe,
    /// A container without a memory limit.
    Limits,
    /// A container with neither a CPU nor a memory request.
    Requests,
    /// An image with no tag or digest, or the tag `latest`.
    Tag,
    /// A container not required to run as non-root.
    Root,
    /// A container that does not forbid privilege escalation.
    Escalation,
    /// Host network, PID, IPC or a hostPath volume.
    Host,
    /// A privileged container.
    Privileged,
}

/// The group a check is shown under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckGroup {
    /// Reliability.
    Reliability,
    /// Resources.
    Resources,
    /// Images.
    Images,
    /// Pod Security Standards, restricted profile.
    PodSecurityRestricted,
    /// Pod Security Standards, baseline profile.
    PodSecurityBaseline,
}

impl CheckGroup {
    /// The words the screen uses.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Reliability => "Reliability",
            Self::Resources => "Resources",
            Self::Images => "Images",
            Self::PodSecurityRestricted => "Pod Security, restricted",
            Self::PodSecurityBaseline => "Pod Security, baseline",
        }
    }
}

impl CheckId {
    /// Every check, in the order the screen lists them.
    pub const ALL: [Self; 10] = [
        Self::Replica,
        Self::Pdb,
        Self::Probe,
        Self::Limits,
        Self::Requests,
        Self::Tag,
        Self::Root,
        Self::Escalation,
        Self::Host,
        Self::Privileged,
    ];

    /// The stable id kept in the settings file. Never changes once shipped.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Replica => "replica",
            Self::Pdb => "pdb",
            Self::Probe => "probe",
            Self::Limits => "limits",
            Self::Requests => "requests",
            Self::Tag => "tag",
            Self::Root => "root",
            Self::Escalation => "esc",
            Self::Host => "host",
            Self::Privileged => "priv",
        }
    }

    /// The check with settings id `key`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// The group.
    pub const fn group(self) -> CheckGroup {
        match self {
            Self::Replica | Self::Pdb | Self::Probe => CheckGroup::Reliability,
            Self::Limits | Self::Requests => CheckGroup::Resources,
            Self::Tag => CheckGroup::Images,
            Self::Root | Self::Escalation => CheckGroup::PodSecurityRestricted,
            Self::Host | Self::Privileged => CheckGroup::PodSecurityBaseline,
        }
    }

    /// The title.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Replica => "Single replica",
            Self::Pdb => "No disruption budget",
            Self::Probe => "No readiness probe",
            Self::Limits => "No memory limit",
            Self::Requests => "No CPU or memory requests",
            Self::Tag => "Image tag latest or none",
            Self::Root => "Not required to run as non-root",
            Self::Escalation => "Privilege escalation not forbidden",
            Self::Host => "Host network, PID, IPC or host path",
            Self::Privileged => "Privileged container",
        }
    }

    /// Why it matters, one sentence.
    pub const fn why(self) -> &'static str {
        match self {
            Self::Replica => "One pod: a restart or a node drain is an outage.",
            Self::Pdb => "A drain can evict every pod at once.",
            Self::Probe => "Traffic reaches a pod before it can answer.",
            Self::Limits => "One pod can take a node's memory and get others evicted.",
            Self::Requests => "The scheduler places the pod without knowing what it needs.",
            Self::Tag => "The image can change under the same name.",
            Self::Root => "A container escape can start as root on the node.",
            Self::Escalation => "A process can gain more rights than its parent.",
            Self::Host => "The pod sees the node's network or files.",
            Self::Privileged => "The container has every right the node has.",
        }
    }
}

/// The workload kinds checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckedKind {
    /// A Deployment.
    Deployment,
    /// A `StatefulSet`.
    StatefulSet,
    /// A `DaemonSet`.
    DaemonSet,
}

impl CheckedKind {
    /// The kind's name as the API writes it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Deployment => "Deployment",
            Self::StatefulSet => "StatefulSet",
            Self::DaemonSet => "DaemonSet",
        }
    }

    /// The kind with that name.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Deployment, Self::StatefulSet, Self::DaemonSet]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// A workload: the identity a skip and a finding are about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkloadId {
    /// The kind.
    pub kind: CheckedKind,
    /// The namespace.
    pub namespace: String,
    /// The name.
    pub name: String,
}

/// What a container's spec says, as far as the checks need.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one fact per spec field the checks read"
)]
pub struct ContainerFacts {
    /// The container's name.
    pub name: String,
    /// An init container.
    pub init: bool,
    /// `image`.
    pub image: String,
    /// `readinessProbe` is set.
    pub has_readiness_probe: bool,
    /// `resources.limits.memory` is set.
    pub has_memory_limit: bool,
    /// `resources.requests.cpu` is set.
    pub has_cpu_request: bool,
    /// `resources.requests.memory` is set.
    pub has_memory_request: bool,
    /// `securityContext.runAsNonRoot`.
    pub run_as_non_root: Option<bool>,
    /// `securityContext.runAsUser`.
    pub run_as_user: Option<i64>,
    /// `securityContext.allowPrivilegeEscalation`.
    pub allow_privilege_escalation: Option<bool>,
    /// `securityContext.privileged`.
    pub privileged: Option<bool>,
}

/// What a workload's pod template says. No env value, command or volume content is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one fact per spec field the checks read"
)]
pub struct WorkloadFacts {
    /// Which workload.
    pub id: WorkloadId,
    /// `spec.replicas`; `None` when unset (the API default is 1). A `DaemonSet` has none.
    pub replicas: Option<i32>,
    /// The pod template's labels.
    pub labels: BTreeMap<String, String>,
    /// Pod-level `securityContext.runAsNonRoot`.
    pub pod_run_as_non_root: Option<bool>,
    /// Pod-level `securityContext.runAsUser`.
    pub pod_run_as_user: Option<i64>,
    /// `hostNetwork`.
    pub host_network: bool,
    /// `hostPID`.
    pub host_pid: bool,
    /// `hostIPC`.
    pub host_ipc: bool,
    /// A `hostPath` volume exists.
    pub host_path: bool,
    /// Containers and init containers.
    pub containers: Vec<ContainerFacts>,
}

/// One label requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Requirement {
    /// The key has one of the values.
    In(String, Vec<String>),
    /// The key is absent or has none of the values.
    NotIn(String, Vec<String>),
    /// The key is present.
    Exists(String),
    /// The key is absent.
    DoesNotExist(String),
}

/// A label selector that is set. All requirements must hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LabelSelector {
    /// `matchLabels`.
    pub labels: BTreeMap<String, String>,
    /// `matchExpressions`.
    pub expressions: Vec<Requirement>,
}

impl LabelSelector {
    /// Whether `labels` satisfy every requirement. An empty selector matches everything (observed:
    /// PDB API reference, "an empty ({}) selector will select all pods within the namespace").
    pub fn matches(&self, labels: &BTreeMap<String, String>) -> bool {
        self.labels.iter().all(|(k, v)| labels.get(k) == Some(v))
            && self.expressions.iter().all(|r| match r {
                Requirement::In(k, vs) => labels.get(k).is_some_and(|v| vs.contains(v)),
                Requirement::NotIn(k, vs) => labels.get(k).is_none_or(|v| !vs.contains(v)),
                Requirement::Exists(k) => labels.contains_key(k),
                Requirement::DoesNotExist(k) => !labels.contains_key(k),
            })
    }
}

/// A disruption budget's selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetSelector {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// `spec.selector`; `None` when null, which selects no pods (observed, same page).
    pub selector: Option<LabelSelector>,
}

/// The facts the checks run on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckInputs {
    /// The workloads.
    pub workloads: Vec<WorkloadFacts>,
    /// The disruption budgets, or why they were not read.
    pub budgets: Result<Vec<BudgetSelector>, String>,
}

/// One workload that fails a check, and what the spec shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckFinding {
    /// The workload.
    pub workload: WorkloadId,
    /// What the spec shows, for example the container names.
    pub detail: String,
}

/// Whether a check ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckStatus {
    /// It ran on every workload it applies to.
    Ran,
    /// It could not run, and why. Nothing is counted for it.
    Unsupported(String),
}

/// One check over all workloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    /// The check.
    pub check: CheckId,
    /// Whether it ran.
    pub status: CheckStatus,
    /// Workloads that fail and are not skipped.
    pub failing: Vec<CheckFinding>,
    /// Workloads that fail and are skipped.
    pub skipped: Vec<CheckFinding>,
    /// Workloads that pass.
    pub passing: Vec<WorkloadId>,
    /// Workloads the check does not apply to.
    pub not_applicable: Vec<WorkloadId>,
}

/// The skips: which check is skipped on which workload. Kept per context by the settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckSkips(pub BTreeSet<(CheckId, WorkloadId)>);

impl CheckSkips {
    /// Whether `check` is skipped on `workload`.
    pub fn contains(&self, check: CheckId, workload: &WorkloadId) -> bool {
        self.0.contains(&(check, workload.clone()))
    }

    /// The text kept in the settings: `check:Kind:namespace/name`. A namespace and a name cannot
    /// contain `:` or `/` (DNS-1123 labels and subdomains), so it splits back exactly.
    pub fn key_of(check: CheckId, w: &WorkloadId) -> String {
        format!(
            "{}:{}:{}/{}",
            check.key(),
            w.kind.name(),
            w.namespace,
            w.name
        )
    }

    /// The skips in a settings list; entries that are not valid keys are left out (the settings
    /// reader has already reported them).
    pub fn from_keys(keys: &[String]) -> Self {
        Self(keys.iter().filter_map(|k| Self::parse_key(k)).collect())
    }

    /// The settings list: one key per skip, sorted.
    pub fn to_keys(&self) -> Vec<String> {
        self.0.iter().map(|(c, w)| Self::key_of(*c, w)).collect()
    }

    /// Reads a settings text; `None` when it is not that shape or names an unknown check or kind.
    pub fn parse_key(text: &str) -> Option<(CheckId, WorkloadId)> {
        let mut parts = text.splitn(3, ':');
        let (check, kind, rest) = (parts.next()?, parts.next()?, parts.next()?);
        let (namespace, name) = rest.split_once('/')?;
        if namespace.is_empty() || name.is_empty() || name.contains('/') {
            return None;
        }
        Some((
            CheckId::from_key(check)?,
            WorkloadId {
                kind: CheckedKind::from_name(kind)?,
                namespace: namespace.to_owned(),
                name: name.to_owned(),
            },
        ))
    }
}

/// The result of every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// One row per check, in [`CheckId::ALL`] order.
    pub rows: Vec<CheckRow>,
    /// How many workloads were checked.
    pub workloads: usize,
}

/// What one workload's pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkloadChecks {
    /// Checks it fails and has not skipped.
    pub failing: Vec<(CheckId, String)>,
    /// Checks it fails and has skipped.
    pub skipped: Vec<(CheckId, String)>,
    /// Checks it passes.
    pub passing: usize,
    /// Checks that could not run, with the reason.
    pub unsupported: Vec<(CheckId, String)>,
}

impl CheckReport {
    /// Checks with at least one workload to look at (failing, not skipped).
    pub fn checks_to_look_at(&self) -> usize {
        self.rows.iter().filter(|r| !r.failing.is_empty()).count()
    }

    /// Every skip that matched a failing workload, as `(check, workload)`.
    pub fn applied_skips(&self) -> Vec<(CheckId, &WorkloadId)> {
        self.rows
            .iter()
            .flat_map(|r| r.skipped.iter().map(|f| (r.check, &f.workload)))
            .collect()
    }

    /// What one workload's pane shows. The same rows the screen counts.
    pub fn for_workload(&self, id: &WorkloadId) -> WorkloadChecks {
        let mut out = WorkloadChecks {
            failing: Vec::new(),
            skipped: Vec::new(),
            passing: 0,
            unsupported: Vec::new(),
        };
        for row in &self.rows {
            if let CheckStatus::Unsupported(reason) = &row.status {
                out.unsupported.push((row.check, reason.clone()));
                continue;
            }
            if let Some(f) = row.failing.iter().find(|f| &f.workload == id) {
                out.failing.push((row.check, f.detail.clone()));
            } else if let Some(f) = row.skipped.iter().find(|f| &f.workload == id) {
                out.skipped.push((row.check, f.detail.clone()));
            } else if row.passing.contains(id) {
                out.passing += 1;
            }
        }
        out
    }
}

enum Verdict {
    Pass,
    Fail(String),
    NotApplicable,
}

fn names(containers: &[&ContainerFacts]) -> String {
    containers
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn failing_containers(
    w: &WorkloadFacts,
    keep: impl Fn(&ContainerFacts) -> bool,
    init_too: bool,
) -> Vec<&ContainerFacts> {
    w.containers
        .iter()
        .filter(|c| (init_too || !c.init) && keep(c))
        .collect()
}

fn verdict_of(list: &[&ContainerFacts], what: &str) -> Verdict {
    if list.is_empty() {
        Verdict::Pass
    } else {
        Verdict::Fail(format!("{what}: {}", names(list)))
    }
}

/// Whether an image names a tag other than `latest`, or a digest. No tag means `latest` (observed:
/// images page). A colon only counts after the last `/`: in `host:5000/img` it is a port.
fn image_is_pinned(image: &str) -> bool {
    if image.contains("@sha256:") || image.contains("@sha512:") {
        return true;
    }
    let last = image.rsplit('/').next().unwrap_or(image);
    match last.split_once(':') {
        Some((_, tag)) => !tag.is_empty() && tag != "latest",
        None => false,
    }
}

fn restricted_root(w: &WorkloadFacts, c: &ContainerFacts) -> bool {
    let non_root = c.run_as_non_root.or(w.pod_run_as_non_root) == Some(true);
    let user_zero = c.run_as_user.or(w.pod_run_as_user) == Some(0);
    !non_root || user_zero
}

fn judge(check: CheckId, w: &WorkloadFacts, budgets: &[BudgetSelector]) -> Verdict {
    match check {
        CheckId::Replica => match w.id.kind {
            CheckedKind::DaemonSet => Verdict::NotApplicable,
            CheckedKind::Deployment | CheckedKind::StatefulSet => {
                if w.replicas.unwrap_or(1) == 1 {
                    Verdict::Fail("spec.replicas is 1".to_owned())
                } else {
                    Verdict::Pass
                }
            }
        },
        CheckId::Pdb => {
            let covered = budgets.iter().any(|b| {
                b.namespace == w.id.namespace
                    && b.selector.as_ref().is_some_and(|s| s.matches(&w.labels))
            });
            if covered {
                Verdict::Pass
            } else {
                Verdict::Fail("no budget in the namespace selects its pods".to_owned())
            }
        }
        CheckId::Probe => verdict_of(
            &failing_containers(w, |c| !c.has_readiness_probe, false),
            "without a readiness probe",
        ),
        CheckId::Limits => verdict_of(
            &failing_containers(w, |c| !c.has_memory_limit, true),
            "without a memory limit",
        ),
        CheckId::Requests => verdict_of(
            &failing_containers(w, |c| !c.has_cpu_request && !c.has_memory_request, true),
            "without CPU or memory requests",
        ),
        CheckId::Tag => verdict_of(
            &failing_containers(w, |c| !image_is_pinned(&c.image), true),
            "tag latest or none",
        ),
        CheckId::Root => verdict_of(
            &failing_containers(w, |c| restricted_root(w, c), true),
            "runAsNonRoot is not true",
        ),
        CheckId::Escalation => verdict_of(
            &failing_containers(w, |c| c.allow_privilege_escalation != Some(false), true),
            "allowPrivilegeEscalation is not false",
        ),
        CheckId::Host => {
            let mut found = Vec::new();
            if w.host_network {
                found.push("hostNetwork");
            }
            if w.host_pid {
                found.push("hostPID");
            }
            if w.host_ipc {
                found.push("hostIPC");
            }
            if w.host_path {
                found.push("a hostPath volume");
            }
            if found.is_empty() {
                Verdict::Pass
            } else {
                Verdict::Fail(found.join(", "))
            }
        }
        CheckId::Privileged => verdict_of(
            &failing_containers(w, |c| c.privileged == Some(true), true),
            "privileged",
        ),
    }
}

/// Runs every check on every workload and applies the skips. A skip is applied only where the
/// check fails: a skip on a passing workload changes nothing.
pub fn run_checks(inputs: &CheckInputs, skips: &CheckSkips) -> CheckReport {
    let mut workloads: Vec<&WorkloadFacts> = inputs.workloads.iter().collect();
    workloads.sort_by(|a, b| a.id.cmp(&b.id));
    let rows = CheckId::ALL
        .into_iter()
        .map(|check| {
            let budgets: &[BudgetSelector] = match (&inputs.budgets, check) {
                (Ok(b), _) => b,
                (Err(reason), CheckId::Pdb) => {
                    return CheckRow {
                        check,
                        status: CheckStatus::Unsupported(format!(
                            "disruption budgets were not read: {reason}"
                        )),
                        failing: Vec::new(),
                        skipped: Vec::new(),
                        passing: Vec::new(),
                        not_applicable: Vec::new(),
                    };
                }
                (Err(_), _) => &[],
            };
            let mut row = CheckRow {
                check,
                status: CheckStatus::Ran,
                failing: Vec::new(),
                skipped: Vec::new(),
                passing: Vec::new(),
                not_applicable: Vec::new(),
            };
            for w in &workloads {
                match judge(check, w, budgets) {
                    Verdict::Pass => row.passing.push(w.id.clone()),
                    Verdict::NotApplicable => row.not_applicable.push(w.id.clone()),
                    Verdict::Fail(detail) => {
                        let finding = CheckFinding {
                            workload: w.id.clone(),
                            detail,
                        };
                        if skips.contains(check, &w.id) {
                            row.skipped.push(finding);
                        } else {
                            row.failing.push(finding);
                        }
                    }
                }
            }
            row
        })
        .collect();
    CheckReport {
        rows,
        workloads: workloads.len(),
    }
}

#[cfg(test)]
mod tests;
