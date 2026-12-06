//! Terminal sessions' types (rules A1, A2, D3, D5): what a session is for, how big it is and
//! where it is in its life. The bytes and the session itself are in `kubecortex-api`; the parser that
//! turns bytes into cells is [`crate::TermGrid`].

use crate::{ContextId, ObjectRef, QueryError, Tone};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// What a terminal tab is attached to. Closed (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalKind {
    /// The user's own shell on this machine, with `KUBECONFIG` and the current context set so
    /// `kubectl` targets `context`.
    Local {
        /// The context the tab is bound to.
        context: ContextId,
    },
    /// A shell or command in a running pod's container.
    PodExec {
        /// The pod.
        target: ObjectRef,
        /// The container.
        container: String,
        /// The command to run, for example `["env"]`. Empty means "a shell": the engine tries a
        /// closed, ordered list of shells and says which it tried when none exists.
        command: Vec<String>,
    },
    /// A root shell on a node, in a privileged debug pod. Opened only through
    /// `Api::prepare_node_shell` and `Api::open_node_shell`, which are gated (rule A4).
    NodeShell {
        /// The node.
        node: ObjectRef,
    },
    /// The user's own AI command-line tool (decision P7), run as the user with a kubeconfig
    /// that holds only `context`. Opened only through `Api::open_ai_cli`.
    AiCli {
        /// The one context the tool's kubeconfig holds.
        context: ContextId,
        /// The tool's name, as the user set it up.
        tool: String,
    },
}

impl TerminalKind {
    /// The context the tab is bound to and coloured with.
    pub fn context(&self) -> &ContextId {
        match self {
            Self::Local { context } | Self::AiCli { context, .. } => context,
            Self::PodExec { target, .. } => &target.context,
            Self::NodeShell { node } => &node.context,
        }
    }

    /// The tab's title: `kubectl: staging-eu`, `sh: checkout-api-7d9f8c6b5-2xkqp`,
    /// `node shell: ip-10-4-3-08`, `AI: my-ai-cli (staging-eu)`.
    pub fn title(&self) -> String {
        match self {
            Self::Local { context } => format!("kubectl: {context}"),
            Self::PodExec {
                target, command, ..
            } => {
                let program = command.first().map_or("sh", |c| {
                    c.rsplit('/')
                        .next()
                        .filter(|name| !name.is_empty())
                        .unwrap_or("exec")
                });
                format!("{program}: {}", target.name)
            }
            Self::NodeShell { node } => format!("node shell: {}", node.name),
            Self::AiCli { context, tool } => format!("AI: {tool} ({context})"),
        }
    }

    /// The Kind column of the Terminals screen.
    pub fn description(&self) -> String {
        match self {
            Self::Local { .. } => "Local terminal, KUBECONFIG and context set".to_owned(),
            Self::PodExec { container, .. } => format!("Pod exec, container {container}"),
            Self::NodeShell { .. } => "Privileged debug pod, deleted on close".to_owned(),
            Self::AiCli { .. } => {
                "Your AI CLI, kubeconfig for one context, deleted on close".to_owned()
            }
        }
    }
}

/// A node-shell debug pod found in a cluster, for the leftover offer: one that an earlier session
/// of this app created and did not delete (the app crashed, or the connection died).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeShellPod {
    /// The context it was found in.
    pub context: ContextId,
    /// Its namespace (`kube-system`).
    pub namespace: String,
    /// Its name, `lens-node-shell-<node>`.
    pub name: String,
    /// The node it is pinned to (from its `kubecortex/node-shell` label).
    pub node: String,
    /// When it was created; `None` when the server did not say.
    pub created: Option<SystemTime>,
}

impl NodeShellPod {
    /// The pod as an object, for `Api::prepare(Action::DeletePod, ..)`: deleting a leftover goes
    /// through the normal gated delete (rule A4).
    pub fn object(&self) -> ObjectRef {
        ObjectRef {
            context: self.context.clone(),
            namespace: Some(self.namespace.clone()),
            kind: crate::ResourceKind::Pod,
            name: self.name.clone(),
        }
    }
}

/// The size of a terminal in character cells. Never zero in either direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermSize {
    /// Columns, at least 1.
    pub cols: u16,
    /// Rows, at least 1.
    pub rows: u16,
}

impl TermSize {
    /// A size, with zero raised to 1 (a zero-sized pty is refused by the kernel).
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: cols.max(1),
            rows: rows.max(1),
        }
    }
}

impl Default for TermSize {
    /// 80 by 24, the size every shell assumes.
    fn default() -> Self {
        Self { cols: 80, rows: 24 }
    }
}

/// Where a terminal session is in its life (rule A2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TermState {
    /// Asked for; nothing received yet.
    Connecting,
    /// Connected; bytes flow both ways.
    Open,
    /// It ended, and says when and why. The text received before stays until the tab closes.
    Ended {
        /// When, by the injected clock.
        at: SystemTime,
        /// Why, concretely: "the pod was deleted", "the shell exited with code 0" or
        /// "connection lost".
        reason: String,
    },
    /// It could not start or broke; nothing more will arrive.
    Failed(QueryError),
    /// The container has none of the shells the engine tries. Nothing was run in it.
    NoShell(NoShell),
}

