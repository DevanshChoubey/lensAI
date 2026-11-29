//! What the Wave 5 screens keep: the Edit YAML screen's object, the terminal dock and the
//! terminal sessions.
//!
//! Terminal sessions and port forwards are handles that outlive a screen and a context switch
//! (a session is bound to its context, not to the one on show), so they are not part of
//! [`super::wave4`], which `open_context` resets. Forwards live in the `Api`; the app only
//! reads them. The Edit YAML target is the one thing that is dropped when the context
//! changes: it names an object of the context that was open (rule A5).
//!
//! Step 0 gives the screens placeholder bodies; the real screens read these same handles.

use super::Running;
use crate::screens::yaml::Editor;
use crate::shell::{NavItem, Screen};
use lens_api::{Api, TerminalSession};
use lens_core::{ObjectRef, TermSize, TerminalKind};

/// Everything the Wave 5 screens read, and the handles behind it.
#[derive(Default)]
pub(super) struct Wave5 {
    /// The open Edit YAML screen, with the text being edited; `None` when it is closed.
    pub(super) edit: Option<Editor>,
    /// Whether the terminal dock is shown.
    pub(super) dock_open: bool,
    /// The open terminal sessions, in the order they were opened.
    pub(super) terminals: Vec<TerminalSession>,
}

impl Wave5 {
    /// Draws the dock above the hint bar when it is shown.
    pub(super) fn show_dock(&self, ui: &mut egui::Ui) {
        if self.dock_open {
            let theme = super::current_theme(ui);
            crate::dock::show(ui, &theme, &self.terminals);
        }
    }

    /// Opens a terminal session for `kind` and keeps it. The session is `Connecting` until the
    /// first byte (rule D1); nothing waits for it.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "task W opens sessions from the Shell key and the new-terminal menu"
        )
    )]
    pub(super) fn open_terminal(&mut self, api: &Api, kind: &TerminalKind, size: TermSize) {
        self.terminals.push(api.open_terminal(kind, size));
    }

    /// The context changed: an edit of the old context's object is closed. Sessions and forwards
    /// stay: they belong to the context they were opened for.
    pub(super) fn context_changed(&mut self) {
        self.edit = None;
    }
}

impl Running {
    /// Opens Edit YAML for `target` of the open context and starts reading its YAML. Nothing
    /// else is sent to the cluster.
    pub(super) fn open_editor(&mut self, target: ObjectRef) {
        if self.current.as_ref() == Some(&target.context) {
            // How an earlier editor's confirmation ended is not this one's to read.
            self.confirm.take_apply_end();
            self.w5.edit = Some(Editor::open(&self.api, target));
        }
    }

    /// Esc on the Edit YAML screen: closes it, but edited text asks for a second press first.
    pub(super) fn close_editor(&mut self) {
        if self.w5.edit.as_mut().is_none_or(Editor::may_close) {
            self.w5.edit = None;
        }
    }

    /// Hands the plan of an Apply press to the shared confirmation (nothing is sent until the
    /// user confirms there). The plan comes back when another dialog is open.
    pub(super) fn editor_requests(&mut self) {
        let Some(editor) = self.w5.edit.as_mut() else {
            return;
        };
        if let Some(plan) = editor.take_apply_request()
            && let Some(plan) = self.confirm.request_apply(plan)
        {
            editor.apply_refused(plan);
        }
    }

    /// Tells the editor how its confirmation ended. `true` when it did, so the frame is drawn
    /// again with the answer.
    pub(super) fn editor_ends(&mut self) -> bool {
        let Some(end) = self.confirm.take_apply_end() else {
            return false;
        };
        if let Some(editor) = self.w5.edit.as_mut() {
            editor.apply_ended(end);
        }
        true
    }

    /// The object `Y` and the palette's "Edit YAML" act on: the open pod detail's pod, else the
    /// selected row of the list on show. `None` on screens whose rows are not editable (Secrets,
    /// rule D7) and when nothing is selected.
    pub(super) fn edit_subject(&self) -> Option<ObjectRef> {
        let context = self.current.as_ref()?;
        if let Some(detail) = &self.detail {
            return Some(detail.target().clone());
        }
        self.screens
            .selected_object(self.shell.current().screen(), context)
    }

