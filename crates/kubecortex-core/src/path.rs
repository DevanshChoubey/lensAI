//! The Path tab's shapes (Wave 38, `gpath` in the mock): the hops from an Ingress rule, a Gateway
//! route or a Service down to ready pods, each with a state and one line of words, and the
//! click-only live checks. Built by `kubecortex-api` (rule C5); the screen draws what is here.
//! A hop the engine could not work out is [`HopState::Unknown`] with the reason in its text (the
//! engine's `Unsupported { reason }`), never a guess (rule A1).

use crate::ObjectRef;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// How one hop stands (closed, rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HopState {
    /// Traffic gets through this hop.
    Passes,
    /// Traffic gets through, but not as it should (some endpoints are not ready).
    Degraded,
    /// Traffic stops here.
    Broken,
    /// An earlier hop is broken, so this one was not looked at.
    NotChecked,
    /// Could not be worked out: a kind that was not read, or a read that was refused. The text
    /// says why.
    Unknown,
}

impl HopState {
    /// The chip's words.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Passes => "Passes",
            Self::Degraded => "Degraded",
            Self::Broken => "Broken",
            Self::NotChecked => "Not checked",
            Self::Unknown => "Unknown",
        }
    }
}

/// One hop of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathHop {
    /// What the hop is: Rule, Address, Gateway, Route, Service, Ready pods, Network policy, From.
    pub title: String,
    /// Its state.
    pub state: HopState,
    /// One line of what was found, without a closing full stop (the screen adds it). Empty for a
    /// hop that was not checked.
    pub text: String,
    /// A line in smaller type under the text (the policy hop's "predicted" note).
    pub note: Option<String>,
}

/// What the path comes to, worked out from the hops by [`PathReport::verdict`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathVerdict {
    /// The first broken hop, as a zero-based index.
    BrokenAt(usize),
    /// No hop is broken; the first hop that could not be worked out.
    UnknownAt(usize),
    /// No hop is broken or unknown; the first degraded hop.
    DegradedAt(usize),
    /// Every hop passes.
    Reaches,
}

/// Where a Service path starts, for the policy prediction (the sender).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathSource {
    /// The button's words ("From pods app=checkout-api in checkout").
    pub label: String,
    /// What the source is, so the same choice is asked again after a re-read.
    pub key: String,
}

/// What a live check may call for this path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathCall {
    /// The Ingress host for a check from this computer; `None` when there is none to call.
    pub host: Option<String>,
    /// The Service name and port (a number or a port name) for a check through the API server
    /// proxy; `None` when the Service was not found or has no pods (an `ExternalName`).
    pub proxy: Option<(String, String)>,
}

/// A Path read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathReport {
    /// The Service or Ingress the tab is on.
    pub subject: ObjectRef,
    /// The sources offered (Service panes only; an Ingress starts at its rule).
    pub sources: Vec<PathSource>,
    /// The source the hops were worked out for.
    pub source: Option<PathSource>,
    /// The hops, in order.
    pub hops: Vec<PathHop>,
    /// Reads that failed in part, one line each (a refused kind is also an Unknown hop).
    pub partial: Vec<String>,
    /// What a live check may call.
    pub call: PathCall,
    /// When the objects were read.
    pub read_at: SystemTime,
}

impl PathReport {
    /// The verdict: the first Broken hop, else the first Unknown, else the first Degraded, else
    /// every hop passes. One function, so the line and the list cannot disagree.
    #[must_use]
    pub fn verdict(&self) -> PathVerdict {
        let find = |want: HopState| self.hops.iter().position(|h| h.state == want);
        if let Some(i) = find(HopState::Broken) {
            PathVerdict::BrokenAt(i)
        } else if let Some(i) = find(HopState::Unknown) {
            PathVerdict::UnknownAt(i)
        } else if let Some(i) = find(HopState::Degraded) {
            PathVerdict::DegradedAt(i)
        } else {
            PathVerdict::Reaches
        }
    }
}

/// Where a live check runs from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveVia {
    /// This computer's own network (an Ingress host only).
    ThisComputer,
    /// The API server's service proxy, from inside the cluster.
    ApiProxy,
}

/// The check a live row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveCheck {
    /// Name lookup.
    Dns,
    /// A TCP connection.
    Tcp,
    /// The TLS handshake.
    Tls,
    /// An HTTP GET.
    Http,
}

impl LiveCheck {
    /// The row's name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dns => "DNS",
            Self::Tcp => "TCP",
            Self::Tls => "TLS",
            Self::Http => "HTTP",
        }
    }
}

/// How a live row came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveState {
    /// It worked.
    Passed,
    /// It failed.
    Failed,
    /// It was not run (an earlier check failed).
    NotRun,
    /// It ran, but the answer does not say whether it passed (a timeout that could be either TLS
    /// or HTTP).
    Unknown,
}

impl LiveState {
    /// The chip's words.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "Passed",
            Self::Failed => "Failed",
            Self::NotRun => "Not run",
            Self::Unknown => "Unknown",
        }
    }
}

/// One row of a live check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRow {
    /// Which check.
    pub check: LiveCheck,
    /// How it came out.
    pub state: LiveState,
    /// What was seen, one line.
    pub detail: String,
    /// How long it took, when it ran.
    pub took_millis: Option<u64>,
}

/// Why a live check could not run at all (one compact line, details in the side pane).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveRefusal {
    /// The Offline switch is on: nothing is sent from this computer.
    Offline,
    /// The API server answered 403 for `services/proxy`: the account may not use it.
    ProxyForbidden {
        /// The API server's message, as it said it.
        detail: String,
    },
    /// The proxy was refused by something that is not the API server (an auth proxy in front of the
    /// Service, or the Service's own answer): 401 or 403 from behind the proxy is a result, not a
    /// refusal, so this is only for an answer the API server relays as such.
    ProxyUnavailable {
        /// What failed.
        detail: String,
    },
    /// The object has nothing to call (an Ingress without a host, an `ExternalName` Service, a
    /// Service with no port).
    NothingToCall {
        /// Why.
        reason: String,
    },
}

/// A live check's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveOutcome {
    /// The check ran; the rows say how it came out.
    Ran {
        /// The rows, in order.
        rows: Vec<LiveRow>,
    },
    /// It did not run.
    Refused(LiveRefusal),
}

/// A live check, with where and when it ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveReport {
    /// Where it ran from.
    pub via: LiveVia,
    /// When it ran.
    pub at: SystemTime,
    /// What came back.
    pub outcome: LiveOutcome,
}
