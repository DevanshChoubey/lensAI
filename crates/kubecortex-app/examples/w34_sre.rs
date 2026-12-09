//! Renders the Wave 34 SRE agent screens to PNG, one file per state of the mock, for comparing with
//! `design/mock/index.html` (rule F6): `cargo run -p kubecortex-app --example w34_sre`. Files go to
//! the directory in `W34_OUT` (default `/tmp/claude-1000/s/868911555718/scratchpad/w34`), named
//! after the mock state they match (`list_running.png`, `issue_page_r1.png`, ...; the list is in
//! `main`).
//!
//! Headless over `FixtureBackend` (fictional data) with a fixed clock (2026-12-09 14:06:10 UTC, the
//! mock's "now"). The issues are the mock's r1 to r10, c1, c2 and d1 built from the core types; the
//! "Running" states record a scripted detection pass (`App::with_sre_pass`), because no collector
//! exists yet. No real AI command is found or run: the triage service's `PATH` is a folder this
//! example fills with two tiny `/bin/sh` scripts named `claude` and `codex`, and the MCP socket and
//! the agent's files live in that folder too. Rendered with `egui_kittest`'s wgpu renderer; it needs
//! a wgpu adapter. No test and no gate uses it. Unix only (the fake programs are shell scripts).

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{
    Harness,
    kittest::{NodeT as _, Queryable},
};
use kubecortex_api::sre::detect::{Coverage, Detection, Outcome};
use kubecortex_api::sre::persist::{AgentState, SreStore};
use kubecortex_api::sre::{IssueBook, Links, Run, TriageService};
use kubecortex_api::{
    FixtureBackend, InstallError, LocalTerminalConfig, SearchPaths, SettingsStore, Tool,
    ToolboxHost,
};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::sre::{
    ChangeEvent, ChangeSource, DetectorKind, ExplainAnswer, Finding, FindingKey, FindingState,
    GroupKind, Issue, IssueId, IssueState, MuteRule, MuteScope, PickedUp, Reading, ReadingUnit,
    ReadingValue, SentMark, Severity, Triage, TriageBasis, TriageResult, TriageVerdict,
    WhatChanged,
};
use kubecortex_core::{
    Clock, ContextId, Freshness, ObjectRef, ResourceKind, Settings, TriagePreset,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type H = Harness<'static, App>;

/// 2026-12-09 00:00:00 UTC.
const DAY: u64 = 1_796_774_400;
/// The mock's "now": 14:06:10 that day.
const NOW: u64 = DAY + 14 * 3600 + 6 * 60 + 10;

const STAGING: &str = "staging-eu";
const PROD: &str = "prod-payments";
const KIND: &str = "kind-dev";

/// A clock that stands still at [`NOW`], so every render says the same times.
struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(NOW)
    }
}

/// `hh:mm:ss` on the mock's day.
fn at(hms: &str) -> SystemTime {
    let secs: u64 = hms
        .split(':')
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .fold(0, |acc, p| acc * 60 + p);
    UNIX_EPOCH + Duration::from_secs(DAY + secs)
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn wait_for(h: &mut H, what: &str, ready: impl Fn(&H) -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return Ok(());
        }
        if Instant::now() > deadline {
            if let Ok(image) = h.render() {
                let path = out_dir().join("debug_timeout.png");
                let _saved = image.save(&path);
                println!("{}", path.display());
            }
            bail!("timed out waiting for {what}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A machine with kubectl only and no network (rule E4).
struct Machine;

impl ToolboxHost for Machine {
    fn search_paths(&self) -> SearchPaths {
        SearchPaths {
            app_path: "/render/bin".to_owned(),
            system_path: String::new(),
        }
    }
    fn is_file(&self, path: &Path) -> bool {
        path == Path::new("/render/bin/kubectl")
    }
    fn version_of(&self, _tool: Tool, _path: &Path) -> Option<String> {
        Some("1.34.2".to_owned())
    }
    fn kubeconfigs(&self) -> Vec<Option<String>> {
        Vec::new()
    }
    fn install_dir(&self) -> PathBuf {
        PathBuf::from("/render/bin")
    }
    fn fetch(&self, url: &str) -> Result<Vec<u8>, InstallError> {
        Err(InstallError::Download(format!(
            "no network in a render: {url}"
        )))
    }
}

// ---------------------------------------------------------------------------------------------
// The mock's issues (design/mock/index.html, SRE_ISSUES and SRE_DONE), built from the core types.

/// One finding: detector, object kind, object name, readings, freshness.
struct Ev {
    detector: DetectorKind,
    kind: ResourceKind,
    name: &'static str,
    readings: Vec<Reading>,
    freshness: Freshness,
}

fn int(what: &str, n: i64) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Int(n),
        unit: ReadingUnit::Count,
    }
}

fn secs(what: &str, n: i64) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Int(n),
        unit: ReadingUnit::Seconds,
    }
}

fn text(what: &str, t: &str) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Text(t.to_owned()),
        unit: ReadingUnit::None,
    }
}

fn ev(
    detector: DetectorKind,
    kind: ResourceKind,
    name: &'static str,
    readings: Vec<Reading>,
) -> Ev {
    Ev {
        detector,
        kind,
        name,
        readings,
        freshness: Freshness::Live,
    }
}

