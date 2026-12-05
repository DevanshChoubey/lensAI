//! The New forward form's fields and their checks (`FORMS.forward` in `design/mock/index.html`).
//!
//! The screen cannot know a service's ports or whether a local port is free (rule C5: that is
//! the cluster's and the machine's to say), so the remote port is typed, and a busy local port
//! surfaces as a Failed row. What it can check is the text: a number in range, a name in
//! Kubernetes' naming rule, and a local port another open forward already holds.

use kubecortex_core::{ContextId, ForwardRequest, ForwardSummary, ObjectRef, ResourceKind};

/// The most digits a port field takes: 65535 has five.
const MAX_DIGITS: usize = 5;

/// What can be forwarded to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetKind {
    /// A service: the engine picks a ready pod behind it.
    Service,
    /// One pod.
    Pod,
}

impl TargetKind {
    /// The word on the toggle and the prefix the list uses.
    pub(super) fn word(self) -> &'static str {
        match self {
            Self::Service => "Service",
            Self::Pod => "Pod",
        }
    }

    fn resource(self) -> ResourceKind {
        match self {
            Self::Service => ResourceKind::Service,
            Self::Pod => ResourceKind::Pod,
        }
    }
}

/// The dialog's fields, bound to the context that was open when it was opened (rule A5).
#[derive(Debug, Clone)]
pub(super) struct Form {
    /// The context the target lives in.
    pub(super) context: ContextId,
    pub(super) kind: TargetKind,
    pub(super) namespace: String,
    pub(super) name: String,
    pub(super) remote: String,
    pub(super) local: String,
    /// Open the address once the forward is active.
    pub(super) open_in_browser: bool,
    /// Start was pressed once: problems are shown from now on.
    pub(super) attempted: bool,
    /// The engine refused the request; its message, kept until a field changes.
    pub(super) refused: Option<String>,
    /// The first field has taken the keyboard.
    pub(super) focused: bool,
}

/// A local port another forward holds: the port and the target's label.
pub(super) type Taken = (u16, String);

impl Form {
    /// An empty form for `context`, with `namespace` filled in when the scope names one.
    pub(super) fn new(context: ContextId, namespace: Option<&str>) -> Self {
        Self {
            context,
            kind: TargetKind::Service,
            namespace: namespace.unwrap_or_default().to_owned(),
            name: String::new(),
            remote: String::new(),
            local: String::new(),
            open_in_browser: false,
            attempted: false,
            refused: None,
            focused: false,
        }
    }

    /// A form for `target`, with its kind, namespace and name filled in and the ports left to
    /// type. `None` for a kind that cannot be forwarded to (only services and pods can).
    pub(super) fn for_target(target: &ObjectRef) -> Option<Self> {
        // Compared, not matched: every other kind is the same answer, "not a target".
        let kind = if target.kind == ResourceKind::Service {
            TargetKind::Service
        } else if target.kind == ResourceKind::Pod {
            TargetKind::Pod
        } else {
            return None;
        };
        let mut form = Self::new(target.context.clone(), target.namespace.as_deref());
        form.kind = kind;
        form.name.clone_from(&target.name);
        Some(form)
    }

    /// Keeps digits only, at most [`MAX_DIGITS`] of them.
    pub(super) fn sanitize(&mut self) {
        for field in [&mut self.remote, &mut self.local] {
            field.retain(|c| c.is_ascii_digit());
            field.truncate(MAX_DIGITS);
        }
    }

    /// The problem with the namespace, in words.
    pub(super) fn namespace_problem(&self) -> Option<String> {
        name_problem(self.namespace.trim(), "namespace")
    }

    /// The problem with the name, in words.
    pub(super) fn name_problem(&self) -> Option<String> {
        let what = match self.kind {
            TargetKind::Service => "service",
            TargetKind::Pod => "pod",
        };
        name_problem(self.name.trim(), what)
    }

    /// The problem with the remote port, in words.
    pub(super) fn remote_problem(&self) -> Option<String> {
        match port(&self.remote) {
            Port::Empty => Some("Enter the port to forward to.".to_owned()),
            Port::Bad => Some("Ports go from 1 to 65535.".to_owned()),
            Port::Ok(_) => None,
        }
    }

    /// The problem with the local port, in words. Empty is fine: the system picks one.
    pub(super) fn local_problem(&self, taken: &[Taken]) -> Option<String> {
        match port(&self.local) {
            Port::Empty => None,
            Port::Bad => Some("Ports go from 1 to 65535, or leave it empty.".to_owned()),
            Port::Ok(number) => taken
                .iter()
                .find(|(held, _)| *held == number)
                .map(|(_, label)| format!("Port {number} is used by {label}.")),
        }
    }

    /// Whether any field has a problem.
    pub(super) fn has_problem(&self, taken: &[Taken]) -> bool {
        self.namespace_problem().is_some()
            || self.name_problem().is_some()
            || self.remote_problem().is_some()
            || self.local_problem(taken).is_some()
    }

    /// The request the fields describe, or `None` while a field has a problem.
    pub(super) fn request(&self, taken: &[Taken]) -> Option<ForwardRequest> {
        if self.has_problem(taken) {
            return None;
        }
        let Port::Ok(remote_port) = port(&self.remote) else {
            return None;
        };
        let local_port = match port(&self.local) {
            Port::Ok(number) => Some(number),
            Port::Empty | Port::Bad => None,
        };
        Some(ForwardRequest {
            target: ObjectRef {
                context: self.context.clone(),
                namespace: Some(self.namespace.trim().to_owned()),
                kind: self.kind.resource(),
                name: self.name.trim().to_owned(),
            },
            remote_port,
            local_port,
        })
    }
}

/// What a port field holds.
enum Port {
    Empty,
    Bad,
    Ok(u16),
}

fn port(text: &str) -> Port {
    if text.is_empty() {
        return Port::Empty;
    }
    match text.parse::<u16>() {
        Ok(0) | Err(_) => Port::Bad,
        Ok(number) => Port::Ok(number),
    }
}

/// Kubernetes names are lowercase letters, digits, `-` and `.`, starting and ending with a letter
/// or a digit (DNS-1123, kubernetes.io/docs/concepts/overview/working-with-objects/names).
fn name_problem(text: &str, what: &str) -> Option<String> {
    if text.is_empty() {
        return Some(format!("Enter the name of the {what}."));
    }
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let inside = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    if text.len() > 253
        || !text.chars().all(inside)
        || !edge(text.chars().next())
        || !edge(text.chars().next_back())
    {
        return Some(format!(
            "A {what} name uses lowercase letters, digits, - and ., and starts and ends with a letter or digit."
        ));
    }
    None
}

/// The ports another live forward holds on 127.0.0.1, with the label of the forward.
pub(super) fn taken_ports(forwards: &[ForwardSummary]) -> Vec<Taken> {
    let mut taken = Vec::new();
    for forward in forwards {
        if super::words::ended(&forward.state) {
            continue;
        }
        let port = forward
            .local()
            .map(|addr| addr.port())
            .or(forward.requested_local_port);
        if let Some(port) = port {
            taken.push((port, forward.target_label()));
        }
    }
    taken
}
