//! The assistant's data (Wave 7): the sources it read, the answer built from them, the changes it
//! proposed, the status of its set-up and its failures.
//!
//! The engine makes every one of these; the model only supplies text. A source id is made by the
//! engine when a read runs, a claim counts as sourced only when every id it names is in that
//! turn's read log, and the freshness on a chip is the read's, never the model's words (rules A1,
//! A2, A10). Nothing here holds a Secret value, a Helm value or terminal text (rule D7).

use crate::{
    Action, ActionRisk, ContextId, Freshness, HelmOp, ObjectRef, ProviderKind, ReleaseRef,
    ResultScope,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::{Duration, SystemTime};

/// The longest provider error text kept, in bytes (cut on a character boundary).
pub const PROVIDER_MESSAGE_CAP: usize = 500;

/// One read the engine made during a turn. Ids count from 1 inside a turn; the model cites one as
/// `[s3]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SourceId(pub u32);

impl fmt::Display for SourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "s{}", self.0)
    }
}

/// What a source is. Closed (rule A3); it mirrors the assistant's read tools, so a new tool must
/// fail to compile until its source kind is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SourceKind {
    /// A list of pods.
    Pods,
    /// One workload (replicas, images, env names and hosts).
    Workload,
    /// Nodes.
    Node,
    /// Events.
    Events,
    /// The masked tail of one pod's logs.
    Logs,
    /// Helm releases (names, revisions, status, chart version).
    HelmRelease,
    /// The objects that differ between two Helm revisions (never values).
    HelmChanges,
    /// Network policies.
    NetworkPolicies,
    /// The topology graph.
    Topology,
    /// The problems list.
    Problems,
    /// Secret key names and sizes (never values).
    SecretKeys,
    /// `ConfigMap` key names (never values).
    ConfigKeys,
}

impl SourceKind {
    /// The kind in words, for a chip's tooltip.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pods => "Pods",
            Self::Workload => "Workload",
            Self::Node => "Nodes",
            Self::Events => "Events",
            Self::Logs => "Pod logs",
            Self::HelmRelease => "Helm releases",
            Self::HelmChanges => "Helm changes",
            Self::NetworkPolicies => "Network policies",
            Self::Topology => "Topology",
            Self::Problems => "Problems",
            Self::SecretKeys => "Secret key names",
            Self::ConfigKeys => "ConfigMap key names",
        }
    }
}

/// What a source was read from, and so what a chip opens.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SourceTarget {
    /// One object.
    Object(ObjectRef),
    /// One Helm release.
    Release(ReleaseRef),
    /// A list read over a namespace (`None`: every namespace the user may list).
    Namespace {
        /// The context.
        context: ContextId,
        /// The namespace.
        namespace: Option<String>,
    },
    /// A cluster-wide read (nodes, topology, problems).
    Context(ContextId),
}

/// One read, as the answer cites it (rule A2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// The id the model cites it by.
    pub id: SourceId,
    /// What it is.
    pub kind: SourceKind,
    /// What it was read from.
    pub target: SourceTarget,
    /// The chip's words, written by the engine ("Pods in checkout").
    pub label: String,
    /// How current the read was (taken from the read's own result).
    pub freshness: Freshness,
    /// How much of what was asked it covers (rule A1).
    pub scope: ResultScope,
    /// When the engine made the read.
    pub read_at: SystemTime,
}

/// One block of an answer. A claim is sourced only when every id it names is in the turn's read
/// log; the engine checks that the id exists, **not** that the source supports the claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnswerBlock {
    /// Text whose citations are all real reads.
    Claim {
        /// The model's text with the `[sN]` markers removed.
        text: String,
        /// The reads it cites, in order, without repeats.
        sources: Vec<SourceId>,
    },
    /// Text with no citation, or one that names a read that does not exist. Drawn as "No source",
    /// never styled as fact.
    Unsourced {
        /// The model's text.
        text: String,
    },
    /// What the model says it could not establish. Drawn as "Not established".
    NotEstablished {
        /// The model's text.
        text: String,
    },
}

