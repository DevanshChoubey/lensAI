//! The pure parts of a drain: which pods it evicts, what each eviction answer means, and the
//! words for the dry run and the outcome (rules A1, A4, A7). No call is made here.

use super::kube_error::CallError;
use kubecortex_core::{ActionOutcome, DryRun, QueryError, QueryErrorKind, Target};
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::kube;
use std::fmt;

/// The annotation the kubelet puts on the API-server mirror of a static pod.
const MIRROR_ANNOTATION: &str = "kubernetes.io/config.mirror";
/// `StatusCause.reason` the API server sets when a `PodDisruptionBudget` refuses an eviction.
const BUDGET_CAUSE: &str = "DisruptionBudget";

/// A pod a drain will evict.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PodRef {
    pub(super) namespace: String,
    pub(super) name: String,
    /// It has no controller, so nothing recreates it once it is evicted.
    pub(super) unmanaged: bool,
}

impl fmt::Display for PodRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.namespace, self.name)
    }
}

/// How many pods a drain leaves alone, by reason (what `kubectl drain` skips by default, plus
/// terminated pods).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Skipped {
    pub(super) daemon_sets: usize,
    pub(super) static_pods: usize,
    pub(super) terminated: usize,
    pub(super) terminating: usize,
}

/// The pods on a node, sorted into those a drain evicts and those it skips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Selection {
    /// Sorted by namespace, then name (rule A7).
    pub(super) evict: Vec<PodRef>,
    pub(super) skipped: Skipped,
}

/// Sorts `pods` (the pods whose `spec.nodeName` is the node). A pod is skipped when:
/// a `DaemonSet` is its controller (the `DaemonSet` would put it straight back), it is a mirror of
/// a static pod (the kubelet owns it; the API cannot delete it), it has terminated (phase
/// `Succeeded` or `Failed`), or it is already being deleted. Every other pod is evicted,
/// including one with no controller.
pub(super) fn select(pods: &[Pod]) -> Result<Selection, String> {
    let mut evict = Vec::new();
    let mut skipped = Skipped::default();
    for pod in pods {
        let (Some(name), Some(namespace)) = (&pod.metadata.name, &pod.metadata.namespace) else {
            return Err("a pod on the node has no name or namespace".to_owned());
        };
        let controller = pod
            .metadata
            .owner_references
            .iter()
            .flatten()
            .find(|owner| owner.controller == Some(true));
        let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
        let mirror = pod
            .metadata
            .annotations
            .as_ref()
            .is_some_and(|a| a.contains_key(MIRROR_ANNOTATION));
        if controller.is_some_and(|c| c.kind == "DaemonSet") {
            skipped.daemon_sets += 1;
        } else if mirror {
            skipped.static_pods += 1;
        } else if matches!(phase, Some("Succeeded" | "Failed")) {
            skipped.terminated += 1;
        } else if pod.metadata.deletion_timestamp.is_some() {
            skipped.terminating += 1;
        } else {
            evict.push(PodRef {
                namespace: namespace.clone(),
                name: name.clone(),
                unmanaged: controller.is_none(),
            });
        }
    }
    evict.sort();
    Ok(Selection { evict, skipped })
}

/// What the server answered to one eviction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Answer {
    /// 2xx: the eviction is accepted (or, in a dry run, would be).
    Accepted,
    /// 429: not now. `by_budget` is set when the server names a `PodDisruptionBudget`.
    Blocked { by_budget: bool, message: String },
    /// 404: the pod is already gone.
    Gone,
    /// Any other answer.
    Refused { code: u16, error: QueryError },
    /// No answer arrived: the eviction may or may not have happened.
    Unanswered(QueryError),
}

fn names_a_budget(error: &CallError) -> bool {
    let CallError::Kube(kube::Error::Api(status)) = error else {
        return false;
    };
    let cause = status
        .details
        .as_ref()
        .is_some_and(|d| d.causes.iter().any(|c| c.reason == BUDGET_CAUSE));
    cause
        || status
            .message
            .to_ascii_lowercase()
            .contains("disruption budget")
}

