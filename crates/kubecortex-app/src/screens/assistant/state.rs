//! The conversations on screen, in memory only (decision O6), and the tickets they wait on: the
//! running turn of each and the review of each proposal.

use kubecortex_api::{AssistantInput, ProposalReview, Ticket, TicketPoll, TurnPoll, TurnTicket};
use kubecortex_core::{
    Answer, AssistantError, ContextId, ConversationId, Proposal, ProposalId, ReadState, ReadStep,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

/// One row of a conversation.
#[derive(Debug)]
pub(super) enum Entry {
    /// What the user sent (for Ask why, the question the engine wrote).
    Me(String),
    /// What the assistant answered, and what it proposed.
    Answer(Box<Answer>, Vec<Proposal>),
    /// Why a turn ended without an answer.
    Failed(AssistantError),
    /// A turn the user stopped, with the reads that had finished.
    Stopped(Vec<ReadStep>),
}

/// Where a proposal's review stands. Absent: not asked for yet.
pub(super) enum Review {
    /// `Api::review_proposal` is working.
    Pending(Ticket<ProposalReview>),
    /// The review did not open a dialog; the card says why.
    Told {
        /// The notice's title.
        title: &'static str,
        /// The engine's reason, or ours for a review that did not finish.
        text: String,
    },
}

/// The measured heights of drawn rows, so a long conversation lays out only what is in view
/// (rule D10). Invalid when the panel's width changes.
#[derive(Debug, Default)]
pub(super) struct Heights {
    pub(super) width: f32,
    pub(super) rows: Vec<Option<f32>>,
}

/// One conversation, bound to the context it started on.
pub(super) struct Conversation {
    pub(super) id: ConversationId,
    pub(super) context: ContextId,
    pub(super) title: String,
    pub(super) started: SystemTime,
    pub(super) entries: Vec<Entry>,
    turn: Option<TurnTicket>,
    pub(super) steps: Vec<ReadStep>,
    /// What to send for "Send again".
    pub(super) last: Option<AssistantInput>,
    pub(super) dismissed: BTreeSet<ProposalId>,
    pub(super) reviews: BTreeMap<ProposalId, Review>,
    pub(super) heights: Heights,
}

impl Conversation {
    pub(super) fn new(
        id: ConversationId,
        context: ContextId,
        title: String,
        started: SystemTime,
    ) -> Self {
        Self {
            id,
            context,
            title,
            started,
            entries: Vec::new(),
            turn: None,
            steps: Vec::new(),
            last: None,
            dismissed: BTreeSet::new(),
            reviews: BTreeMap::new(),
            heights: Heights::default(),
        }
    }

    /// Whether a turn of this conversation is running.
    pub(super) fn running(&self) -> bool {
        self.turn.is_some()
    }
}

/// A reviewed proposal ready for the dialog.
pub(crate) struct Opened {
    /// The proposal.
    pub(crate) proposal: ProposalId,
    /// The conversation it is in.
    pub(crate) conversation: ConversationId,
    /// The plan the engine prepared.
    pub(crate) review: ProposalReview,
}

/// The conversations on screen, in memory only.
#[derive(Default)]
pub(crate) struct AssistantState {
    pub(super) input: String,
    pub(super) conversations: Vec<Conversation>,
    pub(super) selected: Option<usize>,
    opened: Vec<Opened>,
}

impl std::fmt::Debug for AssistantState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssistantState")
            .field("conversations", &self.conversations.len())
            .field("running", &self.running())
            .finish_non_exhaustive()
    }
}

impl AssistantState {
    /// Whether any turn is running.
    pub(crate) fn running(&self) -> bool {
        self.conversations.iter().any(Conversation::running)
    }

    /// Whether the full contract is still owed: nothing is selected, or the session has one
    /// conversation with at most its first question (U6). After that the contract is one line.
    pub(super) fn first_question(&self) -> bool {
        match self.current() {
            None => true,
            Some(c) => {
                let asked = c
                    .entries
                    .iter()
                    .filter(|e| matches!(e, Entry::Me(_)))
                    .count();
                self.conversations.len() == 1 && asked <= 1
            }
        }
    }

    /// The selected conversation.
    pub(super) fn current(&self) -> Option<&Conversation> {
        self.selected.and_then(|i| self.conversations.get(i))
    }

    /// The selected conversation, mutably.
    pub(super) fn current_mut(&mut self) -> Option<&mut Conversation> {
        self.selected.and_then(|i| self.conversations.get_mut(i))
    }

    /// The conversation to continue on `context`: the selected one when it started there. A
    /// conversation stays on the context it started on (the mock: "Sending here starts a new
    /// one").
    pub(crate) fn conversation_on(&self, context: &ContextId) -> Option<ConversationId> {
        self.current()
            .and_then(|c| (&c.context == context).then_some(c.id))
    }

    /// What "Send again" sends: the last input of the selected conversation.
    pub(crate) fn last_input(&self) -> Option<AssistantInput> {
        self.current().and_then(|c| c.last.clone())
    }