fn snap(mut e: Ev, taken: &str) -> Ev {
    e.freshness = Freshness::Snapshot { at: at(taken) };
    e
}

/// What an issue is, before it goes into the book.
struct Spec {
    context: &'static str,
    namespace: Option<&'static str>,
    kind: GroupKind,
    subject: &'static str,
    title: &'static str,
    severity: Severity,
    first: &'static str,
    evidence: Vec<Ev>,
    verdict: Option<(TriageVerdict, &'static str)>,
    new: bool,
    changes: WhatChanged,
}

fn id_of(context: &str, kind: GroupKind, subject: &str) -> IssueId {
    IssueId::new(&ctx(context), kind, subject)
}

fn build(spec: Spec) -> Issue {
    let context = ctx(spec.context);
    let now = Fixed.now();
    let first = at(spec.first);
    let findings: Vec<Finding> = spec
        .evidence
        .into_iter()
        .map(|e| {
            let object = ObjectRef {
                context: context.clone(),
                namespace: spec.namespace.map(str::to_owned),
                kind: e.kind,
                name: e.name.to_owned(),
            };
            Finding {
                key: FindingKey::new(&context, e.detector, &object),
                detector: e.detector,
                object,
                context: context.clone(),
                namespace: spec.namespace.map(str::to_owned),
                severity: spec.severity,
                first_seen: first,
                last_seen: at("14:05:12"),
                checked_at: at("14:05:12"),
                freshness: e.freshness,
                readings: e.readings,
                state: FindingState::Open,
            }
        })
        .collect();
    let mut detectors: Vec<DetectorKind> = findings.iter().map(|f| f.detector).collect();
    detectors.dedup();
    let triage = spec.verdict.map(|(verdict, reason)| Triage {
        result: TriageResult::Verdict {
            verdict,
            reason: reason.to_owned(),
        },
        by: "Claude Code".to_owned(),
        at: at("14:05:02"),
        basis: TriageBasis {
            severity: spec.severity,
            detectors,
            findings: u32::try_from(findings.len()).unwrap_or(u32::MAX),
        },
    });
    Issue {
        id: id_of(spec.context, spec.kind, spec.subject),
        context: context.clone(),
        kind: spec.kind,
        subject: spec.subject.to_owned(),
        title: spec.title.to_owned(),
        severity: spec.severity,
        findings,
        namespace: spec.namespace.map(str::to_owned),
        first_seen: first,
        last_seen: at("14:05:12"),
        state: IssueState::Open,
        absent_since: None,
        reopened: 0,
        seen_at: if spec.new { None } else { Some(now) },
        muted_findings: 0,
        sent: None,
        changes: spec.changes,
        triage,
        explain: Vec::new(),
    }
}

fn change(
    source: ChangeSource,
    context: &str,
    namespace: Option<&str>,
    kind: ResourceKind,
    name: &str,
    revision: Option<&str>,
    when: &str,
) -> ChangeEvent {
    ChangeEvent {
        source,
        subject: ObjectRef {
            context: ctx(context),
            namespace: namespace.map(str::to_owned),
            kind,
            name: name.to_owned(),
        },
        name: name.to_owned(),
        revision: revision.map(str::to_owned),
        at: at(when),
    }
}

const R1: (&str, GroupKind, &str) = (STAGING, GroupKind::Owner, "Deployment payments-gateway");
const R3: (&str, GroupKind, &str) = (STAGING, GroupKind::Node, "Node ip-10-4-1-90");
const R4: (&str, GroupKind, &str) = (STAGING, GroupKind::Owner, "StatefulSet fraud-score");
const R6: (&str, GroupKind, &str) = (
    PROD,
    GroupKind::FailingDependency,
    "Service payments-public",
);
const R7: (&str, GroupKind, &str) = (STAGING, GroupKind::Owner, "Deployment checkout-api");
const R2: (&str, GroupKind, &str) = (STAGING, GroupKind::Owner, "Deployment ledger-sync-api");
const R9: (&str, GroupKind, &str) = (KIND, GroupKind::MissingReference, "ConfigMap orders-flags");

fn id(key: (&str, GroupKind, &str)) -> IssueId {
    id_of(key.0, key.1, key.2)
}

const R2_WHY: &str = "No ledger-sync-api pod is running, so ledger exports in staging-eu have \
                      stopped. The image tag points at something the registry does not have.";

const R1_WHY: &str = "Payments in staging-eu run through this service and only the one old pod is \
                      serving. It began right after a release, so that release is the first thing \
                      to check.";

/// Which issues start without a triage record (the mock's "late" ones when triage cannot run).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Late {
    /// Every issue as the mock's running state shows it (r9 not triaged).
    Judged,
    /// r3, r6 and r9 not triaged (triage limit, failed, not set).
    Untriaged,
}