    /// `Y`: opens Edit YAML for the selected object, if there is one.
    pub(super) fn edit_selected(&mut self) {
        if let Some(target) = self.edit_subject() {
            self.open_editor(target);
        }
    }

    /// `Ctrl+J`: shows or hides the terminal dock.
    pub(super) fn toggle_dock(&mut self) {
        self.w5.dock_open = !self.w5.dock_open;
    }

    /// Whether a list whose rows `Y` edits is on show, and nothing else owns the keys.
    pub(super) fn editable_list_shown(&self) -> bool {
        if self.w5.edit.is_some() {
            return false;
        }
        match self.shell.current().screen() {
            Screen::Pods => self.detail.is_none(),
            Screen::Deployments | Screen::Nodes | Screen::Kind(_) => true,
            Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::Secrets
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::NotBuilt => false,
        }
    }

    /// Opens `item` and closes Edit YAML: a screen change leaves the editor.
    pub(super) fn leave_editor_for(&mut self, item: NavItem) {
        self.w5.edit = None;
        self.shell.go(item);
    }
}

/// Edits the open editor's text from outside, for the screenshots and the tests.
#[cfg(any(test, feature = "demo"))]
impl super::App {
    /// Replaces the open Edit YAML text with what `change` makes of it, as if it had been typed.
    /// `false` when no editor is open or its object has not been read yet.
    pub fn edit_text_with(&mut self, change: impl FnOnce(&str) -> String) -> bool {
        match &mut self.mode {
            super::Mode::Running(running) => running
                .w5
                .edit
                .as_mut()
                .is_some_and(|editor| editor.replace_text(change)),
            super::Mode::Unavailable(_) => false,
        }
    }
}

/// The mock's `FORWARDS` rows, for the `--demo` run and tests: three forwards of `staging-eu`, the
/// last one reconnecting.
#[cfg(any(test, feature = "demo"))]
impl super::App {
    /// Adds the mock's three port forwards to the engine, as the fixture would report them: two
    /// active ones and `svc/metrics-relay` reconnecting after its pod restarted. Nothing listens
    /// on the ports. Demo and tests only.
    #[must_use]
    pub fn with_demo_forwards(self) -> Self {
        use lens_core::{ContextId, ForwardRequest, ForwardState, ResourceKind};
        use std::net::SocketAddr;
        use std::time::Duration;
        if let super::Mode::Running(running) = &self.mode {
            let context = ContextId("staging-eu".to_owned());
            let target = |kind, namespace: &str, name: &str| ObjectRef {
                context: context.clone(),
                namespace: Some(namespace.to_owned()),
                kind,
                name: name.to_owned(),
            };
            let active = |port: u16, pod: &str| ForwardState::Active {
                local: SocketAddr::from(([127, 0, 0, 1], port)),
                pod: pod.to_owned(),
            };
            let rows = [
                (
                    target(ResourceKind::Service, "checkout", "checkout-api"),
                    80,
                    8080,
                    active(8080, "checkout-api-7d9f8c6b5-2xkqp"),
                    Duration::from_mins(12),
                ),
                (
                    target(ResourceKind::Pod, "payments", "fraud-score-0"),
                    9100,
                    9100,
                    active(9100, "fraud-score-0"),
                    Duration::from_mins(4),
                ),
                (
                    target(ResourceKind::Service, "monitoring", "metrics-relay"),
                    9090,
                    9090,
                    ForwardState::Reconnecting {
                        reason: "pod restarted".to_owned(),
                    },
                    Duration::from_hours(1),
                ),
            ];
            for (target, remote_port, local, state, age) in rows {
                let request = ForwardRequest {
                    target,
                    remote_port,
                    local_port: Some(local),
                };
                running.api.add_scripted_forward(request, state, age);
            }
        }
        self
    }
}