    /// Starts showing a turn the app sent: the conversation it belongs to is selected, or made.
    pub(crate) fn begin(
        &mut self,
        shown: String,
        input: AssistantInput,
        context: &ContextId,
        ticket: TurnTicket,
        now: SystemTime,
    ) {
        let id = ticket.conversation();
        let at = self.conversations.iter().position(|c| c.id == id);
        let index = at.unwrap_or_else(|| {
            self.conversations
                .push(Conversation::new(id, context.clone(), shown.clone(), now));
            self.conversations.len().saturating_sub(1)
        });
        self.selected = Some(index);
        if let Some(conversation) = self.conversations.get_mut(index) {
            conversation.entries.push(Entry::Me(shown));
            conversation.last = Some(input);
            conversation.steps.clear();
            conversation.turn = Some(ticket);
        }
    }

    /// Stops the running turns; each answers as a failure `Cancelled`.
    pub(crate) fn stop(&mut self) {
        for conversation in &self.conversations {
            if let Some(turn) = &conversation.turn {
                turn.cancel();
            }
        }
    }

    /// Takes what running turns and reviews have produced since the last frame. `true` while
    /// something still runs.
    pub(crate) fn poll(&mut self) -> bool {
        let mut waiting = false;
        for conversation in &mut self.conversations {
            waiting |= poll_turn(conversation);
            waiting |= poll_reviews(conversation, &mut self.opened);
        }
        waiting
    }

    /// Starts watching the review of `proposal` in the selected conversation.
    pub(crate) fn begin_review(&mut self, proposal: ProposalId, ticket: Ticket<ProposalReview>) {
        if let Some(conversation) = self.current_mut() {
            conversation
                .reviews
                .insert(proposal, Review::Pending(ticket));
        }
    }

    /// A review that opened a plan, once. The app puts it in the dialog.
    pub(crate) fn take_opened(&mut self) -> Option<Opened> {
        (!self.opened.is_empty()).then(|| self.opened.remove(0))
    }

    /// The context the selected conversation is on.
    pub(crate) fn selected_context(&self) -> Option<&ContextId> {
        self.current().map(|c| &c.context)
    }

    /// The context the conversation `id` is on.
    pub(crate) fn context_of(&self, id: ConversationId) -> Option<&ContextId> {
        self.conversations
            .iter()
            .find(|c| c.id == id)
            .map(|c| &c.context)
    }

    /// The dialog could not open (another one is open): the card says so.
    pub(crate) fn review_not_opened(
        &mut self,
        conversation: ConversationId,
        proposal: ProposalId,
        text: &str,
    ) {
        if let Some(conversation) = self.conversations.iter_mut().find(|c| c.id == conversation) {
            conversation.reviews.insert(
                proposal,
                Review::Told {
                    title: "Not opened",
                    text: text.to_owned(),
                },
            );
        }
    }

    /// Forgets the conversations (the lock drops what is on screen).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

fn poll_turn(conversation: &mut Conversation) -> bool {
    let Some(turn) = conversation.turn.as_mut() else {
        return false;
    };
    match turn.poll() {
        TurnPoll::Reading(steps) => {
            conversation.steps = steps;
            return true;
        }
        TurnPoll::Done(answer, proposals) => conversation
            .entries
            .push(Entry::Answer(Box::new(answer), proposals)),
        TurnPoll::Failed(AssistantError::Cancelled) => {
            // The mock lists the reads that finished; the one still running was cut short.
            let mut steps = std::mem::take(&mut conversation.steps);
            steps.retain(|step| matches!(step.state, ReadState::Done(_)));
            conversation.entries.push(Entry::Stopped(steps));
        }
        TurnPoll::Failed(error) => conversation.entries.push(Entry::Failed(error)),
        TurnPoll::Taken => {}
    }
    conversation.turn = None;
    conversation.steps.clear();
    false
}

fn poll_reviews(conversation: &mut Conversation, opened: &mut Vec<Opened>) -> bool {
    let mut waiting = false;
    let ids: Vec<ProposalId> = conversation.reviews.keys().copied().collect();
    for id in ids {
        let Some(Review::Pending(ticket)) = conversation.reviews.get_mut(&id) else {
            continue;
        };
        let told = |title, text: String| Review::Told { title, text };
        let next = match ticket.poll() {
            TicketPoll::Pending => {
                waiting = true;
                continue;
            }
            TicketPoll::Lost => Some(told(
                "Not opened",
                "The review stopped before it answered. Nothing was prepared.".to_owned(),
            )),
            TicketPoll::Ready(review) => match review {
                ProposalReview::Action(_) | ProposalReview::Helm(_) => {
                    opened.push(Opened {
                        proposal: id,
                        conversation: conversation.id,
                        review,
                    });
                    None
                }
                ProposalReview::WrongContext { proposal_context } => Some(told(
                    "Not on this context",
                    format!(
                        "This proposal is for {}. Switch to it to review.",
                        proposal_context.as_str()
                    ),
                )),
                ProposalReview::Moved { reason } | ProposalReview::Refused { reason } => {
                    Some(told("Not opened", reason))
                }
            },
        };
        match next {
            Some(told) => conversation.reviews.insert(id, told),
            None => conversation.reviews.remove(&id),
        };
    }
    waiting
}