#[expect(
    clippy::too_many_lines,
    reason = "the mock's thirteen issues, one literal each"
)]
fn mock_issues(late: Late, warm: bool) -> Vec<Issue> {
    use DetectorKind as D;
    use ResourceKind as K;
    use Severity::{High, Low, Medium};
    use TriageVerdict::{CanWait, NeedsAttention, Noise};
    let lateable = |v: (TriageVerdict, &'static str)| match late {
        Late::Judged => Some(v),
        Late::Untriaged => None,
    };
    let mut done = Vec::new();
    let mut c1 = build(Spec {
        context: STAGING,
        namespace: Some("checkout"),
        kind: GroupKind::Owner,
        subject: "Deployment cart-worker",
        title: "cart-worker pod killed for memory three times",
        severity: Medium,
        first: "11:02:00",
        evidence: vec![ev(
            D::OomKill,
            K::Pod,
            "cart-worker-6d8f9-hx2lp",
            vec![int("OOM kills", 3)],
        )],
        verdict: None,
        new: false,
        changes: WhatChanged::NothingInWindow,
    });
    c1.state = IssueState::Cleared {
        since: at("12:40:00"),
    };
    done.push(c1);
    let mut c2 = build(Spec {
        context: KIND,
        namespace: Some("checkout"),
        kind: GroupKind::FailingDependency,
        subject: "Service cart-worker",
        title: "cart-worker readiness probe failing",
        severity: Low,
        first: "09:20:00",
        evidence: vec![ev(
            D::ProbeFailing,
            K::Pod,
            "cart-worker-7c4b2-m9d1q",
            vec![int("probe failures", 12)],
        )],
        verdict: None,
        new: false,
        changes: WhatChanged::NothingInWindow,
    });
    c2.state = IssueState::Cleared {
        since: at("10:02:00"),
    };
    done.push(c2);
    let mut d1 = build(Spec {
        context: STAGING,
        namespace: Some("ingress"),
        kind: GroupKind::Owner,
        subject: "Deployment edge-proxy",
        title: "edge-proxy has a single replica and no disruption budget",
        severity: Low,
        first: "08:00:00",
        evidence: vec![ev(
            D::RiskyConfig,
            K::Deployment,
            "edge-proxy",
            vec![int("replicas", 1)],
        )],
        verdict: Some((
            CanWait,
            "One replica in staging; a deliberate choice is likely.",
        )),
        new: false,
        changes: WhatChanged::NothingInWindow,
    });
    d1.state = IssueState::Dismissed {
        at: at("09:20:00"),
        reason: Some("single replica on purpose in staging".to_owned()),
    };
    done.push(d1);
    let open = vec![
        build(Spec {
            context: R1.0,
            namespace: Some("payments"),
            kind: R1.1,
            subject: R1.2,
            title: "payments-gateway crash loops since Helm revision 15",
            severity: High,
            first: "13:14:08",
            evidence: vec![
                ev(
                    D::CrashLoop,
                    K::Pod,
                    "payments-gateway-66b4d7c8f-lm5sd",
                    vec![
                        text("status", "CrashLoopBackOff"),
                        int("restarts", 17),
                        int("last exit code", 1),
                    ],
                ),
                ev(
                    D::CrashLoop,
                    K::Pod,
                    "payments-gateway-66b4d7c8f-x2v9p",
                    vec![
                        text("status", "CrashLoopBackOff"),
                        int("restarts", 16),
                        int("last exit code", 1),
                    ],
                ),
                ev(
                    D::RolloutStuck,
                    K::Deployment,
                    "payments-gateway",
                    vec![
                        int("replicas available", 1),
                        int("replicas wanted", 3),
                        secs("unavailable for", 49 * 60),
                    ],
                ),
            ],
            verdict: Some((NeedsAttention, R1_WHY)),
            new: true,
            changes: WhatChanged::Recorded(vec![
                change(
                    ChangeSource::HelmRevision,
                    STAGING,
                    Some("payments"),
                    K::Secret,
                    "payments-gateway",
                    Some("15"),
                    "13:12:20",
                ),
                change(
                    ChangeSource::Rollout,
                    STAGING,
                    Some("payments"),
                    K::Deployment,
                    "payments-gateway",
                    Some("7.0.0"),
                    "13:12:24",
                ),
            ]),
        }),
        build(Spec {
            context: R3.0,
            namespace: None,
            kind: R3.1,
            subject: R3.2,
            title: "Node ip-10-4-1-90 is not ready",
            severity: High,
            first: "14:04:30",
            evidence: vec![
                ev(
                    D::NodeDown,
                    K::Node,
                    "ip-10-4-1-90",
                    vec![
                        text("Ready", "False"),
                        text("kubelet last posted status", "13:38:02"),
                    ],
                ),
                ev(
                    D::PendingPod,
                    K::Pod,
                    "checkout-api-5d9c7-qx4tm",
                    vec![text("node", "ip-10-4-1-90")],
                ),
                ev(
                    D::PendingPod,
                    K::Pod,
                    "orders-worker-7f6b5-2kq8d",
                    vec![text("node", "ip-10-4-1-90")],
                ),
                ev(
                    D::PendingPod,
                    K::Pod,
                    "fraud-score-0",
                    vec![text("node", "ip-10-4-1-90")],
                ),
            ],
            verdict: lateable((
                NeedsAttention,
                "A whole node is down and pods on it are not being replaced yet. The other nodes have room for some of them, not all.",
            )),
            new: true,
            changes: WhatChanged::NothingInWindow,
        }),
        build(Spec {
            context: R6.0,
            namespace: Some("payments"),
            kind: R6.1,
            subject: R6.2,
            title: "Service payments-public has no external address",
            severity: Medium,
            first: "13:41:10",
            evidence: vec![
                ev(
                    D::LoadBalancerNoAddress,
                    K::Service,
                    "payments-public",
                    vec![
                        text("type", "LoadBalancer"),
                        secs("no address for", 25 * 60),
                    ],
                ),
                snap(
                    ev(
                        D::EventSpike,
                        K::Service,
                        "payments-public",
                        vec![text("reason", "SyncLoadBalancerFailed"), int("times", 6)],
                    ),
                    "14:05:40",
                ),
            ],
            verdict: lateable((
                NeedsAttention,
                "Partners reach payments through this address in production. With no address, new connections from outside cannot arrive.",
            )),
            new: true,
            changes: WhatChanged::Recorded(vec![change(
                ChangeSource::SpecChange,
                PROD,
                Some("payments"),
                K::Service,
                "payments-public",
                None,
                "13:40:55",
            )]),
        }),
        build(Spec {
            context: STAGING,
            namespace: Some("ledger-sync"),
            kind: GroupKind::Owner,
            subject: "Deployment ledger-sync-api",
            title: "ledger-sync-api cannot pull image 1.9.0-rc2",
            severity: Medium,
            first: "13:58:40",
            evidence: vec![
                ev(
                    D::ImagePull,
                    K::Pod,
                    "ledger-sync-api-84cf6d5b9-pp3fj",
                    vec![text("status", "ImagePullBackOff")],
                ),
                ev(
                    D::RolloutStuck,
                    K::Deployment,
                    "ledger-sync-api",
                    vec![int("replicas available", 0), int("replicas wanted", 1)],
                ),
            ],
            // With `warm`, the render's own Triage now gives r2 this verdict through the fake.
            verdict: (!warm).then_some((NeedsAttention, R2_WHY)),
            new: false,
            changes: WhatChanged::Recorded(vec![
                change(
                    ChangeSource::GitOpsSync,
                    STAGING,
                    Some("ledger-sync"),
                    K::Deployment,
                    "ledger-sync",
                    Some("3f9a1c2"),
                    "13:58:31",
                ),
                change(
                    ChangeSource::Rollout,
                    STAGING,
                    Some("ledger-sync"),
                    K::Deployment,
                    "ledger-sync-api",
                    Some("1.9.0-rc2"),
                    "13:58:33",
                ),
            ]),
        }),
        build(Spec {
            context: R4.0,
            namespace: Some("payments"),
            kind: R4.1,
            subject: R4.2,
            title: "fraud-score-1 is pending: not enough memory",
            severity: Medium,
            first: "13:55:02",
            evidence: vec![ev(
                D::PendingPod,
                K::Pod,
                "fraud-score-1",
                vec![
                    secs("pending for", 11 * 60),
                    text(
                        "scheduler",
                        "0/4 nodes are available: 2 Insufficient memory",
                    ),
                ],
            )],
            verdict: Some((
                CanWait,
                "fraud-score-0 is still serving. The second replica can wait until the node that is down comes back or memory frees up.",
            )),
            new: false,
            changes: WhatChanged::NothingInWindow,
        }),
        build(Spec {
            context: PROD,
            namespace: Some("checkout"),
            kind: GroupKind::Owner,
            subject: "Certificate checkout-api-tls",
            title: "Certificate checkout-api-tls expires in 11 days",
            severity: Low,
            first: "06:02:11",
            evidence: vec![snap(
                ev(
                    D::CertificateExpiry,
                    K::Secret,
                    "checkout-api-tls",
                    vec![Reading {
                        what: "days left".to_owned(),
                        value: ReadingValue::Int(11),
                        unit: ReadingUnit::Days,
                    }],
                ),
                "12:00:04",
            )],
            verdict: Some((
                CanWait,
                "Renewal is set to start on its own in about a day. Worth a look only if it has not started by then.",
            )),
            new: false,
            changes: WhatChanged::NothingInWindow,
        }),
        build(Spec {
            context: R9.0,
            namespace: Some("checkout"),
            kind: R9.1,
            subject: R9.2,
            title: "orders-worker points at ConfigMap orders-flags, which does not exist",
            severity: Medium,
            first: "14:03:10",
            evidence: vec![ev(
                D::BrokenReference,
                K::Pod,
                "orders-worker-5c8d9-tq2wz",
                vec![
                    text("missing", "ConfigMap orders-flags"),
                    secs("ContainerCreating for", 180),
                ],
            )],
            verdict: None,
            new: true,
            changes: WhatChanged::Recorded(vec![change(
                ChangeSource::SpecChange,
                KIND,
                Some("checkout"),
                K::Deployment,
                "orders-worker",
                None,
                "14:02:58",
            )]),
        }),
        build(Spec {
            context: KIND,
            namespace: Some("checkout"),
            kind: GroupKind::Owner,
            subject: "Deployment cart-worker",
            title: "cart-worker has been deleting for 2 hours",
            severity: Low,
            first: "11:56:40",
            evidence: vec![ev(
                D::StuckDeleting,
                K::Deployment,
                "cart-worker",
                vec![text("finalizers", "example.com/cleanup")],
            )],
            verdict: Some((
                CanWait,
                "Nothing serves from it any more; the controller that owns the finalizer is probably not running. Low urgency on a test cluster.",
            )),
            new: false,
            changes: WhatChanged::NothingInWindow,
        }),
        build(Spec {
            context: R7.0,
            namespace: Some("checkout"),
            kind: R7.1,
            subject: R7.2,
            title: "checkout-api restarted once",
            severity: Low,
            first: "13:44:02",
            evidence: vec![ev(
                D::Restart,
                K::Pod,
                "checkout-api-7d9f8c6b5-k7c2n",
                vec![int("restarts", 1)],
            )],
            verdict: Some((
                Noise,
                "One restart that recovered by itself, in line with this pod's usual 0 to 2 a day.",
            )),
            new: false,
            changes: WhatChanged::NothingInWindow,
        }),
        build(Spec {
            context: STAGING,
            namespace: Some("kube-system"),
            kind: GroupKind::Owner,
            subject: "events in kube-system",
            title: "Event spike in kube-system: 46 events in 5 minutes",
            severity: Low,
            first: "14:01:00",
            evidence: vec![snap(
                ev(
                    D::EventSpike,
                    K::Namespace,
                    "kube-system",
                    vec![int("events in 5 min", 46)],
                ),
                "14:05:00",
            )],
            verdict: Some((Noise, "Normal leader election chatter, not a fault.")),
            new: false,
            changes: WhatChanged::NothingInWindow,
        }),
    ];
    let mut all = open;
    all.extend(done);
    // The mock's one kept answer on r1 (`explain` empty).
    let r1 = id(R1);
    if let Some(i) = all.iter_mut().find(|i| i.id == r1) {
        i.explain = vec![ExplainAnswer {
            question: "Could the default-deny policy in payments block the new database host?"
                .to_owned(),
            text:
                "Possibly. The brief shows a NetworkPolicy in payments that allows egress only to \
                   port 53, and revision 15 changed LEDGER_DB_HOST. If the new host is outside the \
                   namespace, that policy would refuse the connection. Check the policy against \
                   the new host before rolling back."
                    .to_owned(),
            by: "Claude Code".to_owned(),
            at: at("14:04:40"),
        }];
    }
    all
}

