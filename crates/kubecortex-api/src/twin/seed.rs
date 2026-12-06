//! The fixture twin: the mock's staging-eu scenario (design/mock/index.html, read 2026-11-29),
//! fictional. Stands in for the detectors (task A8) until they are built. Every time is an offset
//! from `now`, which the mock draws as 14:06:12. Incident numbers are the mock's.
//!
//! Where the mock names a kind the closed `ResourceKind` does not have (Certificate, `HelmRelease`)
//! the finding names the object that does exist (the TLS Secret's metadata, the Deployment) and
//! carries the real kind in a reading. That is a recorded deviation, not a guess.

#![allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "fixture data reads best as one flat table"
)]

use super::data::TwinData;
use super::landing::{GitMark, GitMarks, mark_key};
use super::seed_data;
use kubecortex_core::{
    AnswerBlock, ContextId, ConversationId, DetectorKind, Diagnosis, Finding, FindingKey,
    FindingState, Freshness, Incident, IncidentId, IncidentProposal, IncidentState,
    InvestigationUse, NoAction, ObjectRef, ProposalId, ProposalKind, ProposalStatus, Reading,
    ReadingUnit, ReadingValue, ReleaseRef, ResourceKind, ResultScope, Source, SourceId, SourceKind,
    SourceTarget, Subject, TimelineEntry, TimelineKind, TwinSeverity,
};
use std::time::{Duration, SystemTime};

/// The fixture twin, ready to hand to `Api::with_twin_seed`.
#[derive(Debug)]
pub struct TwinSeed {
    pub(crate) data: TwinData,
    pub(crate) marks: GitMarks,
    pub(crate) now: SystemTime,
}

pub(super) fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

