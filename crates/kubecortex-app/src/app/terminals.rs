//! The terminals' side of the running app: opening sessions (pod exec, local, node shell),
//! closing them, and reading which node-shell pods an earlier session left behind.
//!
//! The dock owns the tabs and draws them; this module owns what needs the engine, the open
//! context and the confirmation: the container chooser, the node-shell dialog's end and the
//! leftover-pod list.

use super::Running;
use crate::confirm::NodeShellEnd;
use crate::dock::{DockEvent, Picked, Picker};
use crate::screens::TerminalRequest;
use crate::shell::Screen;
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{
    Action as CoreAction, ContextId, NodeShellPod, ObjectRef, QueryResult, ResourceKind,
    TerminalKind,
};

/// The node-shell pods an earlier session left in a context, and what the screen last saw.
#[derive(Default)]
pub(super) struct Leftover {
    context: Option<ContextId>,
    ticket: Option<Ticket<QueryResult<Vec<NodeShellPod>>>>,
    result: Option<QueryResult<Vec<NodeShellPod>>>,
    was_on_terminals: bool,
    was_confirming: bool,
    notes_seen: usize,
}

impl Leftover {
    /// Reads the list again for `context`.
    fn refresh(&mut self, api: &Api, context: &ContextId) {
        if self.context.as_ref() != Some(context) {
            self.result = None;
        }
        self.context = Some(context.clone());
        self.ticket = Some(api.leftover_node_shells(context));
    }

    /// Takes the answer when it has arrived.
    fn poll(&mut self) {
        let Some(ticket) = &mut self.ticket else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => {}
            TicketPoll::Ready(result) => {
                self.ticket = None;
                self.result = Some(result);
            }
            TicketPoll::Lost => self.ticket = None,
        }
    }

    /// The latest answer, when it is for `current`.
    pub(super) fn view(
        &self,
        current: Option<&ContextId>,
    ) -> Option<&QueryResult<Vec<NodeShellPod>>> {
        if self.context.as_ref() == current {
            self.result.as_ref()
        } else {
            None
        }
    }

    /// The context changed: what was read for the old one is not shown for the new one.
    pub(super) fn forget(&mut self) {
        self.context = None;
        self.ticket = None;
        self.result = None;
    }
}

impl Running {
    /// Whether the container chooser is on screen (a modal).
    pub(super) fn overlay_modal(&self) -> bool {
        self.picker_visible() || self.handoff_open()
    }

    /// Whether the container chooser is on screen (a modal).
    pub(super) fn picker_visible(&self) -> bool {
        self.w5.picker.as_ref().is_some_and(Picker::is_visible)
    }

    /// `S` or the Shell button: opens a shell in `target`, asking which container when the pod
    /// has several. Only a pod of the open context.
    pub(super) fn open_pod_shell(&mut self, target: ObjectRef) {
        if self.current.as_ref() == Some(&target.context) && self.w5.picker.is_none() {
            self.w5.picker = Some(Picker::open(&self.api, target));
        }
    }

    /// The pod `S` acts on: the open detail's pod, else the selected row.
    pub(super) fn shell_subject(&self) -> Option<ObjectRef> {
        let context = self.current.as_ref()?;
        if let Some(detail) = &self.detail {
            return Some(detail.target().clone());
        }
        self.screens.selected_object(Screen::Pods, context)
    }

    /// Carries out a terminal request. `true` when the frame must be drawn again.
    pub(super) fn terminal_request(&mut self, request: TerminalRequest) -> bool {
        match request {
            TerminalRequest::Close(id) => self.w5.dock.ask_close(&[id]),
            TerminalRequest::DeleteLeftover(pod) => {
                self.confirm.request(&self.api, CoreAction::DeletePod, pod);
            }
            TerminalRequest::NodeShell(node) => self.open_node_shell(node),
        }
        true
    }