/// The mock's two mute rules (Settings > SRE agent, Mute rules).
fn mock_mutes() -> Vec<MuteRule> {
    vec![
        MuteRule {
            context: ctx(STAGING),
            detector: DetectorKind::Restart,
            scope: MuteScope::Owner("Deployment checkout-api".to_owned()),
        },
        MuteRule {
            context: ctx(STAGING),
            detector: DetectorKind::EventSpike,
            scope: MuteScope::Namespace("kube-system".to_owned()),
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// The app.

/// The height issue pages render at, here and in the mock's shots.
const PAGE_HEIGHT: f32 = 2200.0;

/// What differs between renders.
#[derive(Clone)]
struct Variant {
    /// The agent's state as the file `sre-agent.json` holds it.
    agent: AgentState,
    /// The triage command chosen; `None` is "not set".
    preset: Option<TriagePreset>,
    /// Triage runs per hour.
    runs_per_hour: u32,
    /// Record a detection pass on every watched context ("Running").
    pass: bool,
    /// Which issues start without a triage record.
    late: Late,
    /// Run one Triage now (r2, through the fake `claude`) before rendering, so the status line has
    /// a last triage, as the mock's does.
    warm: bool,
    /// What the fake `claude` prints (a `/bin/sh` body after reading the brief).
    claude: &'static str,
    /// The window's height in points (issue pages render tall, so the whole page shows).
    height: f32,
    /// Changes to the book after it is built.
    tweak: fn(&mut Vec<Issue>),
}

const CLAUDE_JUDGES: &str = "echo 'VERDICT: NEEDS_ATTENTION'\necho 'REASON: No ledger-sync-api pod is running, so ledger exports in staging-eu have stopped. The image tag points at something the registry does not have.'";
const CLAUDE_FAILS: &str =
    "echo 'Not signed in. Run claude and sign in, then try again.' >&2\nexit 1";

fn watched() -> Vec<ContextId> {
    vec![ctx(KIND), ctx(PROD), ctx(STAGING)]
}

impl Default for Variant {
    fn default() -> Self {
        Self {
            agent: AgentState {
                running: true,
                watched: watched(),
                triage: true,
                paused_at: None,
            },
            preset: Some(TriagePreset::ClaudeCode),
            runs_per_hour: 20,
            pass: true,
            late: Late::Judged,
            warm: true,
            claude: CLAUDE_JUDGES,
            tweak: |_| {},
            height: 1000.0,
        }
    }
}

/// Writes an executable `/bin/sh` script.
#[cfg(unix)]
fn program(path: &Path, body: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n/bin/cat > /dev/null\n{body}\n"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// The fake programs are shell scripts: elsewhere the example says so and renders nothing.
#[cfg(not(unix))]
fn program(path: &Path, _body: &str) -> Result<()> {
    bail!(
        "w34_sre runs only on unix: {} would be a /bin/sh script",
        path.display()
    )
}

fn out_dir() -> PathBuf {
    std::env::var_os("W34_OUT").map_or_else(
        || PathBuf::from("/tmp/claude-1000/s/868911555718/scratchpad/w34"),
        Into::into,
    )
}

/// A detection pass on `context` with no findings in which three detectors could not run (the
/// mock's "18 of 21"; the engine has 24 detectors, so 21 of 24).
fn pass(context: &str) -> (Run, Detection) {
    let unsupported = [
        (
            DetectorKind::PvcNearFull,
            "no volume usage input exists in this version",
        ),
        (
            DetectorKind::OperatorConditionFalse,
            "no operator custom resources are read on this context",
        ),
        (
            DetectorKind::VersionSupport,
            "the support table has no entry for this distribution",
        ),
    ];
    let coverage = DetectorKind::ALL
        .iter()
        .map(|d| Coverage {
            detector: *d,
            outcome: match unsupported.iter().find(|(u, _)| u == d) {
                Some((_, reason)) if context == PROD => Outcome::Unsupported {
                    reason: (*reason).to_owned(),
                },
                _ => Outcome::Ran {
                    unchecked: Vec::new(),
                },
            },
        })
        .collect();
    (
        Run {
            context: ctx(context),
            now: Fixed.now(),
            findings: Vec::new(),
            links: Links::default(),
            not_run: std::collections::BTreeSet::new(),
            changes: WhatChanged::NothingInWindow,
        },
        Detection {
            findings: Vec::new(),
            coverage,
        },
    )
}

fn harness(name: &str, v: &Variant) -> Result<H> {
    let root = out_dir().join("fixture").join(name);
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    let path_dir = root.join("path");
    let scratch = root.join("scratch");
    let sre = root.join("sre");
    for d in [&path_dir, &scratch, &sre, &root.join("run")] {
        std::fs::create_dir_all(d)?;
    }
    program(&path_dir.join("claude"), v.claude)?;
    program(&path_dir.join("codex"), "exit 3")?;
    let (store, _loaded) = SreStore::open(&sre).map_err(anyhow::Error::msg)?;
    store.save_agent(&v.agent).map_err(anyhow::Error::msg)?;
    let mut settings = Settings::default();
    settings.sre_triage.preset = v.preset;
    settings.sre_triage.runs_per_hour = v.runs_per_hour;
    let triage = TriageService::new(Vec::new(), Some(path_dir.into_os_string()), scratch);
    let mut app = App::with_services(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_secs(
            3600,
        ))),
        Arc::new(Fixed),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(settings))),
            toolbox: Some(Arc::new(Machine)),
            sre_triage: Some(Arc::new(triage)),
            sre_dir: Some(sre),
            ..Services::default()
        },
    )
    .with_zone(ClockZone::Utc)
    .with_protected([ctx(PROD)])
    .with_local_terminal(LocalTerminalConfig {
        runtime_dir: Some(root.join("run")),
        user_kubeconfigs: Some(Vec::new()),
        working_dir: Some(root.clone()),
        ..LocalTerminalConfig::default()
    });
    if v.pass {
        for c in watched() {
            let (run, detection) = pass(&c.0);
            app = app.with_sre_pass(&run, &detection);
        }
    }
    let mut issues = mock_issues(v.late, v.warm);
    (v.tweak)(&mut issues);
    app = app.with_sre_book(IssueBook::from_parts(issues, mock_mutes()));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, v.height))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w34-sre-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            app,
        );
    h.ctx.set_theme(egui::Theme::Light);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "staging-eu live", |h| has(h, "Live, watching"))?;
    Ok(h)
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = out_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn click(h: &mut H, label: &str) -> Result<()> {
    let Some(node) = h.get_all_by_label(label).next() else {
        bail!("nothing labelled {label}");
    };
    node.click();
    h.run_steps(3);
    Ok(())
}