pub(super) fn obj(c: &str, kind: ResourceKind, ns: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(c),
        namespace: ns.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

fn reading(what: &str, value: ReadingValue, unit: ReadingUnit) -> Reading {
    Reading {
        what: what.to_owned(),
        value,
        unit,
    }
}

fn count(what: &str, n: i64) -> Reading {
    reading(what, ReadingValue::Int(n), ReadingUnit::Count)
}

fn text(what: &str, value: &str) -> Reading {
    reading(
        what,
        ReadingValue::Text(value.to_owned()),
        ReadingUnit::None,
    )
}

/// Builds the diagnosis claims of one incident.
struct Claims {
    now: SystemTime,
    sources: Vec<Source>,
    blocks: Vec<AnswerBlock>,
}

impl Claims {
    fn new(now: SystemTime) -> Self {
        Self {
            now,
            sources: Vec::new(),
            blocks: Vec::new(),
        }
    }

    fn claim(
        mut self,
        words: &str,
        kind: SourceKind,
        target: SourceTarget,
        label: &str,
        ago: u64,
        snapshot: bool,
    ) -> Self {
        let at = self.now - Duration::from_secs(ago);
        let id = SourceId(
            u32::try_from(self.sources.len())
                .unwrap_or(u32::MAX)
                .saturating_add(1),
        );
        self.sources.push(Source {
            id,
            kind,
            target,
            label: label.to_owned(),
            freshness: if snapshot {
                Freshness::Snapshot { at }
            } else {
                Freshness::Live
            },
            scope: ResultScope::Complete,
            read_at: at,
        });
        self.blocks.push(AnswerBlock::Claim {
            text: words.to_owned(),
            sources: vec![id],
        });
        self
    }

    fn unknown(mut self, words: &str) -> Self {
        if !words.is_empty() {
            self.blocks.push(AnswerBlock::NotEstablished {
                text: words.to_owned(),
            });
        }
        self
    }

    fn done(self, tool_calls: u32, seconds: u32) -> Diagnosis {
        let oldest = self
            .sources
            .iter()
            .map(|s| s.freshness)
            .reduce(Freshness::least_fresh);
        Diagnosis {
            blocks: self.blocks,
            oldest,
            reads: self.sources,
            used: InvestigationUse {
                tool_calls,
                seconds,
                tokens: None,
            },
            host: super::seed_data::HOST.to_owned(),
            written_at: self.now,
        }
    }
}

fn entry(
    now: SystemTime,
    ago: u64,
    kind: TimelineKind,
    who: Subject,
    words: &str,
) -> TimelineEntry {
    TimelineEntry {
        at: now - Duration::from_secs(ago),
        kind,
        who,
        text: words.to_owned(),
    }
}

struct Seeding {
    now: SystemTime,
    data: TwinData,
}

impl Seeding {
    #[allow(clippy::too_many_arguments, reason = "one row of the mock's table")]
    fn finding(
        &mut self,
        detector: DetectorKind,
        object: ObjectRef,
        incident: u32,
        first: u64,
        readings: Vec<Reading>,
        state: FindingState,
    ) {
        let key = FindingKey::new(&object.context, detector, &object);
        let now = self.now;
        self.data.findings.insert(
            key.clone(),
            Finding {
                key,
                detector,
                context: object.context.clone(),
                namespace: object.namespace.clone(),
                severity: detector.severity(),
                first_seen: now - Duration::from_secs(first),
                last_seen: now - Duration::from_secs(60),
                checked_at: now - Duration::from_secs(60),
                freshness: Freshness::Live,
                readings,
                state,
                incident: Some(IncidentId(incident)),
                object,
            },
        );
    }

    fn incident(&mut self, id: u32, head: Head, state: IncidentState) -> &mut Incident {
        let now = self.now;
        let keys = self
            .data
            .findings
            .values()
            .filter(|f| f.incident == Some(IncidentId(id)))
            .map(|f| f.key.clone())
            .collect();
        let severity = self
            .data
            .findings
            .values()
            .filter(|f| f.incident == Some(IncidentId(id)))
            .map(|f| f.severity)
            .max()
            .unwrap_or(TwinSeverity::Info);
        let incident = Incident {
            id: IncidentId(id),
            code: IncidentId(id).code(),
            title: head.title.to_owned(),
            subtitle: head.subtitle.to_owned(),
            context: ctx(head.context),
            namespace: head.namespace.map(str::to_owned),
            severity,
            state,
            findings: keys,
            opened: now - Duration::from_secs(head.opened_ago),
            timeline: Vec::new(),
            diagnosis: None,
            proposal: None,
            suppressed_until: None,
            fix_as_text: None,
        };
        self.data
            .incidents
            .entry(IncidentId(id))
            .or_insert(incident)
    }
}

struct Head {
    title: &'static str,
    subtitle: &'static str,
    context: &'static str,
    namespace: Option<&'static str>,
    opened_ago: u64,
}

fn proposal(
    now: SystemTime,
    incident: u32,
    context: &str,
    namespace: &str,
    kind: ProposalKind,
    title: &str,
    why: &str,
    ago: u64,
) -> IncidentProposal {
    IncidentProposal {
        proposal: kubecortex_core::Proposal {
            id: ProposalId(0),
            conversation: ConversationId(u64::from(incident)),
            context: ctx(context),
            namespace: Some(namespace.to_owned()),
            kind,
            title: title.to_owned(),
            why: why.to_owned(),
            proposed_at: now - Duration::from_secs(ago),
        },
        status: ProposalStatus::Ready,
    }
}

impl TwinSeed {
    /// The mock's staging-eu twin at `now`: seven incidents on three contexts, findings, coverage
    /// with a forbidden namespace and a signed-out context, memory, routine checks and activity.
    /// The twin is `NotStarted`, as every launch is (Wave 8 O2).
    pub fn staging_eu(now: SystemTime) -> Self {
        let mut s = Seeding {
            now,
            data: TwinData::default(),
        };
        seed_gateway(&mut s);
        seed_node_and_image(&mut s);
        seed_others(&mut s);
        seed_data::fill(&mut s.data, now);
        let marks = GitMarks {
            known: true,
            ..GitMarks::default()
        };
        Self {
            data: s.data,
            marks,
            now,
        }
    }

    /// Marks `namespace/name` on `context` as managed from Git by `manager`. With a repository
    /// the proposal lands as a pull request (or a patch when `host_supported` is false); without
    /// one the source is not resolved (O14).
    #[must_use]
    pub fn with_git_mark(
        mut self,
        context: &str,
        namespace: Option<&str>,
        name: &str,
        mark: (kubecortex_core::GitOpsManager, Option<&str>, bool),
    ) -> Self {
        self.marks.table.insert(
            mark_key(context, namespace, name),
            GitMark {
                manager: mark.0,
                repository: mark.1.map(str::to_owned),
                host_supported: mark.2,
            },
        );
        self
    }

    /// Spends `n` investigations of `context` at the start of the budget window, so its budget
    /// shows used (the mock's "Budget used up" state).
    #[must_use]
    pub fn with_spent(mut self, context: &str, n: u32) -> Self {
        for _ in 0..n {
            self.data.spend.push(super::data::Spend {
                context: ctx(context),
                at: self.now - Duration::from_secs(120),
                tokens: None,
            });
        }
        self
    }

    /// Marks `context` stale since `since_ago` seconds before now (the mock's "Context stale").
    #[must_use]
    pub fn with_stale(mut self, context: &str, since_ago: u64) -> Self {
        self.data
            .stale
            .insert(ctx(context), self.now - Duration::from_secs(since_ago));
        self
    }

    /// The twin starts `Running` (the fixture's state after Start was pressed).
    #[must_use]
    pub fn running(mut self) -> Self {
        self.data.run = kubecortex_core::TwinRun::Running;
        self.data.last_ran = Some(self.now - Duration::from_secs(60));
        self
    }

    /// Replaces the model-failure flag: the last press got no answer since `ago` seconds ago.
    #[must_use]
    pub fn with_model_unreachable(mut self, ago: u64) -> Self {
        self.data.model_unreachable = Some(self.now - Duration::from_secs(ago));
        self
    }
}

fn seed_gateway(s: &mut Seeding) {
    let now = s.now;
    let (c, ns) = ("staging-eu", Some("payments"));
    for (pod, restarts) in [
        ("payments-gateway-66b4d7c8f-lm5sd", 17),
        ("payments-gateway-66b4d7c8f-x2v9p", 16),
    ] {
        s.finding(
            DetectorKind::CrashLoop,
            obj(c, ResourceKind::Pod, ns, pod),
            411,
            3_124,
            vec![
                text("status", "CrashLoopBackOff"),
                count("restarts", restarts),
            ],
            FindingState::Open,
        );
    }
    s.finding(
        DetectorKind::RolloutStuck,
        obj(c, ResourceKind::Deployment, ns, "payments-gateway"),
        411,
        3_100,
        vec![count("available replicas", 1), count("desired replicas", 3)],
        FindingState::Open,
    );
    let release = ReleaseRef {
        context: ctx(c),
        namespace: "payments".to_owned(),
        name: "payments-gateway".to_owned(),
    };
    let diagnosis = Claims::new(now)
        .claim("Two of three pods crash on start with exit code 1, 17 and 16 restarts.", SourceKind::Pods, SourceTarget::Object(obj(c, ResourceKind::Pod, ns, "payments-gateway-66b4d7c8f-lm5sd")), "Pod status, container gateway", 2_950, false)
        .claim("The last log line says the database host refuses connections: dial tcp ledger-db.example.com:5432, connection refused.", SourceKind::Logs, SourceTarget::Object(obj(c, ResourceKind::Pod, ns, "payments-gateway-66b4d7c8f-lm5sd")), "Logs, last 50 lines of container gateway", 2_947, false)
        .claim("Helm revision 15 changed 1 object, the Deployment payments-gateway, and its LEDGER_DB_HOST is now ledger-db.example.com.", SourceKind::HelmChanges, SourceTarget::Release(release.clone()), "Helm changes, revision 14 to 15 (object list only, no values)", 2_931, true)
        .claim("The payments namespace denies egress by default and has no rule allowing that host.", SourceKind::NetworkPolicies, SourceTarget::Object(obj(c, ResourceKind::NetworkPolicy, ns, "payments-default-deny")), "Policy spec", 2_922, false)
        .claim("The deployment has 1 of 3 replicas available; the available one is the pod from revision 14, 9 days old.", SourceKind::Workload, SourceTarget::Object(obj(c, ResourceKind::Deployment, ns, "payments-gateway")), "Deployment status", 2_918, false)
        .unknown("Whether the external host is meant to be reachable from payments. The twin cannot tell from the cluster; the owner (label team=payments-core) can.")
        .done(9, 179);
    let rollback = proposal(
        now,
        411,
        c,
        "payments",
        ProposalKind::HelmRollback { release, to: 14 },
        "Roll back payments-gateway to revision 14",
        "Revision 15 changed the Deployment's database host and the new pods crash on start.",
        2_900,
    );
    let i = s.incident(
        411,
        Head {
            title: "payments-gateway crash loops since Helm revision 15",
            subtitle: "payments, 2 of 3 pods crashing, 1 of 3 deployment replicas available",
            context: c,
            namespace: ns,
            opened_ago: 3_124,
        },
        IncidentState::ProposalReady,
    );
    i.diagnosis = Some(diagnosis);
    i.proposal = Some(rollback);
    i.timeline = vec![
        entry(
            now,
            3_124,
            TimelineKind::Detected,
            Subject::Twin,
            "Crash-loop detector found Pod payments-gateway-66b4d7c8f-lm5sd in CrashLoopBackOff with 5 restarts. No model was used.",
        ),
        entry(
            now,
            3_091,
            TimelineKind::Investigated,
            Subject::Local,
            "Investigation started. Budget: 20 tool calls, 6 minutes.",
        ),
        entry(
            now,
            2_912,
            TimelineKind::Investigated,
            Subject::Twin,
            "Diagnosis written from 5 readings, 9 tool calls, 2 min 59 s.",
        ),
        entry(
            now,
            2_900,
            TimelineKind::Proposed,
            Subject::Twin,
            "Proposed: roll back payments-gateway to revision 14.",
        ),
    ];
}

fn seed_node_and_image(s: &mut Seeding) {
    let now = s.now;
    let c = "staging-eu";
    s.finding(
        DetectorKind::NodeDown,
        obj(c, ResourceKind::Node, None, "ip-10-4-1-90.example.internal"),
        414,
        102,
        vec![
            text("Ready condition", "Unknown"),
            count("pods on the node", 58),
        ],
        FindingState::Open,
    );
    let i = s.incident(
        414,
        Head {
            title: "Node ip-10-4-1-90 is NotReady",
            subtitle: "cluster-scoped, kubelet stopped posting status, 0 of 58 pods",
            context: c,
            namespace: None,
            opened_ago: 102,
        },
        IncidentState::New,
    );
    i.timeline = vec![entry(
        now,
        102,
        TimelineKind::Detected,
        Subject::Twin,
        "Node detector: Ready condition Unknown for more than 60 seconds. No model was used.",
    )];

    let ns = Some("ledger-sync");
    s.finding(
        DetectorKind::ImagePull,
        obj(c, ResourceKind::Pod, ns, "ledger-sync-api-84cf6d5b9-pp3fj"),
        413,
        452,
        vec![text("status", "ImagePullBackOff")],
        FindingState::Open,
    );
    let diagnosis = Claims::new(now)
        .claim("The pod cannot pull its image: tag 1.9.0-rc2 not found.", SourceKind::Pods, SourceTarget::Object(obj(c, ResourceKind::Pod, ns, "ledger-sync-api-84cf6d5b9-pp3fj")), "Pod status and events", 354, false)
        .claim("Revision 3 set the image; revision 2 used 1.8.4.", SourceKind::HelmRelease, SourceTarget::Release(ReleaseRef { context: ctx(c), namespace: "ledger-sync".to_owned(), name: "ledger-sync".to_owned() }), "Helm history", 346, true)
        .unknown("Whether the migration in 1.9.0-rc2 has already run against the database. The twin has no read access to it.")
        .done(5, 106);
    let i = s.incident(
        413,
        Head {
            title: "ledger-sync-api cannot pull image 1.9.0-rc2",
            subtitle: "ledger-sync, tag not found in registry.example.com, 0 of 1 available",
            context: c,
            namespace: ns,
            opened_ago: 452,
        },
        IncidentState::WaitingOnYou {
            question: "The runbook \"ledger-sync rollback: ask ledger-core first\" says to ask the owners before any rollback. Is it safe to roll ledger-sync back to revision 2 (image 1.8.4)?".to_owned(),
        },
    );
    i.diagnosis = Some(diagnosis);
    i.timeline = vec![
        entry(
            now,
            452,
            TimelineKind::Detected,
            Subject::Twin,
            "Image-pull detector: Deployment ledger-sync-api has 0 of 1 available, ImagePullBackOff. No model was used.",
        ),
        entry(
            now,
            430,
            TimelineKind::Investigated,
            Subject::Local,
            "Investigation started.",
        ),
        entry(
            now,
            324,
            TimelineKind::Investigated,
            Subject::Twin,
            "Diagnosis written from 2 readings.",
        ),
        entry(
            now,
            317,
            TimelineKind::Waiting,
            Subject::Twin,
            "No proposal: the runbook for ledger-sync says to ask its owners first.",
        ),
    ];
}

fn seed_others(s: &mut Seeding) {
    let now = s.now;
    let c = "staging-eu";
    // INC-0408, prod-payments: a certificate. `ResourceKind` has no Certificate, so the finding
    // names the TLS Secret (metadata only) and says so in a reading.
    s.finding(
        DetectorKind::CertificateExpiry,
        obj(
            "prod-payments",
            ResourceKind::Secret,
            Some("checkout"),
            "checkout-api-tls",
        ),
        408,
        29_169,
        vec![
            text("Certificate", "checkout-api-tls"),
            count("days left", 11),
        ],
        FindingState::Open,
    );
    let i = s.incident(
        408,
        Head {
            title: "Certificate checkout-api-tls expires in 11 days",
            subtitle: "checkout, not after 2026-12-10 06:00 UTC, renewal has not started",
            context: "prod-payments",
            namespace: Some("checkout"),
            opened_ago: 29_169,
        },
        IncidentState::WaitingOnYou {
            question: "Renew certificate checkout-api-tls with cert-manager. The twin can describe this fix but has no proposal kind for it, so it cannot prepare it.".to_owned(),
        },
    );
    i.fix_as_text = Some("Renew certificate checkout-api-tls (cert-manager). It does not restart pods; they pick the new certificate up on their next restart.".to_owned());
    i.timeline = vec![entry(
        now,
        29_169,
        TimelineKind::Detected,
        Subject::Twin,
        "Certificate-expiry check (every 6 hours): 1 certificate within 30 days. No model was used.",
    )];

    // INC-0409: Helm release stuck, reopened.
    s.finding(
        DetectorKind::HelmReleaseStuck,
        obj(
            c,
            ResourceKind::Deployment,
            Some("ledger-sync"),
            "ledger-sync-api",
        ),
        409,
        480,
        vec![
            text("Helm release", "ledger-sync"),
            text("status", "pending-upgrade"),
            count("revision", 3),
        ],
        FindingState::Open,
    );
    let i = s.incident(
        409,
        Head {
            title: "Helm release ledger-sync stuck in pending-upgrade",
            subtitle: "ledger-sync, revision 3, reopened after closing",
            context: c,
            namespace: Some("ledger-sync"),
            opened_ago: 9_962,
        },
        IncidentState::Reopened,
    );
    i.timeline = vec![
        entry(
            now,
            9_962,
            TimelineKind::Detected,
            Subject::Twin,
            "Helm detector: release ledger-sync in pending-upgrade for 10 minutes.",
        ),
        entry(
            now,
            9_702,
            TimelineKind::Proposed,
            Subject::Twin,
            "Proposed: retry the release. Dry run passed.",
        ),
        entry(
            now,
            9_310,
            TimelineKind::Approved,
            Subject::Local,
            "Approved by you.",
        ),
        entry(
            now,
            9_292,
            TimelineKind::Applied,
            Subject::Engine,
            "Applied: release retried.",
        ),
        entry(
            now,
            8_772,
            TimelineKind::Verified,
            Subject::Engine,
            "Verified: release deployed, Deployment 1 of 1 available.",
        ),
        entry(
            now,
            5_172,
            TimelineKind::Closed,
            Subject::Engine,
            "Closed after the signal stayed clear for 1 hour.",
        ),
        entry(
            now,
            480,
            TimelineKind::Reopened,
            Subject::Engine,
            "Reopened, not a new incident, so its history stays together: the release is in pending-upgrade again at revision 3.",
        ),
    ];

    // INC-0412: a restart inside its baseline, closed with its reason.
    s.finding(
        DetectorKind::Restart,
        obj(
            c,
            ResourceKind::Pod,
            Some("checkout"),
            "checkout-api-7d9f8c6b5-k7c2n",
        ),
        412,
        1_449,
        vec![count("restarts today", 1)],
        FindingState::Open,
    );
    let i = s.incident(
        412,
        Head {
            title: "checkout-api pod restarted once",
            subtitle: "checkout, 1 restart of container mesh-proxy",
            context: c,
            namespace: Some("checkout"),
            opened_ago: 1_449,
        },
        IncidentState::NoActionNeeded {
            reason: NoAction::WithinBaseline {
                measure: "restarts a day".to_owned(),
                low: 0,
                high: 2,
                days: 14,
            },
        },
    );
    i.timeline = vec![
        entry(
            now,
            1_449,
            TimelineKind::Detected,
            Subject::Twin,
            "Restart detector: Pod checkout-api-7d9f8c6b5-k7c2n restarted. No model was used.",
        ),
        entry(
            now,
            1_422,
            TimelineKind::Investigated,
            Subject::Engine,
            "Compared with Memory: 1 restart is inside the baseline of 0 to 2 a day. No model was used.",
        ),
        entry(
            now,
            1_317,
            TimelineKind::Closed,
            Subject::Engine,
            "Closed with no action. Reason recorded.",
        ),
    ];

    // INC-0410: OOM kills, fix applied, watching.
    s.finding(
        DetectorKind::OomKill,
        obj(
            c,
            ResourceKind::Pod,
            Some("checkout"),
            "cart-worker-5c8b7f9d4-tq8vr",
        ),
        410,
        7_432,
        vec![count("OOMKilled in 2 hours", 3)],
        FindingState::Open,
    );
    let i = s.incident(
        410,
        Head {
            title: "cart-worker pod killed for memory three times",
            subtitle: "checkout, limit raised 160 MiB to 256 MiB, re-check pending",
            context: c,
            namespace: Some("checkout"),
            opened_ago: 7_432,
        },
        IncidentState::Monitoring {
            until: now + Duration::from_mins(15),
        },
    );
    i.timeline = vec![
        entry(
            now,
            7_432,
            TimelineKind::Detected,
            Subject::Twin,
            "OOM detector: 3 OOMKilled in 2 hours on Pod cart-worker-5c8b7f9d4-tq8vr. No model was used.",
        ),
        entry(
            now,
            7_000,
            TimelineKind::Proposed,
            Subject::Twin,
            "Proposed: raise the memory limit of cart-worker from 160 MiB to 256 MiB.",
        ),
        entry(
            now,
            6_302,
            TimelineKind::Approved,
            Subject::Local,
            "Approved by you.",
        ),
        entry(
            now,
            6_282,
            TimelineKind::Applied,
            Subject::Engine,
            "Applied: Deployment cart-worker patched, pods replaced.",
        ),
        entry(
            now,
            6_252,
            TimelineKind::Waiting,
            Subject::Twin,
            "Verifying: no OOMKilled until the re-check closes it; a repeat reopens it.",
        ),
    ];
}
