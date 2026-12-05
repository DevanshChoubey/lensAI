//! The MCP proposal registry: what clients proposed, bound to the context epoch at the time
//! (rule A5), until the user confirms, declines, or it expires. It holds requests, never plans:
//! a plan is made only when the user opens the proposal in the app (`Api::review_mcp_proposal`).

use super::limits::PROPOSAL_TTL;
#[cfg(any(unix, test))]
use kubecortex_core::McpClientId;
use kubecortex_core::{ContextId, McpProposal, McpProposalState, ProposalId};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

/// The most proposals kept; the oldest closed ones go first.
#[cfg(any(unix, test))]
const KEEP: usize = 200;
/// The most open proposals one client may have.
#[cfg(any(unix, test))]
pub(crate) const OPEN_PER_CLIENT: usize = 20;

/// One proposal and what review checks it against.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) proposal: McpProposal,
    /// The context epoch when it was made.
    pub(crate) epoch: u64,
    /// For a rollback: the revision the client said it read.
    pub(crate) seen_revision: Option<i64>,
}

#[derive(Debug, Default)]
pub(crate) struct Registry {
    entries: BTreeMap<ProposalId, Entry>,
}

impl Registry {
    /// How many open proposals `client` has.
    #[cfg(any(unix, test))]
    pub(crate) fn open_of(&self, client: McpClientId) -> usize {
        self.entries
            .values()
            .filter(|e| e.proposal.client == client && e.proposal.state.is_open())
            .count()
    }

    #[cfg(any(unix, test))]
    pub(crate) fn insert(&mut self, entry: Entry) {
        self.entries.insert(entry.proposal.id, entry);
        while self.entries.len() > KEEP {
            let oldest_closed = self
                .entries
                .iter()
                .find(|(_, e)| !e.proposal.state.is_open())
                .map(|(id, _)| *id);
            match oldest_closed {
                Some(id) => {
                    self.entries.remove(&id);
                }
                None => break,
            }
        }
    }

    /// Expires every open proposal whose time ran out or whose context epoch moved (rule A5).
    pub(crate) fn refresh(&mut self, now: SystemTime, epoch_of: impl Fn(&ContextId) -> u64) {
        for entry in self.entries.values_mut() {
            if !entry.proposal.state.is_open() {
                continue;
            }
            let age = now
                .duration_since(entry.proposal.proposed_at)
                .unwrap_or(Duration::ZERO);
            let reason = if age >= PROPOSAL_TTL {
                Some(format!(
                    "not confirmed within {} minutes",
                    PROPOSAL_TTL.as_secs() / 60
                ))
            } else if epoch_of(entry.proposal.change.context()) != entry.epoch {
                Some("the context or namespace was switched after it was proposed".to_owned())
            } else {
                None
            };
            if let Some(reason) = reason {
                entry.proposal.state = McpProposalState::Expired { reason };
            }
        }
    }

    /// The proposal, only for the client that made it (a client cannot read another's).
    #[cfg(any(unix, test))]
    pub(crate) fn of_client(&self, id: ProposalId, client: McpClientId) -> Option<&McpProposal> {
        self.entries
            .get(&id)
            .map(|e| &e.proposal)
            .filter(|p| p.client == client)
    }

    pub(crate) fn get(&self, id: ProposalId) -> Option<&Entry> {
        self.entries.get(&id)
    }

    /// Sets the state of an open proposal; a closed one keeps its state. Returns whether it
    /// changed.
    pub(crate) fn set_state(&mut self, id: ProposalId, state: McpProposalState) -> bool {
        match self.entries.get_mut(&id) {
            Some(entry) if entry.proposal.state.is_open() => {
                entry.proposal.state = state;
                true
            }
            Some(_) | None => false,
        }
    }

    /// Every proposal, newest first.
    pub(crate) fn list(&self) -> Vec<McpProposal> {
        self.entries
            .values()
            .rev()
            .map(|e| e.proposal.clone())
            .collect()
    }