/// Clicks the button whose name ends with `word` (a button carries its icon first).
fn press_ending(h: &mut H, word: &str) -> Result<()> {
    let Some(node) = h.get_all_by_label_contains(word).find(|n| {
        n.accesskit_node().role() == egui::accesskit::Role::Button
            && n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(word))
    }) else {
        bail!("no button ending {word}");
    };
    node.click();
    h.run_steps(3);
    Ok(())
}

/// The SRE agent's list, opened with `W`.
fn to_list(h: &mut H) -> Result<()> {
    h.key_press(egui::Key::W);
    wait_for(h, "the SRE agent", |h| {
        has(h, "Needs attention, ") || has(h, "The SRE agent is off")
    })
}

fn list(name: &str, v: &Variant) -> Result<H> {
    let mut h = harness(name, v)?;
    to_list(&mut h)?;
    if v.warm {
        triage_now(&mut h, &id(R2), "Why it matters, says Claude Code")?;
    }
    Ok(h)
}

/// An issue as the page ("Open issue").
fn page(name: &str, v: &Variant, issue: &IssueId) -> Result<H> {
    let tall = Variant {
        height: PAGE_HEIGHT,
        ..v.clone()
    };
    let mut h = list(name, &tall)?;
    h.state_mut().open_sre_issue(issue);
    wait_for(&mut h, "the issue", |h| has(h, "Summary"))?;
    Ok(h)
}