/// A finished answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The blocks, in order.
    pub blocks: Vec<AnswerBlock>,
    /// The least fresh of the cited sources (`Freshness::least_fresh`); `None` when nothing is
    /// cited, because no freshness is honest then (rule A2). The stale banner comes from this.
    pub oldest: Option<Freshness>,
    /// Every read of the turn, cited or not, for "What I read".
    pub reads: Vec<Source>,
    /// Bytes of cluster data sent to the provider in this turn's requests.
    pub sent_bytes: u64,
    /// The provider host the questions and reads went to.
    pub host: String,
    /// The reply stopped at the model's output limit and may be incomplete. Set by the engine from
    /// the provider's stop reason; nothing was proposed from a cut-off turn.
    pub cut_off: bool,
}

impl Answer {
    /// When the oldest cited source went stale, if one did: the banner's time. The banner exists
    /// whether or not the model's text mentions it.
    pub fn stale_since(&self) -> Option<SystemTime> {
        match self.oldest {
            Some(Freshness::Stale { since }) => Some(since),
            Some(Freshness::Live | Freshness::Snapshot { .. }) | None => None,
        }
    }

    /// The ids cited by at least one claim, sorted.
    pub fn cited(&self) -> Vec<SourceId> {
        let mut ids: Vec<SourceId> = self
            .blocks
            .iter()
            .flat_map(|block| match block {
                AnswerBlock::Claim { sources, .. } => sources.clone(),
                AnswerBlock::Unsourced { .. } | AnswerBlock::NotEstablished { .. } => Vec::new(),
            })
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

/// How one read of a running turn stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadState {
    /// Still running.
    Running,
    /// Done; the source is what the model was given.
    Done(Source),
    /// Failed or refused; nothing was given to the model.
    Failed {
        /// Why, in words for the user.
        reason: String,
    },
}

/// One line of "reading ..." under a running question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadStep {
    /// What is being read, in the engine's words ("Pods in checkout").
    pub what: String,
    /// Where it stands.
    pub state: ReadState,
}

/// A conversation. Kept in memory only (Wave 7 O6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ConversationId(pub u64);

/// A proposal the assistant made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ProposalId(pub u64);

/// A change the assistant suggests. Closed (rule A3, Wave 7 O8). Not proposable, by absence: Helm
/// uninstall, Edit YAML, a node shell, any reveal, anything that touches a Secret (rule D7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProposalKind {
    /// Delete one pod.
    DeletePod(ObjectRef),
    /// Set a deployment's replicas.
    Scale {
        /// The deployment.
        target: ObjectRef,
        /// The replica count asked for.
        replicas: u32,
    },
    /// Rolling restart of a deployment.
    Restart(ObjectRef),
    /// Cordon a node.
    Cordon(ObjectRef),
    /// Uncordon a node.
    Uncordon(ObjectRef),
    /// Drain a node.
    Drain(ObjectRef),
    /// Roll a Helm release back to a revision.
    HelmRollback {
        /// The release.
        release: ReleaseRef,
        /// The revision whose content comes back.
        to: i64,
    },
}

/// What review runs for a proposal: the same two calls the screens make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposedAction {
    /// `Api::prepare(action, target)`.
    Cluster(Action, ObjectRef),
    /// `Api::prepare_helm(release, op)`.
    Helm(ReleaseRef, HelmOp),
}

impl ProposalKind {
    /// The call review makes. A scale to zero is destructive through [`Action::risk`] like a
    /// click on the Scale dialog is.
    pub fn proposed_action(&self) -> ProposedAction {
        match self {
            Self::DeletePod(target) => ProposedAction::Cluster(Action::DeletePod, target.clone()),
            Self::Scale { target, replicas } => ProposedAction::Cluster(
                Action::ScaleDeployment {
                    replicas: *replicas,
                },
                target.clone(),
            ),
            Self::Restart(target) => {
                ProposedAction::Cluster(Action::RestartDeployment, target.clone())
            }
            Self::Cordon(target) => ProposedAction::Cluster(Action::CordonNode, target.clone()),
            Self::Uncordon(target) => ProposedAction::Cluster(Action::UncordonNode, target.clone()),
            Self::Drain(target) => ProposedAction::Cluster(Action::DrainNode, target.clone()),
            Self::HelmRollback { release, to } => {
                ProposedAction::Helm(release.clone(), HelmOp::Rollback { to: *to })
            }
        }
    }

    /// The risk the confirmation will show (rule A4).
    pub fn risk(&self) -> ActionRisk {
        match self.proposed_action() {
            ProposedAction::Cluster(action, _) => action.risk(),
            ProposedAction::Helm(_, op) => op.risk(),
        }
    }