    /// Opens the node-shell confirmation for `node` of the open context.
    fn open_node_shell(&mut self, node: ObjectRef) {
        if self.current.as_ref() == Some(&node.context) && node.kind == ResourceKind::Node {
            self.confirm
                .request_node_shell(&self.api, node, self.w5.dock.size());
        }
    }

    /// Once a frame, before the screens are drawn: what the dock asked for, what the dialogs
    /// ended with, and the leftover list.
    pub(super) fn terminal_step(&mut self) {
        let now = self.clock.now();
        if let Some(context) = self.current.clone() {
            let node = self
                .screens
                .selected_object(Screen::Nodes, &context)
                .map(|node| node.name);
            self.w5.dock.set_node(node);
            for event in self.w5.dock.take_events() {
                match event {
                    DockEvent::NewLocal => {
                        let kind = TerminalKind::Local {
                            context: context.clone(),
                        };
                        self.w5.open_terminal(&self.api, &kind, now);
                    }
                    DockEvent::OpenLogs {
                        namespace: Some(namespace),
                        name,
                    } => self.open_logs_of(&namespace, &name),
                    // An AI tab offers Run again, never Reconnect: a plain local terminal would
                    // have the user's whole kubeconfig, not the scoped one.
                    DockEvent::OpenLogs {
                        namespace: None, ..
                    }
                    | DockEvent::Reconnect(TerminalKind::AiCli { .. }) => {}
                    DockEvent::NewNodeShell(name) => self.open_node_shell(ObjectRef {
                        context: context.clone(),
                        namespace: None,
                        kind: ResourceKind::Node,
                        name,
                    }),
                    // A node shell opens again only through its gated dialog (rule A4).
                    DockEvent::Reconnect(TerminalKind::NodeShell { node }) => {
                        self.open_node_shell(node);
                    }
                    DockEvent::Reconnect(
                        kind @ (TerminalKind::Local { .. } | TerminalKind::PodExec { .. }),
                    ) => self.w5.open_terminal(&self.api, &kind, now),
                    DockEvent::RunAgain(id) => self.rerun_ai(id, now),
                    DockEvent::EditCliTools => self.open_cli_settings(),
                }
            }
        }
        match self.confirm.take_node_shell_end() {
            Some(NodeShellEnd::Opened(session)) => {
                self.w5.dock.add(session, now);
            }
            Some(NodeShellEnd::Dismissed) | None => {}
        }
        self.poll_picker(now);
        self.leftover_step();
    }

    /// Moves the container chooser along and opens the shell it ended with.
    fn poll_picker(&mut self, now: std::time::SystemTime) {
        let Some(chooser) = self.w5.picker.as_mut() else {
            return;
        };
        let Some(picked) = chooser.poll() else {
            return;
        };
        self.w5.picker = None;
        self.open_picked(picked, now);
    }

    /// Opens a shell (the engine picks which) in the container that was picked.
    pub(super) fn open_picked(&mut self, picked: Picked, now: std::time::SystemTime) {
        if let Picked::Container(target, container) = picked {
            let kind = TerminalKind::PodExec {
                target,
                container,
                command: Vec::new(),
            };
            self.w5.open_terminal(&self.api, &kind, now);
        }
    }

    /// Reads the leftover list again when the Terminals screen is entered, when a confirmation
    /// closed on it (a delete may have happened), and when a closed node shell's pod could not be
    /// deleted.
    fn leftover_step(&mut self) {
        let on = self.shell.current().screen() == Screen::Terminals;
        let confirming = self.confirm.is_open();
        let failed_notes = self.w5.dock.notes().iter().filter(|n| n.failed).count();
        let l = &mut self.w5.leftover;
        let entered = on && !l.was_on_terminals;
        let closed = on && l.was_confirming && !confirming;
        let failed = failed_notes > l.notes_seen;
        l.was_on_terminals = on;
        l.was_confirming = confirming;
        l.notes_seen = failed_notes;
        if let Some(context) = self.current.clone()
            && (entered || closed || failed)
        {
            l.refresh(&self.api, &context);
        }
        l.poll();
    }
}
