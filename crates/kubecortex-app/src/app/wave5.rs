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

// The SRE agent's wiring is stepped from `begin_frame` below; it lives in `app/sre.rs`, declared
// here because `app.rs` is at the file size limit.
#[path = "sre.rs"]
mod sre;

use super::Running;
use super::terminals::Leftover;
use crate::dock::{CleanupNote, Dock, Picker, SessionRow};
use crate::screens::yaml::Editor;
use crate::shell::{NavItem, Screen};
use egui::Ui;
use kubecortex_api::Api;
use kubecortex_core::{ObjectRef, TerminalKind};
use std::time::SystemTime;

/// Everything the Wave 5 screens read, and the handles behind it.
#[derive(Default)]
pub(super) struct Wave5 {
    /// The open Edit YAML screen, with the text being edited; `None` when it is closed.
    pub(super) edit: Option<Editor>,
    /// The terminal dock and its sessions.
    pub(super) dock: Dock,
    /// The container chooser of a shell being opened in a pod, when it is open.
    pub(super) picker: Option<Picker>,
    /// The node-shell pods an earlier session left in the open context.
    pub(super) leftover: Leftover,
    /// The SRE agent issue pane's run and notes (kept across context switches: the agent is
    /// cross-context).
    pub(super) sre: sre::issue::SreJobs,
    /// Settings > SRE agent's Test run and notes.
    pub(super) sre_settings: sre::settings::SreSettingsJobs,
}

impl Wave5 {
    /// Opens a terminal session for `kind` and keeps it as a dock tab. The session is
    /// `Connecting` until the first byte (rule D1); nothing waits for it.
    pub(super) fn open_terminal(&mut self, api: &Api, kind: &TerminalKind, now: SystemTime) {
        let session = api.open_terminal(kind, self.dock.size());
        self.dock.add(session, now);
    }

    /// The context changed: an edit of the old context's object is closed. Sessions and forwards
    /// stay: they belong to the context they were opened for.
    pub(super) fn context_changed(&mut self) {
        self.edit = None;
        self.picker = None;
        self.leftover.forget();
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

    /// Ctrl+Enter on the Edit YAML screen: the server dry run of the text as it stands.
    pub(super) fn editor_dry_run(&mut self) {
        if let Some(editor) = &mut self.w5.edit {
            editor.dry_run(&self.api);
        }
    }

    /// Ctrl+Shift+Enter on the Edit YAML screen: asks to apply (the confirmation follows).
    pub(super) fn editor_request_apply(&mut self) {
        if let Some(editor) = &mut self.w5.edit {
            editor.request_apply();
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
    /// The start of a frame: what polls, then the keys. Returns the dock's session rows and notes
    /// for the screens.
    pub(super) fn begin_frame(
        &mut self,
        ui: &Ui,
        now: SystemTime,
    ) -> (Vec<SessionRow>, Vec<CleanupNote>) {
        self.w7_step(ui, now);
        self.poll_contexts();
        self.sync_wave4(ui.ctx());
        self.sync_wave6(ui.ctx());
        self.sync_wave11(ui.ctx());
        self.helm_step(ui);
        self.ops_step();
        self.w24_step(ui.ctx(), now);
        self.ai_step(ui.ctx());
        self.ux_step(ui.ctx());
        self.observe_reveals(now);
        self.remember_current_status();
        self.refresh_problems();
        self.w5.dock.pump();
        self.shell.set_dock_open(self.w5.dock.is_open());
        self.terminal_step();
        self.bulk_delete_step();
        self.keys(ui);
        self.follow_tab();
        self.sre_step(ui.ctx());
        (self.w5.dock.rows(), self.w5.dock.notes().to_vec())
    }

    pub(super) fn toggle_dock(&mut self) {
        self.w5.dock.toggle();
    }

    /// Whether a list whose rows `Y` edits is on show, and nothing else owns the keys.
    pub(super) fn editable_list_shown(&self) -> bool {
        if self.w5.edit.is_some() || self.w24.has_page() {
            return false;
        }
        match self.shell.current().screen() {
            // Beside the list the pane leaves Y to the list (it edits the open pod); an expanded
            // detail is a page, where Y shows the YAML tab.
            Screen::Pods => self.detail.is_none() || !self.screens.pods_expanded(),
            Screen::Deployments | Screen::Nodes | Screen::Kind(_) => true,
            Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::Secrets
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Timeline
            | Screen::Compare
            | Screen::Ops(_)
            | Screen::Toolbox
            | Screen::AppLog
            | Screen::SreAgent
            | Screen::UpgradeCheck
            | Screen::BestPractice
            | Screen::Vulnerabilities
            | Screen::Cost
            | Screen::Permissions => false,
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

/// Runs the local terminal's program from outside, for the screenshots and the tests.
#[cfg(any(test, feature = "demo"))]
impl super::App {
    /// Makes local terminals run `config`'s program (a scripted one) instead of the user's own
    /// `$SHELL`, so a screenshot or a test never starts the real shell. Demo and tests only.
    #[must_use]
    pub fn with_local_terminal(self, config: kubecortex_api::LocalTerminalConfig) -> Self {
        if let super::Mode::Running(running) = &self.mode {
            running.api.set_local_terminal(config);
        }
        self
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
        use kubecortex_core::{ContextId, ForwardRequest, ForwardState, ResourceKind};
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