    /// The context the change is for.
    pub fn context(&self) -> &ContextId {
        match self {
            Self::DeletePod(target)
            | Self::Restart(target)
            | Self::Cordon(target)
            | Self::Uncordon(target)
            | Self::Drain(target)
            | Self::Scale { target, .. } => &target.context,
            Self::HelmRollback { release, .. } => &release.context,
        }
    }
}

/// A suggested change. It carries no dry run and no effect line: the engine computes them at
/// review (rule A10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// Its id, unique inside the app run.
    pub id: ProposalId,
    /// The conversation it came from.
    pub conversation: ConversationId,
    /// The context it is for. Review is refused on any other (rule A5).
    pub context: ContextId,
    /// The namespace it is for, when it has one.
    pub namespace: Option<String>,
    /// What it would do.
    pub kind: ProposalKind,
    /// A one-line title written by the engine ("Roll back payments-gateway to revision 14").
    pub title: String,
    /// The model's reasons, labelled as the model's words wherever drawn.
    pub why: String,
    /// When the proposal was made.
    pub proposed_at: SystemTime,
}

/// Who asked for a change. Carried by the plans, so the dialog says "Proposed by the assistant"
/// from it and the audit log (a later wave) can record it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    /// The user's own click.
    #[default]
    User,
    /// A proposal of the assistant. Review still needs the user to confirm.
    Assistant {
        /// The conversation.
        conversation: ConversationId,
        /// The proposal.
        proposal: ProposalId,
    },
    /// A proposal of the twin, made from an incident the user asked it to investigate. Review
    /// still needs the user to confirm (rules A10, D6).
    Twin {
        /// The incident.
        incident: crate::IncidentId,
    },
    /// A proposal of an MCP client (decision P6). Review still needs the user to confirm
    /// (rules A4, A10); `Api::mcp_client_name` gives the dialog its "MCP client `<name>`".
    Mcp {
        /// The client.
        client: crate::McpClientId,
        /// The proposal.
        proposal: ProposalId,
    },
}

/// What is still missing before the assistant can answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SetupStep {
    /// No provider is chosen.
    ChooseProvider,
    /// A compatible endpoint needs its address.
    SetEndpoint,
    /// The provider needs an API key and none is saved.
    AddKey,
    /// No model is chosen.
    ChooseModel,
    /// There is no system keychain, so no key can be saved and none is kept anywhere else
    /// (Wave 7 O3). A local endpoint that needs no key still works.
    KeychainUnavailable,
    /// Whether a keychain exists has not been checked yet. Checking can ask the system to unlock
    /// it, so it happens when the user opens the assistant or Settings, never at start-up.
    KeychainNotChecked,
}

impl SetupStep {
    /// The step in words for the empty panel and the Settings pane.
    pub fn label(self) -> &'static str {
        match self {
            Self::ChooseProvider => "Choose a model provider",
            Self::SetEndpoint => "Enter the endpoint address",
            Self::AddKey => "Save an API key in the system keychain",
            Self::ChooseModel => "Choose a model",
            Self::KeychainUnavailable => "Start a system keychain (GNOME Keyring or KWallet)",
            Self::KeychainNotChecked => "Check the system keychain",
        }
    }
}

/// Where the model runs, for the badge in the panel header and "Sent N KB to host".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderLabel {
    /// Which provider.
    pub kind: ProviderKind,
    /// The host the requests go to.
    pub host: String,
    /// Whether the host is on this machine.
    pub local: bool,
}

/// How the API key stands. There is no session-only key: with no keychain none is kept (O3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyState {
    /// A key is saved in the system keychain.
    InKeychain,
    /// The endpoint is on this machine and needs no key.
    NotNeeded,
}

/// A model a provider offers, as "Load models" lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEntry {
    /// The id sent in requests.
    pub id: String,
    /// The provider's label for it, or the id when it gives none.
    pub label: String,
}

/// What is known of the system keychain, for Settings > Assistant ("Keychain: ..." in the mock).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeychainState {
    /// Not asked yet. Asking can make the system unlock the keychain, so it never happens at
    /// start-up (rule D6).
    Unchecked,
    /// There is no keychain (no Secret Service, for example). No key can be saved and none is kept
    /// anywhere else, not in memory and not on disk (Wave 7 O3).
    Unavailable {
        /// What the system said, for the pane.
        reason: String,
    },
    /// There is a keychain and no key is saved.
    NoKey,
    /// There is a keychain and a key is saved.
    KeySaved,
}