/// Back from an issue page to the list with nothing open.
fn back_to_list(h: &mut H) -> Result<()> {
    for _ in 0..2 {
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
    }
    wait_for(h, "the list", |h| !has(h, "Summary"))
}

/// Opens `issue` as the page, presses Triage now and waits for `done`.
fn triage_now(h: &mut H, issue: &IssueId, done: &str) -> Result<()> {
    h.state_mut().open_sre_issue(issue);
    wait_for(h, "Triage now", |h| has(h, "Triage now"))?;
    click(h, "Triage now")?;
    wait_for(h, done, |h| has(h, done))?;
    back_to_list(h)
}

fn settings_pane(name: &str, v: &Variant, pane: &str) -> Result<H> {
    // Taller than the mock's 2200: the app's pane is longer (the engine's thresholds table).
    let tall = Variant {
        height: 2800.0,
        warm: false,
        ..v.clone()
    };
    let mut h = harness(name, &tall)?;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    let Some(node) = h.get_all_by_label(pane).last() else {
        bail!("no settings pane {pane}");
    };
    node.click();
    h.run_steps(3);
    Ok(h)
}

fn sent(picked: bool) -> fn(&mut Vec<Issue>) {
    if picked {
        |issues| mark_sent(issues, true)
    } else {
        |issues| mark_sent(issues, false)
    }
}

