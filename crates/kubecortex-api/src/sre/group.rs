//! Grouping: findings become issues by shared cause, deterministically (design section 2 and
//! "Grouping precedence"). A finding joins one issue only, by the first key that applies: node
//! down or pressure, then missing reference, then failing dependency, then owner. Identity is
//! (context, key kind, key subject). Nothing is grouped by name similarity: an unknown owner makes
//! the finding its own issue.

use kubecortex_core::sre::{DetectorKind, Finding, FindingState, GroupKind, IssueId, ReadingValue};
use kubecortex_core::{ContextId, ObjectRef, ResourceKind};
use std::collections::{BTreeMap, BTreeSet};

/// How objects relate, as the collector read them. Absent entries mean "not known", and the
/// finding then falls through to the next key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    /// Pod to the node it runs on.
    pub node_of: BTreeMap<ObjectRef, String>,
    /// Pod to its controlling workload (through its `ReplicaSet`); never guessed from names.
    pub owner_of: BTreeMap<ObjectRef, ObjectRef>,
    /// Object to the failing thing it depends on, as text (a Service with no ready pods, an
    /// operator resource whose condition is false). The text matches the dependency's own
    /// finding's subject.
    pub depends_on: BTreeMap<ObjectRef, String>,
}

/// Findings that share a cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The context.
    pub context: ContextId,
    /// What they share.
    pub kind: GroupKind,
    /// The shared thing as text.
    pub subject: String,
    /// The findings, sorted by severity (highest first) then key.
    pub findings: Vec<Finding>,
}

impl Group {
    /// The issue id this group becomes.
    pub fn id(&self) -> IssueId {
        IssueId::new(&self.context, self.kind, &self.subject)
    }
}

/// An object as text: `Kind namespace/name` or `Kind name`.
pub fn object_text(o: &ObjectRef) -> String {
    match &o.namespace {
        Some(ns) => format!("{} {ns}/{}", o.kind.as_str(), o.name),
        None => format!("{} {}", o.kind.as_str(), o.name),
    }
}

fn is_node_finding(f: &Finding) -> bool {
    match f.detector {
        DetectorKind::NodeDown | DetectorKind::NodePressure => f.object.kind == ResourceKind::Node,
        DetectorKind::CrashLoop
        | DetectorKind::ImagePull
        | DetectorKind::PendingPod
        | DetectorKind::RolloutStuck
        | DetectorKind::OomKill
        | DetectorKind::Restart
        | DetectorKind::ProbeFailing
        | DetectorKind::HelmReleaseStuck
        | DetectorKind::CertificateExpiry
        | DetectorKind::EventSpike
        | DetectorKind::RiskyConfig
        | DetectorKind::VersionSupport
        | DetectorKind::PvcNearFull
        | DetectorKind::BrokenReference
        | DetectorKind::StuckDeleting
        | DetectorKind::LoadBalancerNoAddress
        | DetectorKind::VolumeLost
        | DetectorKind::DisruptionBudgetBlocking
        | DetectorKind::OperatorConditionFalse
        | DetectorKind::AggregatedApiUnavailable
        | DetectorKind::AdmissionRefused
        | DetectorKind::StuckAfterScheduling
        | DetectorKind::KubeletSkew => false,
    }
}

fn reading_text<'a>(f: &'a Finding, what: &str) -> Option<&'a str> {
    f.readings
        .iter()
        .find(|r| r.what == what)
        .and_then(|r| match &r.value {
            ReadingValue::Text(t) => Some(t.as_str()),
            ReadingValue::Int(_) | ReadingValue::Time(_) => None,
        })
}

type Keyed<'a> = Vec<(&'a Finding, (GroupKind, String))>;

/// A workload's own finding joins the pods it controls when they share one issue.
fn join_workloads(keyed: &mut Keyed<'_>, links: &Links) {
    let mut pod_groups: BTreeMap<&ObjectRef, BTreeSet<(GroupKind, String)>> = BTreeMap::new();
    for (f, key) in keyed.iter() {
        if let Some(owner) = links.owner_of.get(&f.object) {
            pod_groups.entry(owner).or_default().insert(key.clone());
        }
    }
    for (f, key) in keyed.iter_mut() {
        if let Some(groups) = pod_groups.get(&f.object)
            && groups.len() == 1
            && let Some(only) = groups.iter().next()
        {
            *key = only.clone();
        }
    }
}

/// Groups `findings` (only `Open` ones are grouped; a `Waiting` or `Cleared` finding is left out).
/// Output is sorted by (kind, subject) and each group's findings by severity then key (rule A7).
pub fn group_findings(findings: &[Finding], links: &Links) -> Vec<Group> {
    let open: Vec<&Finding> = findings
        .iter()
        .filter(|f| f.state == FindingState::Open)
        .collect();
    let down_nodes: BTreeSet<(&ContextId, &str)> = open
        .iter()
        .filter(|f| is_node_finding(f))
        .map(|f| (&f.context, f.object.name.as_str()))
        .collect();
    // Missing targets per referring object, smallest first (deterministic).
    let mut missing: BTreeMap<&ObjectRef, BTreeSet<&str>> = BTreeMap::new();
    for f in open
        .iter()
        .filter(|f| f.detector == DetectorKind::BrokenReference)
    {
        if let Some(target) = reading_text(f, "Missing") {
            missing.entry(&f.object).or_default().insert(target);
        }
    }
    let direct = |f: &Finding| -> Option<(GroupKind, String)> {
        if is_node_finding(f) {
            return Some((GroupKind::Node, f.object.name.clone()));
        }
        if let Some(node) = links.node_of.get(&f.object)
            && down_nodes.contains(&(&f.context, node.as_str()))
        {
            return Some((GroupKind::Node, node.clone()));
        }
        if let Some(target) = missing.get(&f.object).and_then(|t| t.iter().next()) {
            return Some((GroupKind::MissingReference, (*target).to_owned()));
        }
        if f.detector == DetectorKind::OperatorConditionFalse
            && let Some(resource) = reading_text(f, "Resource")
        {
            return Some((GroupKind::FailingDependency, resource.to_owned()));
        }
        if let Some(dep) = links.depends_on.get(&f.object) {
            return Some((GroupKind::FailingDependency, dep.clone()));
        }
        links
            .owner_of
            .get(&f.object)
            .map(|o| (GroupKind::Owner, object_text(o)))
    };
    let mut keyed: Keyed<'_> = open
        .iter()
        .map(|f| {
            (
                *f,
                direct(f).unwrap_or_else(|| (GroupKind::Owner, object_text(&f.object))),
            )
        })
        .collect();
    join_workloads(&mut keyed, links);
    let mut by_key: BTreeMap<(GroupKind, String, &ContextId), Vec<Finding>> = BTreeMap::new();
    for (f, (kind, subject)) in keyed {
        by_key
            .entry((kind, subject, &f.context))
            .or_default()
            .push(f.clone());
    }
    by_key
        .into_iter()
        .map(|((kind, subject, context), mut fs)| {
            fs.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.key.cmp(&b.key)));
            Group {
                context: context.clone(),
                kind,
                subject,
                findings: fs,
            }
        })
        .collect()
}
