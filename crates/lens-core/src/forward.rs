//! Port forwards' types (rules A1, A2): what to forward, and the state of each forward. The
//! listener and the byte copying are in `lens-api`.

use crate::{ContextId, ObjectRef, QueryError, ResourceKind, Tone};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::time::SystemTime;

/// Names one forward for the life of the app. Never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ForwardId(pub u64);

/// What to forward.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardRequest {
    /// A pod or a service. Any other kind is refused.
    pub target: ObjectRef,
    /// The port on the pod (for a service, the service's target port as the user knows it).
    pub remote_port: u16,
    /// The local port to listen on. `None` lets the OS pick; a port that is taken is a failure,
    /// never silently another port.
    pub local_port: Option<u16>,
}

/// Where a forward is in its life (rule A2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForwardState {
    /// Binding the local port and finding a pod.
    Starting,
    /// Listening on `local` (always 127.0.0.1) and forwarding to `pod`.
    Active {
        /// The loopback address that is listening.
        local: SocketAddr,
        /// The pod connections go to.
        pod: String,
    },
    /// The pod went away; the forward keeps its local port and looks for another ready pod.
    Reconnecting {
        /// Why, for example "pod restarted".
        reason: String,
    },
    /// It could not start or broke for good.
    Failed(QueryError),
    /// Stopped by the user, by a context's removal or by the app quitting.
    Stopped,
}

impl ForwardState {
    /// The colour of the state pill (rule C5).
    pub fn tone(&self) -> Tone {
        match self {
            Self::Active { .. } => Tone::Ok,
            Self::Starting | Self::Reconnecting { .. } => Tone::Warn,
            Self::Failed(_) => Tone::Bad,
            Self::Stopped => Tone::Idle,
        }
    }

    /// The pill's words: "Active", "Reconnecting, pod restarted", "Starting", "Failed", "Stopped".
    pub fn label(&self) -> String {
        match self {
            Self::Starting => "Starting".to_owned(),
            Self::Active { .. } => "Active".to_owned(),
            Self::Reconnecting { reason } => format!("Reconnecting, {reason}"),
            Self::Failed(_) => "Failed".to_owned(),
            Self::Stopped => "Stopped".to_owned(),
        }
    }
}

/// One row of the Port forwards screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardSummary {
    /// Names the forward, for `Api::stop_forward`.
    pub id: ForwardId,
    /// What is forwarded.
    pub target: ObjectRef,
    /// The remote port.
    pub remote_port: u16,
    /// The local port asked for, if any.
    pub requested_local_port: Option<u16>,
    /// Where it is now.
    pub state: ForwardState,
    /// When it was started, by the injected clock.
    pub opened_at: SystemTime,
}

impl ForwardSummary {
    /// The context the target lives in.
    pub fn context(&self) -> &ContextId {
        &self.target.context
    }

    /// The target as the mock writes it: `svc/checkout-api`, `pod/fraud-score-0`.
    pub fn target_label(&self) -> String {
        let kind = self.target.kind;
        let prefix = if kind == ResourceKind::Service {
            "svc"
        } else if kind == ResourceKind::Pod {
            "pod"
        } else {
            kind.as_str()
        };
        format!("{prefix}/{}", self.target.name)
    }

    /// The listening address while the forward is active.
    pub fn local(&self) -> Option<SocketAddr> {
        match &self.state {
            ForwardState::Active { local, .. } => Some(*local),
            ForwardState::Starting
            | ForwardState::Reconnecting { .. }
            | ForwardState::Failed(_)
            | ForwardState::Stopped => None,
        }
    }

    /// `http://127.0.0.1:8080` while active, for Copy URL. Whether the remote speaks HTTP is not
    /// known; the scheme is the user's to change.
    pub fn url(&self) -> Option<String> {
        self.local().map(|addr| format!("http://{addr}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_say_what_the_mock_says() {
        // provenance: observed in design/mock/index.html SCREENS.forwards: "Active" and
        // "Reconnecting, pod restarted"; Active is ok, Reconnecting is warn.
        let active = ForwardState::Active {
            local: SocketAddr::from(([127, 0, 0, 1], 8080)),
            pod: "checkout-api-1".to_owned(),
        };
        assert_eq!(
            (active.label().as_str(), active.tone()),
            ("Active", Tone::Ok)
        );
        let again = ForwardState::Reconnecting {
            reason: "pod restarted".to_owned(),
        };
        assert_eq!(again.label(), "Reconnecting, pod restarted");
        assert_eq!(again.tone(), Tone::Warn);
        assert_eq!(ForwardState::Stopped.tone(), Tone::Idle);
    }

    #[test]
    fn a_summary_reads_like_the_mock_row() {
        // provenance: observed in design/mock/index.html FORWARDS: target "svc/checkout-api",
        // local "127.0.0.1:8080".
        let summary = ForwardSummary {
            id: ForwardId(1),
            target: ObjectRef {
                context: ContextId("staging-eu".into()),
                namespace: Some("checkout".into()),
                kind: ResourceKind::Service,
                name: "checkout-api".into(),
            },
            remote_port: 80,
            requested_local_port: Some(8080),
            state: ForwardState::Active {
                local: SocketAddr::from(([127, 0, 0, 1], 8080)),
                pod: "checkout-api-7d9f8c6b5-2xkqp".into(),
            },
            opened_at: std::time::UNIX_EPOCH,
        };
        assert_eq!(summary.target_label(), "svc/checkout-api");
        assert_eq!(summary.url().as_deref(), Some("http://127.0.0.1:8080"));
    }
}