fn mark_sent(issues: &mut [Issue], picked: bool) {
    let r1 = id(R1);
    if let Some(i) = issues.iter_mut().find(|i| i.id == r1) {
        i.sent = Some(SentMark {
            at: at("14:05:30"),
            picked_up: picked.then(|| PickedUp {
                client: "laptop-claude".to_owned(),
                at: at("14:05:51"),
            }),
            push: None,
        });
    }
}

fn lists() -> Result<()> {
    let mut h = list("list_running", &Variant::default())?;
    save(&mut h, "list_running")?;
    click(&mut h, "Show 2 hidden as noise")?;
    wait_for(&mut h, "the noise rows", |h| has(h, "Noise, 2"))?;
    save(&mut h, "list_noise_shown")?;
    let mut h = list("list_cleared", &Variant::default())?;
    click(&mut h, "Cleared")?;
    wait_for(&mut h, "the cleared rows", |h| has(h, "Cleared 12:40:00"))?;
    save(&mut h, "list_cleared")?;

    let mut paused = Variant::default();
    paused.agent.paused_at = Some(at("13:40:02"));
    paused.warm = false;
    let mut h = list("list_paused", &paused)?;
    save(&mut h, "list_paused")?;

    let mut off = Variant::default();
    off.agent.running = false;
    off.pass = false;
    off.warm = false;
    let mut h = list("list_off", &off)?;
    save(&mut h, "list_off")?;

    let notset = Variant {
        preset: None,
        late: Late::Untriaged,
        warm: false,
        ..Variant::default()
    };
    let mut h = list("list_triage_notset", &notset)?;
    save(&mut h, "list_triage_notset")?;

    // The hourly limit: one run allowed, r3 triaged by the fake command, then r6 and r9 queued.
    let limit = Variant {
        runs_per_hour: 1,
        late: Late::Untriaged,
        warm: false,
        ..Variant::default()
    };
    let mut h = list("list_triage_limit", &limit)?;
    triage_now(&mut h, &id(R3), "Why it matters, says Claude Code")?;
    triage_now(&mut h, &id(R6), "Not triaged:")?;
    triage_now(&mut h, &id(R9), "Not triaged:")?;
    wait_for(&mut h, "the limit line", |h| has(h, "Hourly limit"))?;
    save(&mut h, "list_triage_limit")?;

    // The command failed: r9's Triage now ran the fake claude, which exits 1.
    let failed = Variant {
        late: Late::Untriaged,
        warm: false,
        claude: CLAUDE_FAILS,
        ..Variant::default()
    };
    let mut h = list("list_triage_failed", &failed)?;
    triage_now(&mut h, &id(R9), "Not triaged:")?;
    save(&mut h, "list_triage_failed")
}

