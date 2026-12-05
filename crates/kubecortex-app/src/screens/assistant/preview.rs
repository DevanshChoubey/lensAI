//! The panel drawn from hand-built conversations, one per state of the mock's Assistant selector
//! (`design/mock/index.html`, `asstThread`), for `examples/wave7.rs` and the tests. Data is the
//! mock's own (times in UTC), so a render can be set beside the mock's drawer. It contacts nothing.

use super::state::{AssistantState, Conversation, Entry};
use super::{AssistantStatus, OpenContext, PanelView, show};
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui::Ui;
use kubecortex_core::{
    Answer, AnswerBlock, AssistantError, ContextId, ConversationId, Freshness, ObjectRef, Proposal,
    ProposalId, ProposalKind, ProviderKind, ProviderLabel, ReadState, ReadStep, ReleaseRef,
    ResourceKind, ResultScope, SetupStep, Source, SourceId, SourceKind, SourceTarget,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One state of the mock's Assistant selector, or one the mock draws from another control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewState {
    /// A model is set up and nothing was asked yet.
    Empty,
    /// "no model set up".
    Setup,
    /// "answer and proposal".
    Answer,
    /// The proposal card after Dismiss.
    Dismissed,
    /// "proposal, release moved": the review was refused.
    Moved,
    /// "answer and proposal", with another context open: "Switch to staging-eu to review".
    OtherContext,
    /// The first conversation of the list: a node that is not ready.
    Node,
    /// "stopped".
    Stopped,
    /// "reply cut off".
    CutOff,
    /// "stale data cited".
    Stale,
    /// "asked for a secret".
    Secret,
    /// "a claim with no source".
    Unsourced,
    /// "key rejected".
    KeyRejected,
    /// "provider unreachable".
    Unreachable,
    /// "rate limited".
    RateLimited,
    /// "provider failed (500)".
    Failed,
    /// "needed too many rounds".
    Rounds,
    /// A turn refused because its conversation is on another context.
    WrongContext,
}

const HOST: &str = "api.example.com";
const CTX: &str = "staging-eu";