    /// Turns an open proposal into a pull request draft, for good: its context is production
    /// (owner decision 2026-11-30). Returns whether it was open.
    pub(crate) fn make_draft(&mut self, proposal: ProposalId) -> bool {
        match self.entries.get_mut(&proposal) {
            Some(entry) if entry.proposal.state.is_open() => {
                let draft = kubecortex_core::PullRequestDraft::of(
                    entry.proposal.change.clone(),
                    entry.proposal.why.clone(),
                );
                entry.proposal.state = McpProposalState::PullRequestDraft { draft };
                true
            }
            Some(_) | None => false,
        }
    }

    /// Expires every open proposal with `reason` (the server stopped, the client was removed).
    pub(crate) fn expire_where(&mut self, reason: &str, which: impl Fn(&McpProposal) -> bool) {
        for entry in self.entries.values_mut() {
            if entry.proposal.state.is_open() && which(&entry.proposal) {
                entry.proposal.state = McpProposalState::Expired {
                    reason: reason.to_owned(),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{Action, McpChange, ObjectRef, ResourceKind};
    use std::time::UNIX_EPOCH;

    fn ctx() -> ContextId {
        ContextId("staging-eu".to_owned())
    }

    fn entry(id: u64, client: u64, at: SystemTime) -> Entry {
        let change = McpChange::Cluster {
            action: Action::RestartDeployment,
            target: ObjectRef {
                context: ctx(),
                namespace: Some("payments".to_owned()),
                kind: ResourceKind::Deployment,
                name: "api".to_owned(),
            },
        };
        Entry {
            proposal: McpProposal {
                id: ProposalId(id),
                client: McpClientId(client),
                client_name: "editor".to_owned(),
                title: change.title(),
                change,
                why: "restart".to_owned(),
                proposed_at: at,
                state: McpProposalState::Pending,
            },
            epoch: 0,
            seen_revision: None,
        }
    }

    #[test]
    fn a_proposal_expires_after_its_time_or_a_context_switch() {
        // derived: PROPOSAL_TTL (15 minutes, this design) and rule A5 (switching context cancels
        // pending confirmations).
        let t0 = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut reg = Registry::default();
        reg.insert(entry(1, 1, t0));
        reg.insert(entry(2, 1, t0 + Duration::from_secs(600)));
        reg.refresh(t0 + Duration::from_secs(899), |_| 0);
        assert_eq!(
            reg.get(ProposalId(1)).unwrap().proposal.state,
            McpProposalState::Pending
        );
        reg.refresh(t0 + Duration::from_mins(15), |_| 0);
        assert!(matches!(
            reg.get(ProposalId(1)).unwrap().proposal.state,
            McpProposalState::Expired { .. }
        ));
        assert_eq!(
            reg.get(ProposalId(2)).unwrap().proposal.state,
            McpProposalState::Pending
        );
        reg.refresh(t0 + Duration::from_secs(901), |_| 1);
        assert!(matches!(
            &reg.get(ProposalId(2)).unwrap().proposal.state,
            McpProposalState::Expired { reason } if reason.contains("switched")
        ));
    }

    #[test]
    fn a_client_reads_only_its_own_proposals_and_a_closed_one_stays_closed() {
        // derived: proposal ids are a shared counter, so ownership is checked (this design).
        let t0 = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut reg = Registry::default();
        reg.insert(entry(5, 1, t0));
        assert!(reg.of_client(ProposalId(5), McpClientId(1)).is_some());
        assert!(reg.of_client(ProposalId(5), McpClientId(2)).is_none());
        assert!(reg.set_state(
            ProposalId(5),
            McpProposalState::Declined {
                reason: String::new()
            }
        ));
        assert!(!reg.set_state(ProposalId(5), McpProposalState::InReview));
        assert_eq!(reg.open_of(McpClientId(1)), 0);
    }
}