/// The meaning of one eviction call's result.
pub(super) fn classify(result: Result<(), CallError>, target: &Target) -> Answer {
    let error = match result {
        Ok(()) => return Answer::Accepted,
        Err(error) => error,
    };
    match error.status_code() {
        Some(429) => Answer::Blocked {
            by_budget: names_a_budget(&error),
            message: error.to_query_error(target).message,
        },
        Some(404) => Answer::Gone,
        Some(code) => Answer::Refused {
            code,
            error: error.to_query_error(target),
        },
        None => Answer::Unanswered(error.to_query_error(target)),
    }
}

/// The dry-run answers folded: who would be evicted, who is blocked, who is gone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Preview {
    pub(super) would_evict: Vec<PodRef>,
    /// `(pod, by_budget)`.
    pub(super) blocked: Vec<(PodRef, bool)>,
    pub(super) gone: Vec<PodRef>,
}

/// Folds the per-pod dry-run answers. Fails closed (rule A4): an answer that is neither an
/// acceptance, a block nor a missing pod means the eviction cannot be previewed. A 401 or 403
/// is the server refusing the verb (`Rejected`); any other code is `NotOffered`; no answer is
/// an error, because the preview is incomplete.
pub(super) fn fold_preview(answers: Vec<(PodRef, Answer)>) -> Result<Preview, Box<PreviewStop>> {
    let mut preview = Preview::default();
    for (pod, answer) in answers {
        match answer {
            Answer::Accepted => preview.would_evict.push(pod),
            Answer::Blocked { by_budget, .. } => preview.blocked.push((pod, by_budget)),
            Answer::Gone => preview.gone.push(pod),
            Answer::Refused { code, error } => {
                let refused_verb = match error.kind {
                    QueryErrorKind::Forbidden | QueryErrorKind::AuthExpired => true,
                    QueryErrorKind::Conflict
                    | QueryErrorKind::Refused
                    | QueryErrorKind::Unsupported
                    | QueryErrorKind::NotServed
                    | QueryErrorKind::ConnectionFailed
                    | QueryErrorKind::BadKubeconfig
                    | QueryErrorKind::Other => false,
                };
                return Err(Box::new(if refused_verb {
                    PreviewStop::Rejected(error)
                } else {
                    PreviewStop::NotOffered(format!(
                        "the server refused the eviction dry run for {pod} (HTTP {code}): {}",
                        error.message
                    ))
                }));
            }
            Answer::Unanswered(error) => return Err(Box::new(PreviewStop::Failed(error))),
        }
    }
    Ok(preview)
}

/// Why a drain cannot be previewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PreviewStop {
    /// The server would refuse.
    Rejected(QueryError),
    /// The server does not offer an eviction dry run.
    NotOffered(String),
    /// The preview did not finish.
    Failed(QueryError),
}

impl PreviewStop {
    /// As the `prepare` result's dry run, or the error when there is none.
    pub(super) fn into_dry_run(self) -> Result<DryRun, Box<QueryError>> {
        match self {
            Self::Rejected(error) => Ok(DryRun::Rejected(error)),
            Self::NotOffered(reason) => Ok(DryRun::NotOffered { reason }),
            Self::Failed(error) => Err(Box::new(error)),
        }
    }
}

fn pods(n: usize, adjective: &str) -> String {
    let adjective = if adjective.is_empty() {
        String::new()
    } else {
        format!("{adjective} ")
    };
    format!("{n} {adjective}pod{}", if n == 1 { "" } else { "s" })
}