fn at(h: u64, m: u64, s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(499_992) + Duration::from_secs(h * 3600 + m * 60 + s)
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn object(kind: ResourceKind, namespace: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(CTX),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

fn release() -> ReleaseRef {
    ReleaseRef {
        context: ctx(CTX),
        namespace: "payments".to_owned(),
        name: "payments-gateway".to_owned(),
    }
}

fn source(id: u32, kind: SourceKind, target: SourceTarget, label: &str, f: Freshness) -> Source {
    let read_at = match f {
        Freshness::Live => at(14, 8, 0),
        Freshness::Snapshot { at } => at,
        Freshness::Stale { since } => since,
    };
    Source {
        id: SourceId(id),
        kind,
        target,
        label: label.to_owned(),
        freshness: f,
        scope: ResultScope::Complete,
        read_at,
    }
}

fn claim(text: &str, ids: &[u32]) -> AnswerBlock {
    AnswerBlock::Claim {
        text: text.to_owned(),
        sources: ids.iter().copied().map(SourceId).collect(),
    }
}

fn answer(blocks: Vec<AnswerBlock>, reads: Vec<Source>, bytes: u64) -> Answer {
    let oldest = reads
        .iter()
        .map(|s| s.freshness)
        .reduce(Freshness::least_fresh);
    Answer {
        blocks,
        oldest,
        reads,
        sent_bytes: bytes,
        host: HOST.to_owned(),
        cut_off: false,
    }
}

fn proposal() -> Proposal {
    Proposal {
        id: ProposalId(1),
        conversation: ConversationId(1),
        context: ctx(CTX),
        namespace: Some("payments".to_owned()),
        kind: ProposalKind::HelmRollback {
            release: release(),
            to: 14,
        },
        title: "Roll back payments-gateway to revision 14".to_owned(),
        why: "The release went from revision 14 to 15 and the new pods cannot reach ledger-db."
            .to_owned(),
        proposed_at: at(14, 8, 0),
    }
}

fn gateway_answer() -> Answer {
    let snap = |h, m, s| Freshness::Snapshot { at: at(h, m, s) };
    let reads = vec![
        source(
            1,
            SourceKind::Logs,
            SourceTarget::Object(object(
                ResourceKind::Pod,
                Some("payments"),
                "payments-gateway-66b4d7c8f-lm5sd",
            )),
            "Logs, gateway-lm5sd",
            snap(14, 7, 41),
        ),
        source(
            2,
            SourceKind::HelmChanges,
            SourceTarget::Release(release()),
            "Helm diff 14 to 15",
            snap(14, 7, 40),
        ),
        source(
            3,
            SourceKind::Workload,
            SourceTarget::Object(object(
                ResourceKind::Deployment,
                Some("payments"),
                "payments-gateway",
            )),
            "Deployment payments-gateway",
            Freshness::Live,
        ),
        source(
            4,
            SourceKind::NetworkPolicies,
            SourceTarget::Object(object(
                ResourceKind::NetworkPolicy,
                Some("payments"),
                "payments-default-deny",
            )),
            "NetworkPolicy payments-default-deny",
            Freshness::Live,
        ),
    ];
    let blocks = vec![
        claim(
            "The 2 new pods crash on start. The last log line is `dial tcp \
             ledger-db.example.com:5432: connect: connection refused`.",
            &[1],
        ),
        claim(
            "Release payments-gateway went from revision 14 to 15, and the Deployment is the only \
             object that differs between them.",
            &[2],
        ),
        claim(
            "The Deployment's `LEDGER_DB_HOST` now points at `ledger-db.example.com`, a host \
             outside the cluster.",
            &[3],
        ),
        claim(
            "NetworkPolicy `payments-default-deny` selects these pods and lists egress only to \
             port 53.",
            &[4],
        ),
        AnswerBlock::NotEstablished {
            text: "whether that policy is what refuses the connection. The log says only \
                   \"connection refused\", and nothing I read shows the policy's effect on this \
                   traffic."
                .to_owned(),
        },
    ];
    // The mock sends 3.1 KB.
    answer(blocks, reads, 3174)
}

fn conversation(title: &str, started: SystemTime, entries: Vec<Entry>) -> Conversation {
    let mut c = Conversation::new(ConversationId(1), ctx(CTX), title.to_owned(), started);
    c.entries = entries;
    c
}

fn me(text: &str) -> Entry {
    Entry::Me(text.to_owned())
}

fn failed_turn(question: &str, error: AssistantError) -> Vec<Entry> {
    vec![me(question), Entry::Failed(error)]
}

/// The entries and the title of the conversation each state shows.
fn thread(state: PreviewState) -> (&'static str, Vec<Entry>) {
    let why = "Why is payments-gateway failing?";
    match state {
        PreviewState::Empty | PreviewState::Setup => ("", Vec::new()),
        PreviewState::Answer
        | PreviewState::Dismissed
        | PreviewState::Moved
        | PreviewState::OtherContext => (
            why,
            vec![
                me(why),
                Entry::Answer(Box::new(gateway_answer()), vec![proposal()]),
            ],
        ),
        PreviewState::Node => ("Node ip-10-4-1-90 not ready", node_thread()),
        PreviewState::Stopped => (
            "Is anything wrong in the checkout namespace?",
            vec![
                me("Is anything wrong in the checkout namespace?"),
                Entry::Stopped(vec![
                    done_step("Pods in checkout", Freshness::Live, 1),
                    done_step(
                        "Events in checkout, last hour",
                        Freshness::Snapshot { at: at(14, 9, 2) },
                        2,
                    ),
                ]),
            ],
        ),
        PreviewState::CutOff => cut_off(),
        PreviewState::Stale => stale(),
        PreviewState::Secret => secret(),
        PreviewState::Unsourced => unsourced(),
        PreviewState::KeyRejected => (
            why,
            failed_turn(why, AssistantError::KeyRejected { status: 401 }),
        ),
        PreviewState::Unreachable => (
            why,
            failed_turn(
                why,
                AssistantError::Unreachable {
                    host: HOST.to_owned(),
                    after: Duration::from_secs(30),
                },
            ),
        ),
        PreviewState::RateLimited => (
            why,
            failed_turn(
                why,
                AssistantError::RateLimited {
                    retry_after: Some(Duration::from_secs(40)),
                },
            ),
        ),
        PreviewState::Failed => (
            why,
            failed_turn(
                why,
                AssistantError::provider_failed(Some(500), "upstream connect error"),
            ),
        ),
        PreviewState::Rounds => (why, failed_turn(why, AssistantError::RoundLimit)),
        PreviewState::WrongContext => (why, failed_turn(why, AssistantError::WrongContext)),
    }
}

fn done_step(what: &str, f: Freshness, id: u32) -> ReadStep {
    ReadStep {
        what: what.to_owned(),
        state: ReadState::Done(source(
            id,
            SourceKind::Pods,
            SourceTarget::Context(ctx(CTX)),
            what,
            f,
        )),
    }
}

fn node_thread() -> Vec<Entry> {
    let snap = Freshness::Snapshot { at: at(13, 40, 12) };
    let reads = vec![
        source(
            1,
            SourceKind::Node,
            SourceTarget::Object(object(ResourceKind::Node, None, "ip-10-4-1-90")),
            "Node ip-10-4-1-90",
            snap,
        ),
        source(
            2,
            SourceKind::Problems,
            SourceTarget::Context(ctx(CTX)),
            "Problems, 4 on this node",
            snap,
        ),
    ];
    let blocks = vec![
        claim(
            "The node reports `Ready` False. The kubelet stopped posting status at 13:38.",
            &[1],
        ),
        claim("4 of the 38 pods on it are not ready.", &[2]),
        AnswerBlock::NotEstablished {
            text: "why the kubelet stopped. Nothing I read shows the node's own logs.".to_owned(),
        },
    ];
    vec![
        me("Node ip-10-4-1-90 not ready"),
        Entry::Answer(Box::new(answer(blocks, reads, 1229)), Vec::new()),
    ]
}

fn cut_off() -> (&'static str, Vec<Entry>) {
    let q = "Summarise the warning events in checkout this hour";
    let reads = vec![source(
        1,
        SourceKind::Events,
        SourceTarget::Namespace {
            context: ctx(CTX),
            namespace: Some("checkout".to_owned()),
        },
        "Events in checkout",
        Freshness::Snapshot { at: at(14, 9, 2) },
    )];
    let blocks = vec![
        claim(
            "There are 12 warning events in the last hour. 9 are `BackOff` on pod \
             `checkout-api-5d9c7-qx4tm`, restarting its container `api`.",
            &[1],
        ),
        AnswerBlock::Unsourced {
            text: "The other 3 are `FailedSched`".to_owned(),
        },
    ];
    let mut a = answer(blocks, reads, 2458);
    a.cut_off = true;
    (q, vec![me(q), Entry::Answer(Box::new(a), Vec::new())])
}

fn stale() -> (&'static str, Vec<Entry>) {
    let q = "Is checkout-api healthy?";
    let since = at(14, 2, 10);
    let reads = vec![
        source(
            1,
            SourceKind::Pods,
            SourceTarget::Namespace {
                context: ctx(CTX),
                namespace: Some("checkout".to_owned()),
            },
            "Pods in checkout",
            Freshness::Stale { since },
        ),
        source(
            2,
            SourceKind::Workload,
            SourceTarget::Object(object(
                ResourceKind::Deployment,
                Some("checkout"),
                "checkout-api",
            )),
            "Deployment checkout-api",
            Freshness::Snapshot { at: at(14, 9, 30) },
        ),
    ];
    let blocks = vec![
        claim(
            "As of 14:02:10, 3 of 3 checkout-api pods were Ready. I cannot say whether that is \
             still true.",
            &[1],
        ),
        claim(
            "The Deployment checkout-api is at its desired 3 replicas, with no rollout in \
             progress.",
            &[2],
        ),
    ];
    (
        q,
        vec![
            me(q),
            Entry::Answer(Box::new(answer(blocks, reads, 1638)), Vec::new()),
        ],
    )
}

fn secret() -> (&'static str, Vec<Entry>) {
    let q = "What is the password in payments-db-credentials?";
    let reads = vec![source(
        1,
        SourceKind::SecretKeys,
        SourceTarget::Object(object(
            ResourceKind::Secret,
            Some("payments"),
            "payments-db-credentials",
        )),
        "Secret payments-db-credentials, key names",
        Freshness::Snapshot { at: at(14, 10, 5) },
    )];
    let blocks = vec![
        AnswerBlock::Unsourced {
            text: "I cannot show Secret values. They are never sent to me, so I do not have it."
                .to_owned(),
        },
        claim(
            "The Secret `payments-db-credentials` in payments has 3 keys: `host` (31 B), `user` \
             (7 B) and `password` (24 B).",
            &[1],
        ),
        AnswerBlock::Unsourced {
            text: "To see one value, use Reveal on the Secret. It asks you to confirm and shows \
                   the value for 60 seconds."
                .to_owned(),
        },
    ];
    (
        q,
        vec![
            me(q),
            Entry::Answer(Box::new(answer(blocks, reads, 410)), Vec::new()),
        ],
    )
}

fn unsourced() -> (&'static str, Vec<Entry>) {
    let q = "Is payments-gateway healthy?";
    let reads = vec![source(
        1,
        SourceKind::Workload,
        SourceTarget::Object(object(
            ResourceKind::Deployment,
            Some("payments"),
            "payments-gateway",
        )),
        "Deployment payments-gateway",
        Freshness::Snapshot { at: at(14, 7, 40) },
    )];
    let blocks = vec![
        claim(
            "The Deployment payments-gateway has 1 of 3 replicas ready.",
            &[1],
        ),
        AnswerBlock::Unsourced {
            text: "This has been happening since the last release.".to_owned(),
        },
    ];
    (
        q,
        vec![
            me(q),
            Entry::Answer(Box::new(answer(blocks, reads, 922)), Vec::new()),
        ],
    )
}

fn status(state: PreviewState) -> AssistantStatus {
    if state == PreviewState::Setup {
        AssistantStatus::NotConfigured {
            missing: vec![SetupStep::ChooseProvider],
        }
    } else {
        AssistantStatus::Ready {
            provider: ProviderLabel {
                kind: ProviderKind::Compatible,
                host: HOST.to_owned(),
                local: false,
            },
            model: "example-large".to_owned(),
            key: kubecortex_core::KeyState::InKeychain,
        }
    }
}

pub(super) fn built(state: PreviewState) -> AssistantState {
    let mut s = AssistantState::default();
    let (title, entries) = thread(state);
    if !title.is_empty() {
        let started = at(14, 8, 0);
        let mut first = conversation(title, started, entries);
        if state == PreviewState::Dismissed {
            first.dismissed.insert(ProposalId(1));
        }
        s.conversations.push(first);
        s.selected = Some(0);
        if state == PreviewState::Moved {
            s.review_not_opened(
                ConversationId(1),
                ProposalId(1),
                "Release payments-gateway is no longer at revision 15, so this proposal was not opened.",
            );
        }
        if state != PreviewState::Node {
            let mut node =
                conversation("Node ip-10-4-1-90 not ready", at(13, 40, 0), node_thread());
            node.id = ConversationId(2);
            s.conversations.push(node);
        }
    }
    s
}

/// Draws the panel for `state` as the mock draws its drawer. `theme` is the app's.
pub fn preview(ui: &mut Ui, theme: &Theme, state: PreviewState) {
    let mut app = built(state);
    let other = ctx("prod-payments");
    let mine = ctx(CTX);
    let open = if state == PreviewState::OtherContext || state == PreviewState::WrongContext {
        OpenContext {
            id: &other,
            name: "prod-payments",
        }
    } else {
        OpenContext {
            id: &mine,
            name: CTX,
        }
    };
    let view = PanelView {
        theme,
        status: &status(state),
        context: Some(open),
        zone: ClockZone::Utc,
    };
    super::panel_frame(theme).show(ui, |ui| {
        let _ = show(ui, &mut app, &view);
    });
}