fn issues() -> Result<()> {
    let mut h = list("issue_pane_r1", &Variant::default())?;
    let Some(row) = h
        .query_all_by_label_contains("payments-gateway crash loops since Helm revision 15")
        .next()
    else {
        bail!("no r1 row");
    };
    row.click();
    h.run_steps(4);
    wait_for(&mut h, "the pane", |h| has(h, "Close issue"))?;
    save(&mut h, "issue_pane_r1")?;

    let mut h = page("issue_page_r1", &Variant::default(), &id(R1))?;
    save(&mut h, "issue_page_r1")?;
    let picked = Variant {
        tweak: sent(true),
        ..Variant::default()
    };
    let mut h = page("issue_page_r1_picked", &picked, &id(R1))?;
    wait_for(&mut h, "picked up", |h| has(h, "picked up by"))?;
    save(&mut h, "issue_page_r1_picked")?;
    let waiting = Variant {
        tweak: sent(false),
        ..Variant::default()
    };
    let mut h = page("issue_page_r1_waiting", &waiting, &id(R1))?;
    wait_for(&mut h, "waiting", |h| has(h, "Waiting in the outbox"))?;
    save(&mut h, "issue_page_r1_waiting")?;
    for (name, key) in [
        ("issue_page_r4", R4),
        ("issue_page_r7", R7),
        ("issue_page_r9", R9),
        ("issue_page_r6", R6),
    ] {
        let mut h = page(name, &Variant::default(), &id(key))?;
        save(&mut h, name)?;
    }

    // Explain more while the command runs: the fake claude sleeps until Stop ends it.
    let asking = Variant {
        claude: "exec /bin/sleep 30",
        warm: false,
        ..Variant::default()
    };
    let mut h = page("explain", &asking, &id(R1))?;
    explain(&mut h)?;
    save(&mut h, "explain")?;
    click(&mut h, "Stop")?;
    wait_for(&mut h, "stopped", |h| !has(h, "Running Claude Code"))
}

/// Types a question into the field under "Explain more" and presses Ask.
fn explain(h: &mut H) -> Result<()> {
    wait_for(h, "Ask", |h| has(h, "Ask"))?;
    let Some(top) = h
        .query_all_by_label("Explain more")
        .next()
        .map(|n| n.rect().top())
    else {
        bail!("no Explain more");
    };
    let Some(rect) = h
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .chain(h.query_all_by_role(egui::accesskit::Role::MultilineTextInput))
        .filter(|n| n.rect().top() >= top)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .map(|n| n.rect())
    else {
        bail!("no question field");
    };
    h.hover_at(rect.center());
    let press = |pressed| egui::Event::PointerButton {
        pos: rect.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.input_mut().events.extend([press(true), press(false)]);
    h.run_steps(2);
    h.input_mut().events.push(egui::Event::Text(
        "Did revision 15 change the database host?".to_owned(),
    ));
    h.run_steps(2);
    click(h, "Ask")?;
    wait_for(h, "running", |h| has(h, "Running Claude Code"))
}

fn settings() -> Result<()> {
    let mut h = settings_pane("settings_sre", &Variant::default(), "SRE agent")?;
    wait_for(&mut h, "the pane", |h| {
        has(h, "Runs while the app is open.")
    })?;
    save(&mut h, "settings_sre")?;
    let ok = Variant {
        claude: "echo 'VERDICT: NEEDS_ATTENTION'\necho 'REASON: The only replica keeps crashing, so the service is down.'",
        ..Variant::default()
    };
    let mut h = settings_pane("settings_sre_test_ok", &ok, "SRE agent")?;
    wait_for(&mut h, "the pane", |h| {
        has(h, "Runs while the app is open.")
    })?;
    press_ending(&mut h, "  Test")?;
    wait_for(&mut h, "the answer", |h| has(h, "Claude Code answered"))?;
    save(&mut h, "settings_sre_test_ok")?;
    let fail = Variant {
        claude: CLAUDE_FAILS,
        ..Variant::default()
    };
    let mut h = settings_pane("settings_sre_test_fail", &fail, "SRE agent")?;
    wait_for(&mut h, "the pane", |h| {
        has(h, "Runs while the app is open.")
    })?;
    press_ending(&mut h, "  Test")?;
    wait_for(&mut h, "the failure", |h| has(h, "did not run to the end"))?;
    save(&mut h, "settings_sre_test_fail")?;

    for (name, tool) in [
        ("connect_claude_code", "Claude Code"),
        ("connect_codex", "Codex"),
    ] {
        let mut h = settings_pane(name, &Variant::default(), "MCP server")?;
        wait_for(&mut h, "the tabs", |h| has(h, "Connect your AI tool"))?;
        click(&mut h, "Connect your AI tool")?;
        wait_for(&mut h, "the picker", |h| has(h, "Setup for Claude Code"))?;
        if tool != "Claude Code" {
            let Some(node) = h.get_all_by_label(tool).last() else {
                bail!("no {tool}");
            };
            node.click();
            let title = format!("Setup for {tool}");
            wait_for(&mut h, "the tool", |h| has(h, &title))?;
        }
        save(&mut h, name)?;
    }
    Ok(())
}

/// The Problems screen of staging-eu, grouped by cause, to read which rows the demo cluster has.
fn problems_screen(name: &str, v: &Variant) -> Result<H> {
    let mut h = harness(name, v)?;
    click(&mut h, "Problems")?;
    wait_for(&mut h, "the grouped rows", |h| has(h, "By cause"))?;
    Ok(h)
}

fn problems() -> Result<()> {
    let mut h = problems_screen("problems_open_issue", &Variant::default())?;
    save(&mut h, "problems_open_issue")?;
    Ok(())
}

fn main() -> Result<()> {
    let only = std::env::args().nth(1);

    let want = |part: &str| only.as_deref().is_none_or(|o| o == part);
    if want("problems") {
        problems()?;
    }
    if want("lists") {
        lists()?;
    }
    if want("issues") {
        issues()?;
    }
    if want("settings") {
        settings()?;
    }
    Ok(())
}