/// `"3 DaemonSet-managed pods, 1 static pod"`, or `None` when nothing is skipped.
pub(super) fn skipped_text(skipped: &Skipped) -> Option<String> {
    let parts: Vec<String> = [
        (skipped.daemon_sets, "DaemonSet-managed"),
        (skipped.static_pods, "static"),
        (skipped.terminated, "terminated"),
        (skipped.terminating, "already-terminating"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, adjective)| pods(n, adjective))
    .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

const MAX_NAMED: usize = 10;

fn named<'a>(items: impl Iterator<Item = &'a PodRef>) -> String {
    let all: Vec<String> = items.map(ToString::to_string).collect();
    let shown = all
        .iter()
        .take(MAX_NAMED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match all.len().checked_sub(MAX_NAMED) {
        Some(more) if more > 0 => format!("{shown}, and {more} more"),
        _ => shown,
    }
}

/// The one summary the gate shows for a drain's dry run.
///
/// Evictions are previewed one at a time, each alone: a `PodDisruptionBudget` that allows one
/// more disruption can pass several pods in the preview and still block some when they run,
/// so the summary promises no count (rule A4, wave-3.md).
pub(super) fn dry_run_summary(
    node: &str,
    already_cordoned: bool,
    selection: &Selection,
    preview: &Preview,
) -> String {
    let cordon = if already_cordoned {
        format!("node {node} is already cordoned")
    } else {
        format!("cordon node {node}")
    };
    let mut parts = vec![format!("Server dry run accepted: {cordon}")];
    parts.push(if preview.would_evict.is_empty() {
        "no pod would be evicted".to_owned()
    } else {
        format!(
            "{} would be evicted: {}",
            pods(preview.would_evict.len(), ""),
            named(preview.would_evict.iter())
        )
    });
    let (budget, other): (Vec<_>, Vec<_>) = preview.blocked.iter().partition(|(_, b)| *b);
    if !budget.is_empty() {
        parts.push(format!(
            "{} blocked by a PodDisruptionBudget: {}",
            pods(budget.len(), ""),
            named(budget.iter().map(|(p, _)| p))
        ));
    }
    if !other.is_empty() {
        parts.push(format!(
            "{} refused with HTTP 429 (not reported as a budget): {}",
            pods(other.len(), ""),
            named(other.iter().map(|(p, _)| p))
        ));
    }
    if !preview.gone.is_empty() {
        parts.push(format!("{} already gone", pods(preview.gone.len(), "")));
    }
    if let Some(skipped) = skipped_text(&selection.skipped) {
        parts.push(format!("skipped: {skipped}"));
    }
    match preview.would_evict.iter().filter(|p| p.unmanaged).count() {
        0 => {}
        1 => parts.push("1 pod has no controller and will not be recreated".to_owned()),
        n => parts.push(format!(
            "{n} pods have no controller and will not be recreated"
        )),
    }
    format!(
        "{}. Evictions are previewed one by one against the pods as they are now: pods may \
         change before you confirm, the version binds the cordon only, and the server checks \
         every eviction again when it runs, so a budget can still block pods this preview \
         did not.",
        parts.join("; ")
    )
}

/// The real evictions folded into an outcome (rule A1): `Done` only when every pod is gone
/// or its eviction was accepted; otherwise `Partial` with one line per pod left.
pub(super) fn outcome(
    node: &str,
    skipped: &Skipped,
    answers: Vec<(PodRef, Answer)>,
) -> ActionOutcome {
    let (mut accepted, mut gone) = (0_usize, 0_usize);
    let mut remaining = Vec::new();
    for (pod, answer) in answers {
        match answer {
            Answer::Accepted => accepted += 1,
            Answer::Gone => gone += 1,
            Answer::Blocked {
                by_budget: true, ..
            } => {
                remaining.push(format!("{pod}: blocked by a PodDisruptionBudget"));
            }
            Answer::Blocked {
                by_budget: false,
                message,
            } => remaining.push(format!(
                "{pod}: the server answered HTTP 429 (not reported as a budget): {message}"
            )),
            Answer::Refused { code, error } => remaining.push(format!(
                "{pod}: the server refused the eviction (HTTP {code}): {}",
                error.message
            )),
            Answer::Unanswered(error) => remaining.push(format!(
                "{pod}: no answer from the server ({}); it may or may not have been evicted",
                error.message
            )),
        }
    }
    remaining.sort();
    let evictions = format!(
        "{accepted} eviction{}",
        if accepted == 1 { "" } else { "s" }
    );
    let mut parts = vec![format!(
        "Node {node} is cordoned and stays cordoned. {evictions} accepted by the server (a pod \
         ends after its own grace period)"
    )];
    if gone > 0 {
        parts.push(format!("{} already gone", pods(gone, "")));
    }
    if let Some(skipped) = skipped_text(skipped) {
        parts.push(format!("skipped: {skipped}"));
    }
    let done = parts.join("; ");
    if remaining.is_empty() {
        ActionOutcome::Done { summary: done }
    } else {
        ActionOutcome::Partial { done, remaining }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;
    use kubecortex_kube::k8s_openapi::serde_json::{Value, from_value, json};
    use kubecortex_kube::kube::core::Status;

    fn target() -> Target {
        Target {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: "Pod".to_owned(),
            name: Some("x".to_owned()),
        }
    }

    // provenance of the pod fixtures: derived from the Kubernetes API reference for core/v1 Pod
    // (ownerReferences[].controller, metadata.deletionTimestamp, status.phase) and the
    // `kubectl drain` documentation (DaemonSet-managed and mirror pods are skipped; the mirror
    // annotation `kubernetes.io/config.mirror` is the one the kubelet sets on a static pod's
    // mirror), via k8s-openapi 0.28 field docs and wave-3.md "Decisions"; read offline
    // 2026-11-29. All names are fictional.
    fn pod(name: &str, extra: &Value) -> Pod {
        let mut value = json!({
            "apiVersion": "v1", "kind": "Pod",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"nodeName": "node-a", "containers": [{"name": "c", "image": "i"}]},
            "status": {"phase": "Running"}
        });
        if let (Some(base), Some(add)) = (value.as_object_mut(), extra.as_object()) {
            for (k, v) in add {
                match (base.get_mut(k), v.as_object()) {
                    (Some(Value::Object(existing)), Some(more)) => {
                        existing.extend(more.clone());
                    }
                    _ => {
                        base.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        from_value(value).expect("fixture is a Pod")
    }

    fn owned_by(kind: &str, controller: bool) -> Value {
        json!({"metadata": {"ownerReferences": [{
            "apiVersion": "apps/v1", "kind": kind, "name": "owner",
            "uid": "00000000-0000-4000-8000-000000000009", "controller": controller
        }]}})
    }

    #[test]
    fn a_drain_skips_daemon_set_static_terminated_and_terminating_pods() {
        let pods = vec![
            pod("web-1", &owned_by("ReplicaSet", true)),
            pod("agent-1", &owned_by("DaemonSet", true)),
            pod(
                "kube-proxy-node-a",
                &json!({"metadata": {"annotations": {MIRROR_ANNOTATION: "h"}}}),
            ),
            pod("job-done", &json!({"status": {"phase": "Succeeded"}})),
            pod("job-bad", &json!({"status": {"phase": "Failed"}})),
            pod(
                "dying",
                &json!({"metadata": {"deletionTimestamp": "2026-01-02T03:04:05Z"}}),
            ),
            pod("loose", &json!({})),
            pod("web-0", &owned_by("StatefulSet", true)),
        ];
        let selection = select(&pods).expect("selection");
        let names: Vec<(&str, bool)> = selection
            .evict
            .iter()
            .map(|p| (p.name.as_str(), p.unmanaged))
            .collect();
        // Sorted by name; only `loose` has no controller.
        assert_eq!(names, [("loose", true), ("web-0", false), ("web-1", false)]);
        assert_eq!(
            selection.skipped,
            Skipped {
                daemon_sets: 1,
                static_pods: 1,
                terminated: 2,
                terminating: 1
            }
        );
    }

    #[test]
    fn only_the_controller_decides_daemon_set_ownership() {
        // provenance: derived from the ownerReferences field doc: `controller` marks the
        // managing owner; a DaemonSet that is a non-controller owner does not manage the pod.
        let pods = [pod("p", &owned_by("DaemonSet", false))];
        let selection = select(&pods).expect("selection");
        assert_eq!(selection.evict.len(), 1);
        assert!(selection.evict[0].unmanaged);
        assert_eq!(selection.skipped, Skipped::default());
    }

    #[test]
    fn a_pod_without_a_name_fails_the_selection() {
        let nameless: Pod = from_value(json!({"metadata": {"namespace": "shop"}})).expect("pod");
        assert!(select(&[nameless]).is_err());
    }

    fn status(code: u16, message: &str, cause: Option<&str>) -> Result<(), CallError> {
        let mut value =
            json!({"status": "Failure", "message": message, "reason": "x", "code": code});
        if let Some(reason) = cause {
            value["details"] = json!({"causes": [{"reason": reason, "message": "m"}]});
        }
        let status: Status = from_value(value).expect("fixture is a Status");
        Err(CallError::Kube(kube::Error::Api(Box::new(status))))
    }

    #[test]
    fn eviction_answers_have_one_meaning_each() {
        // provenance: derived from the Kubernetes eviction documentation ("API-initiated
        // eviction": 200/201 accepted, 429 Too Many Requests when a PodDisruptionBudget would
        // be violated or the request is rate limited, 500 on misconfiguration, 404 when the pod
        // is gone), read offline 2026-11-29 from memory of that page; the Status texts and
        // the `DisruptionBudget` cause string are `pending` until observed on a cluster.
        let t = target();
        assert_eq!(classify(Ok(()), &t), Answer::Accepted);
        let by_cause = classify(
            status(429, "Cannot evict pod", Some("DisruptionBudget")),
            &t,
        );
        assert!(
            matches!(
                by_cause,
                Answer::Blocked {
                    by_budget: true,
                    ..
                }
            ),
            "{by_cause:?}"
        );
        let by_text = classify(
            status(
                429,
                "Cannot evict pod as it would violate the pod's disruption budget.",
                None,
            ),
            &t,
        );
        assert!(
            matches!(
                by_text,
                Answer::Blocked {
                    by_budget: true,
                    ..
                }
            ),
            "{by_text:?}"
        );
        let rate = classify(status(429, "too many requests", None), &t);
        assert!(
            matches!(
                rate,
                Answer::Blocked {
                    by_budget: false,
                    ..
                }
            ),
            "{rate:?}"
        );
        assert_eq!(classify(status(404, "gone", None), &t), Answer::Gone);
        let refused = classify(status(403, "forbidden", None), &t);
        assert!(
            matches!(refused, Answer::Refused { code: 403, .. }),
            "{refused:?}"
        );
        let timed_out = classify(Err(CallError::TimedOut), &t);
        assert!(matches!(timed_out, Answer::Unanswered(_)), "{timed_out:?}");
    }

    fn p(name: &str, unmanaged: bool) -> PodRef {
        PodRef {
            namespace: "shop".to_owned(),
            name: name.to_owned(),
            unmanaged,
        }
    }

    fn forbidden() -> Answer {
        classify(status(403, "pods/eviction is forbidden", None), &target())
    }

    #[test]
    fn a_preview_folds_accepted_blocked_and_gone_pods() {
        let preview = fold_preview(vec![
            (p("a", false), Answer::Accepted),
            (
                p("b", true),
                Answer::Blocked {
                    by_budget: true,
                    message: String::new(),
                },
            ),
            (p("c", false), Answer::Gone),
        ])
        .expect("preview");
        assert_eq!(preview.would_evict, [p("a", false)]);
        assert_eq!(preview.blocked, [(p("b", true), true)]);
        assert_eq!(preview.gone, [p("c", false)]);
    }

    #[test]
    fn a_preview_that_cannot_be_made_fails_closed() {
        // 403 and 401 are the server refusing; other codes mean no eviction dry run; no answer
        // means an unfinished preview.
        let stop = fold_preview(vec![(p("a", false), forbidden())]).expect_err("stop");
        assert!(
            matches!(*stop, PreviewStop::Rejected(ref e) if e.kind == QueryErrorKind::Forbidden)
        );
        let other = classify(status(400, "dryRun not supported", None), &target());
        let stop = fold_preview(vec![(p("a", false), other)]).expect_err("stop");
        let PreviewStop::NotOffered(reason) = *stop else {
            panic!("expected NotOffered")
        };
        assert!(
            reason.contains("HTTP 400") && reason.contains("shop/a"),
            "{reason}"
        );
        let unanswered = classify(Err(CallError::TimedOut), &target());
        let stop = fold_preview(vec![(p("a", false), unanswered)]).expect_err("stop");
        assert!(stop.into_dry_run().is_err());
    }

    #[test]
    fn the_summary_names_pods_blocks_skips_and_the_limits_of_a_preview() {
        let selection = Selection {
            evict: vec![p("a", false), p("b", true), p("c", false)],
            skipped: Skipped {
                daemon_sets: 2,
                static_pods: 1,
                ..Skipped::default()
            },
        };
        let preview = Preview {
            would_evict: vec![p("a", false), p("b", true)],
            blocked: vec![(p("c", false), true)],
            gone: Vec::new(),
        };
        let text = dry_run_summary("node-a", false, &selection, &preview);
        assert!(text.starts_with("Server dry run accepted: cordon node node-a; 2 pods would be evicted: shop/a, shop/b"), "{text}");
        assert!(
            text.contains("1 pod blocked by a PodDisruptionBudget: shop/c"),
            "{text}"
        );
        assert!(
            text.contains("skipped: 2 DaemonSet-managed pods, 1 static pod"),
            "{text}"
        );
        assert!(
            text.contains("1 pod has no controller and will not be recreated"),
            "{text}"
        );
        assert!(
            text.contains("pods may change before you confirm"),
            "{text}"
        );
        assert!(text.contains("one by one"), "{text}");
        let already = dry_run_summary("node-a", true, &selection, &Preview::default());
        assert!(
            already.contains("node node-a is already cordoned; no pod would be evicted"),
            "{already}"
        );
    }

    #[test]
    fn long_lists_are_cut_and_say_how_many_more() {
        let many: Vec<PodRef> = (0..13).map(|i| p(&format!("p{i:02}"), false)).collect();
        let text = named(many.iter());
        assert!(text.ends_with("shop/p09, and 3 more"), "{text}");
    }

    #[test]
    fn every_pod_evicted_is_done_and_the_node_stays_cordoned() {
        let outcome = outcome(
            "node-a",
            &Skipped {
                daemon_sets: 1,
                ..Skipped::default()
            },
            vec![
                (p("a", false), Answer::Accepted),
                (p("b", false), Answer::Gone),
            ],
        );
        let ActionOutcome::Done { summary } = outcome else {
            panic!("expected Done")
        };
        assert!(summary.contains("1 eviction accepted"), "{summary}");
        assert!(summary.contains("1 pod already gone"), "{summary}");
        assert!(
            summary.contains("skipped: 1 DaemonSet-managed pod"),
            "{summary}"
        );
        assert!(summary.contains("stays cordoned"), "{summary}");
    }

    #[test]
    fn a_pod_left_behind_makes_the_drain_partial_with_a_sorted_reason_each() {
        let answers = vec![
            (p("a", false), Answer::Accepted),
            (
                p("c", false),
                Answer::Blocked {
                    by_budget: true,
                    message: "m".to_owned(),
                },
            ),
            (p("b", false), forbidden()),
            (p("d", false), classify(Err(CallError::TimedOut), &target())),
        ];
        let ActionOutcome::Partial { done, remaining } =
            outcome("node-a", &Skipped::default(), answers)
        else {
            panic!("expected Partial");
        };
        assert!(done.contains("1 eviction accepted"), "{done}");
        assert_eq!(remaining.len(), 3);
        assert!(
            remaining[0].starts_with("shop/b: the server refused the eviction (HTTP 403)"),
            "{remaining:?}"
        );
        assert_eq!(remaining[1], "shop/c: blocked by a PodDisruptionBudget");
        assert!(
            remaining[2].contains("may or may not have been evicted"),
            "{remaining:?}"
        );
    }

    #[test]
    fn a_drain_with_nothing_to_evict_is_done() {
        let ActionOutcome::Done { summary } = outcome("node-a", &Skipped::default(), Vec::new())
        else {
            panic!("expected Done");
        };
        assert!(summary.contains("0 evictions accepted"), "{summary}");
    }
}