/// A pod exec that found no shell in the container: which container, which shells were tried, in
/// order, and the command the user can run themselves to get a debug container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoShell {
    /// The pod.
    pub target: ObjectRef,
    /// The container.
    pub container: String,
    /// The shells tried, in the order tried, for example `/bin/sh`.
    pub tried: Vec<String>,
    /// A `kubectl debug` command for this pod and container, for the user to copy. Running it
    /// adds a debug container to the pod, which changes it; the app never runs it (rule A4).
    pub debug_command: String,
}

impl TermState {
    /// The colour of the tab's state dot (rule C5).
    pub fn tone(&self) -> Tone {
        match self {
            Self::Connecting | Self::NoShell(_) => Tone::Warn,
            Self::Open => Tone::Ok,
            Self::Ended { .. } => Tone::Idle,
            Self::Failed(_) => Tone::Bad,
        }
    }

    /// A word for the state: "Connecting", "Open", "Ended", "Failed" or "No shell".
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connecting => "Connecting",
            Self::Open => "Open",
            Self::Ended { .. } => "Ended",
            Self::Failed(_) => "Failed",
            Self::NoShell(_) => "No shell",
        }
    }

    /// Whether bytes can still arrive or be sent.
    pub fn is_live(&self) -> bool {
        match self {
            Self::Connecting | Self::Open => true,
            Self::Ended { .. } | Self::Failed(_) | Self::NoShell(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pod() -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: Some("checkout".into()),
            kind: crate::ResourceKind::Pod,
            name: "checkout-api-7d9f8c6b5-2xkqp".into(),
        }
    }

    #[test]
    fn tab_titles_follow_the_mock() {
        // provenance: observed in design/mock/index.html SCREENS.terminals: "kubectl:
        // staging-eu", "sh: checkout-api-7d9f8c6b5-2xkqp", "node shell: ip-10-4-3-08".
        let local = TerminalKind::Local {
            context: ContextId("staging-eu".into()),
        };
        assert_eq!(local.title(), "kubectl: staging-eu");
        let exec = TerminalKind::PodExec {
            target: pod(),
            container: "api".into(),
            command: vec!["/bin/sh".into()],
        };
        assert_eq!(exec.title(), "sh: checkout-api-7d9f8c6b5-2xkqp");
        // derived: an empty command means "a shell", and the tab says `sh` like the mock.
        let shell = TerminalKind::PodExec {
            target: pod(),
            container: "api".into(),
            command: vec![],
        };
        assert_eq!(shell.title(), "sh: checkout-api-7d9f8c6b5-2xkqp");
        assert_eq!(exec.description(), "Pod exec, container api");
        let mut node = pod();
        node.kind = crate::ResourceKind::Node;
        node.namespace = None;
        node.name = "ip-10-4-3-08".into();
        let shell = TerminalKind::NodeShell { node };
        assert_eq!(shell.title(), "node shell: ip-10-4-3-08");
        assert_eq!(shell.context(), &ContextId("staging-eu".into()));
    }

    #[test]
    fn an_ai_cli_tab_is_titled_as_the_mock_titles_it() {
        // provenance: observed in design/mock/index.html (AI tools, `aiTabLabel`):
        // "AI: my-ai-cli (staging-eu)", state cli-18-tab-running.
        let ai = TerminalKind::AiCli {
            context: ContextId("staging-eu".into()),
            tool: "my-ai-cli".into(),
        };
        assert_eq!(ai.title(), "AI: my-ai-cli (staging-eu)");
        assert_eq!(ai.context(), &ContextId("staging-eu".into()));
    }

    #[test]
    fn a_size_is_never_zero() {
        // provenance: derived: a pty of 0 columns or rows is refused by the kernel (TIOCSWINSZ
        // accepts it but programs divide by it), so the type raises 0 to 1.
        assert_eq!(TermSize::new(0, 0), TermSize { cols: 1, rows: 1 });
        assert_eq!(TermSize::default(), TermSize { cols: 80, rows: 24 });
    }

    #[test]
    fn only_connecting_and_open_are_live() {
        // provenance: derived from rule A2: an ended or failed session never looks live.
        let at = std::time::UNIX_EPOCH;
        assert!(TermState::Connecting.is_live());
        assert!(TermState::Open.is_live());
        let ended = TermState::Ended {
            at,
            reason: "the pod was deleted".into(),
        };
        assert!(!ended.is_live());
        let none = TermState::NoShell(NoShell {
            target: ObjectRef {
                context: ContextId("c".into()),
                namespace: Some("n".into()),
                kind: crate::ResourceKind::Pod,
                name: "p".into(),
            },
            container: "app".into(),
            tried: vec!["/bin/sh".into()],
            debug_command: String::new(),
        });
        assert!(!none.is_live());
        assert_eq!((none.tone(), none.label()), (Tone::Warn, "No shell"));
        assert_eq!(ended.tone(), Tone::Idle);
        assert_eq!(ended.label(), "Ended");
    }
}