/// Whether the assistant can answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssistantStatus {
    /// Something is missing; nothing has been sent anywhere.
    NotConfigured {
        /// What is missing, in the order to do it.
        missing: Vec<SetupStep>,
    },
    /// A provider, a model and a key (or none needed) are set.
    Ready {
        /// Where the model runs.
        provider: ProviderLabel,
        /// The model's id.
        model: String,
        /// How the key stands.
        key: KeyState,
    },
}

/// Why a turn did not produce an answer. Closed, with no `Other(String)` (rule A3): each case is
/// drawn as its own state. `Debug` never prints the provider's text, which can echo a key
/// fragment; the text is read through [`AssistantError::provider_message`] and shown once.
#[derive(Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum AssistantError {
    /// No provider is set up.
    #[error("no model is set up")]
    NoProvider,
    /// The provider answered 401 or 403.
    #[error("the provider rejected the key (HTTP {status})")]
    KeyRejected {
        /// The status code.
        status: u16,
    },
    /// The provider could not be reached.
    #[error("could not reach {host} after {after:?}")]
    Unreachable {
        /// The host.
        host: String,
        /// How long the attempt lasted.
        after: Duration,
    },
    /// The provider answered 429.
    #[error("the provider is rate limiting this key")]
    RateLimited {
        /// The wait the provider asked for, when it said.
        retry_after: Option<Duration>,
    },
    /// The provider answered with another failure, or the stream ended without finishing.
    #[error("the provider failed (HTTP {status:?})")]
    ProviderFailed {
        /// The status code, when there was one.
        status: Option<u16>,
        /// The provider's text, cut to [`PROVIDER_MESSAGE_CAP`] bytes. Shown once, never logged.
        message: String,
    },
    /// The reply stopped at the model's output limit.
    #[error("the reply was cut off at the model's output limit")]
    CutOff,
    /// The turn used its 24 rounds without finishing.
    #[error("the question needed more rounds than are allowed")]
    RoundLimit,
    /// The app is locked.
    #[error("the app is locked")]
    Locked,
    /// The conversation does not exist or is about another context; a conversation is bound to
    /// the context it started on.
    #[error("that conversation is not on this context")]
    WrongContext,
    /// The user pressed Stop, or closed the question.
    #[error("stopped")]
    Cancelled,
}

impl AssistantError {
    /// A [`AssistantError::ProviderFailed`] with its text cut to the cap on a character boundary.
    pub fn provider_failed(status: Option<u16>, message: &str) -> Self {
        let mut end = message.len().min(PROVIDER_MESSAGE_CAP);
        while !message.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        Self::ProviderFailed {
            status,
            message: message.get(..end).unwrap_or_default().to_owned(),
        }
    }

    /// The provider's own text, for the one place that shows it.
    pub fn provider_message(&self) -> Option<&str> {
        match self {
            Self::ProviderFailed { message, .. } => Some(message),
            Self::NoProvider
            | Self::KeyRejected { .. }
            | Self::Unreachable { .. }
            | Self::RateLimited { .. }
            | Self::CutOff
            | Self::RoundLimit
            | Self::Locked
            | Self::WrongContext
            | Self::Cancelled => None,
        }
    }
}

