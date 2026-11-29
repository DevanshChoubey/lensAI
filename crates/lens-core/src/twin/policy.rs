//! Policies: what the twin watches and what each context may spend. The switches the mock draws
//! disabled stay disabled, with the rule that blocks them (D6, A10).

use super::{Budget, NotCheckedReason};
use crate::ContextId;
use serde::{Deserialize, Serialize};

/// A switch the mock draws and today's rules keep off. There is no setting key behind any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BlockedSwitch {
    /// Start an investigation from a finding without a button press.
    InvestigateByItself,
    /// Make a change without a person confirming it.
    MayActAlone,
    /// Post to Slack.
    PostToSlack,
    /// Post to a ticket system.
    PostToTicket,
}

impl BlockedSwitch {
    /// Every switch, in the mock's order.
    pub const ALL: [Self; 4] = [
        Self::InvestigateByItself,
        Self::MayActAlone,
        Self::PostToSlack,
        Self::PostToTicket,
    ];

    /// The switch's label.
    pub fn label(self) -> &'static str {
        match self {
            Self::InvestigateByItself => "Investigate new findings by itself",
            Self::MayActAlone => "May act alone",
            Self::PostToSlack => "Post to Slack",
            Self::PostToTicket => "Post to a ticket system",
        }
    }

    /// The rule that blocks it, in words for the disabled row.
    pub fn rule(self) -> &'static str {
        match self {
            Self::InvestigateByItself => {
                "Rule D6: the model is contacted only when you press Investigate."
            }
            Self::MayActAlone => {
                "Rule A10: the twin only proposes; a person confirms every change."
            }
            Self::PostToSlack | Self::PostToTicket => {
                "Rule D6: nothing is sent anywhere but the cluster and the model you chose. \
                 The target is stored; no post is made."
            }
        }
    }
}

/// Where posts would go if they were built. Stored, never used (Wave 8 O4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyTargets {
    /// A Slack channel name.
    pub slack: Option<String>,
    /// A ticket project.
    pub ticket: Option<String>,
}

/// One namespace's watch switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespacePolicy {
    /// The namespace.
    pub name: String,
    /// Whether the user marked it watched.
    pub watched: bool,
    /// Why it cannot be watched (forbidden), shown disabled and counted as could not check.
    pub blocked: Option<NotCheckedReason>,
}

/// One context's policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextPolicy {
    /// The context.
    pub context: ContextId,
    /// Whether the user marked it watched. Turning it on starts nothing until Start (rule D6).
    pub watched: bool,
    /// Why it cannot be watched (signed out), shown disabled.
    pub blocked: Option<NotCheckedReason>,
    /// Its namespaces.
    pub namespaces: Vec<NamespacePolicy>,
    /// Its budget.
    pub budget: Budget,
    /// Post targets (stored, unused).
    pub notify: NotifyTargets,
}

/// The twin's policies for every context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwinPolicy {
    /// One entry per context, sorted by name.
    pub contexts: Vec<ContextPolicy>,
}

/// A change to a policy (validated by the engine: budgets at least 1, upper caps in code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyChange {
    /// Watch or unwatch a context.
    WatchContext {
        /// The context.
        context: ContextId,
        /// The new value.
        watched: bool,
    },
    /// Watch or unwatch a namespace.
    WatchNamespace {
        /// The context.
        context: ContextId,
        /// The namespace.
        namespace: String,
        /// The new value.
        watched: bool,
    },
    /// Replace a context's budget.
    SetBudget {
        /// The context.
        context: ContextId,
        /// The new budget.
        budget: Budget,
    },
}