impl fmt::Debug for AssistantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProvider => f.write_str("NoProvider"),
            Self::KeyRejected { status } => write!(f, "KeyRejected {{ status: {status} }}"),
            Self::Unreachable { host, after } => {
                write!(f, "Unreachable {{ host: {host:?}, after: {after:?} }}")
            }
            Self::RateLimited { retry_after } => {
                write!(f, "RateLimited {{ retry_after: {retry_after:?} }}")
            }
            Self::ProviderFailed { status, message } => write!(
                f,
                "ProviderFailed {{ status: {status:?}, message: <{} bytes> }}",
                message.len()
            ),
            Self::CutOff => f.write_str("CutOff"),
            Self::RoundLimit => f.write_str("RoundLimit"),
            Self::Locked => f.write_str("Locked"),
            Self::WrongContext => f.write_str("WrongContext"),
            Self::Cancelled => f.write_str("Cancelled"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn pod(name: &str) -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("payments".to_owned()),
            kind: crate::ResourceKind::Pod,
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_source_id_is_cited_as_s_and_its_number() {
        // provenance: derived from the Wave 7 plan, "Citations": ids are cited as `[s3]`.
        assert_eq!(SourceId(3).to_string(), "s3");
    }

    #[test]
    fn provider_text_is_cut_to_500_bytes_on_a_character_boundary() {
        // provenance: derived from the Wave 7 plan: message "cut to 500 B". 'é' is 2 bytes, so 251
        // of them are 502 bytes and the cut at 500 keeps 250 whole characters.
        let long = "é".repeat(251);
        let error = AssistantError::provider_failed(Some(500), &long);
        assert_eq!(error.provider_message().map(str::len), Some(500));
        let short = AssistantError::provider_failed(None, "overloaded");
        assert_eq!(short.provider_message(), Some("overloaded"));
    }

    #[test]
    fn debug_and_display_never_print_the_providers_text() {
        // provenance: derived from rule D7 and the advisor's review: a provider can echo a key
        // fragment in its error body, so only the byte count is printed.
        let error = AssistantError::provider_failed(Some(400), "bad key sk-test-CANARY-0001");
        assert!(!format!("{error:?}").contains("CANARY"));
        assert!(!error.to_string().contains("CANARY"));
        assert!(format!("{error:?}").contains("27 bytes"));
    }

    #[test]
    fn stale_since_comes_only_from_a_stale_oldest_source() {
        // provenance: derived from rule A2: the banner is the engine's, set by `oldest` alone.
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        let answer = |oldest| Answer {
            blocks: Vec::new(),
            oldest,
            reads: Vec::new(),
            sent_bytes: 0,
            host: "api.example.com".to_owned(),
            cut_off: false,
        };
        assert_eq!(
            answer(Some(Freshness::Stale { since: t })).stale_since(),
            Some(t)
        );
        assert_eq!(
            answer(Some(Freshness::Snapshot { at: t })).stale_since(),
            None
        );
        assert_eq!(answer(Some(Freshness::Live)).stale_since(), None);
        assert_eq!(answer(None).stale_since(), None);
    }

    #[test]
    fn a_proposal_kind_maps_to_the_action_the_screens_prepare() {
        // provenance: derived from rule A10 and `Action::risk`: a proposal uses the same
        // actions as a click; scale to zero is destructive, scale to 3 is a write.
        let deploy = ObjectRef {
            kind: crate::ResourceKind::Deployment,
            ..pod("payments-gateway")
        };
        let scale0 = ProposalKind::Scale {
            target: deploy.clone(),
            replicas: 0,
        };
        let scale3 = ProposalKind::Scale {
            target: deploy,
            replicas: 3,
        };
        assert_eq!(scale0.risk(), ActionRisk::Destructive);
        assert_eq!(scale3.risk(), ActionRisk::Write);
        assert_eq!(
            ProposalKind::DeletePod(pod("a")).proposed_action(),
            ProposedAction::Cluster(Action::DeletePod, pod("a"))
        );
        let rollback = ProposalKind::HelmRollback {
            release: ReleaseRef {
                context: ContextId("staging-eu".to_owned()),
                namespace: "payments".to_owned(),
                name: "payments-gateway".to_owned(),
            },
            to: 14,
        };
        assert_eq!(rollback.risk(), ActionRisk::Destructive);
        assert_eq!(rollback.context().as_str(), "staging-eu");
    }

    #[test]
    fn cited_ids_are_sorted_and_unique() {
        // provenance: derived from rule A7 (deterministic output).
        let answer = Answer {
            blocks: vec![
                AnswerBlock::Claim {
                    text: "a".to_owned(),
                    sources: vec![SourceId(2), SourceId(1)],
                },
                AnswerBlock::Unsourced {
                    text: "b".to_owned(),
                },
                AnswerBlock::Claim {
                    text: "c".to_owned(),
                    sources: vec![SourceId(2)],
                },
            ],
            oldest: None,
            reads: Vec::new(),
            sent_bytes: 0,
            host: String::new(),
            cut_off: false,
        };
        assert_eq!(answer.cited(), vec![SourceId(1), SourceId(2)]);
    }
}
