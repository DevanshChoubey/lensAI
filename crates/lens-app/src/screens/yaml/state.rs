//! What the Edit YAML screen remembers: the text being edited, the dry run it asked for and the
//! plan that came back (rules A4, A5, A9, D1, D7).
//!
//! The text is the user's, so nothing here prints it (rule D7). A plan is bound to the exact text
//! it was prepared for: any edit drops the plan and the pending dry run, so Apply is never
//! offered for text the server has not looked at (rule A5). The screen derives nothing about the
//! cluster; the checks, the changes and their tones are the plan's (rule C5).

use crate::confirm::ApplyEnd;
use lens_api::{Api, ApplyPlan, Ticket, TicketPoll};
use lens_core::{ApplyCheck, ApplyConflict, ObjectRef, QueryError, QueryResult};
use std::fmt::{self, Write as _};

/// Which half of the left pane is shown (the mock's Edit and Diff buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    /// The text, editable.
    Edit,
    /// The line diff of the object now against what the server would store.
    Diff,
}

/// Where reading the object is.
pub(super) enum Load {
    /// `Api::get_yaml` has not answered.
    Loading(Ticket<QueryResult<String>>),
    /// The object could not be read; nothing is editable. The words say why.
    Failed(String),
    /// The text is loaded.
    Ready,
}

/// Where the dry run is.
pub(super) enum Prepare {
    /// None asked for (or the text changed since).
    Idle,
    /// `Api::prepare_apply` is working on the text.
    Running(Ticket<Result<ApplyPlan, QueryError>>),
    /// It failed to reach the cluster; no plan exists.
    Failed(String),
}

/// A plan and the text it was prepared for.
struct Held {
    plan: ApplyPlan,
    text: String,
}

/// An apply conflict reported when the confirmed replace ran: the version the editor had opened
/// and what the cluster has now.
struct Moved {
    opened: String,
    conflict: ApplyConflict,
}

/// The open Edit YAML screen.
pub(crate) struct Editor {
    pub(super) target: ObjectRef,
    pub(super) load: Load,
    /// The text as the cluster had it when it was read: what Discard goes back to, and what a
    /// "has the user edited anything" check compares with.
    base: String,
    pub(super) text: String,
    pub(super) view: View,
    pub(super) prepare: Prepare,
    held: Option<Held>,
    /// The text of the plan the apply dialog has, to give the plan back if the dialog is closed.
    awaiting: Option<String>,
    /// The version that plan was bound to.
    awaiting_version: String,
    outbox: Option<ApplyPlan>,
    moved: Option<Moved>,
    /// A sentence for the top of the right pane about what just happened (applied, reloaded, a
    /// plan lost).
    pub(super) banner: Option<String>,
    /// The first Esc on edited text only warns; the second closes.
    pub(super) warned: bool,
    /// Read the object again at the next frame (after an apply).
    reload: bool,
}

impl fmt::Debug for Editor {
    /// The object and sizes, never the text (rule D7).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editor")
            .field("target", &self.target)
            .field("text_bytes", &self.text.len())
            .field("plan", &self.held.is_some())
            .finish_non_exhaustive()
    }
}

impl Editor {
    /// Opens the editor for `target` and starts reading its YAML. Nothing is sent to the
    /// cluster except the read.
    pub(crate) fn open(api: &Api, target: ObjectRef) -> Self {
        let load = Load::Loading(api.get_yaml(&target));
        Self::with(target, load)
    }

    fn with(target: ObjectRef, load: Load) -> Self {
        Self {
            target,
            load,
            base: String::new(),
            text: String::new(),
            view: View::Edit,
            prepare: Prepare::Idle,
            held: None,
            awaiting: None,
            awaiting_version: String::new(),
            outbox: None,
            moved: None,
            banner: None,
            warned: false,
            reload: false,
        }
    }

    /// Replaces the text with what `change` makes of it, as if it had been typed: the plan and
    /// the dry run are dropped. `false` while the object is still being read. The demo run and
    /// the screenshot example use it to open the editor on the mock's invalid text.
    #[cfg(any(test, feature = "demo"))]
    pub(crate) fn replace_text(&mut self, change: impl FnOnce(&str) -> String) -> bool {
        if !matches!(self.load, Load::Ready) {
            return false;
        }
        self.text = change(&self.text);
        self.edited();
        true
    }

    /// The object being edited.
    pub(crate) fn target(&self) -> &ObjectRef {
        &self.target
    }

    /// Whether the text differs from what was read.
    pub(crate) fn is_dirty(&self) -> bool {
        self.text != self.base
    }

    /// Esc: whether the editor may close now. Edited text asks for a second press first, so a
    /// slip of the key does not lose the edit.
    pub(crate) fn may_close(&mut self) -> bool {
        if self.is_dirty() && !self.warned {
            self.warned = true;
            return false;
        }
        true
    }

    /// Moves answered tickets on. Called each frame.
    pub(super) fn poll(&mut self, api: &Api) {
        if self.reload {
            self.reload = false;
            self.load = Load::Loading(api.get_yaml(&self.target));
        }
        if let Load::Loading(ticket) = &mut self.load {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(QueryResult::Value(snapshot)) => {
                    self.base.clone_from(&snapshot.value);
                    self.text = snapshot.value;
                    self.load = Load::Ready;
                }
                TicketPoll::Ready(QueryResult::Unsupported { reason }) => {
                    self.load = Load::Failed(format!("This object cannot be read: {reason}"));
                }
                TicketPoll::Ready(QueryResult::Error(error)) => {
                    self.load = Load::Failed(format!("{}: {}", error.kind, error.message));
                }
                TicketPoll::Lost => {
                    self.load = Load::Failed("the read stopped before it answered".to_owned());
                }
            }
        }
        self.poll_prepare();
    }

    fn poll_prepare(&mut self) {
        let Prepare::Running(ticket) = &mut self.prepare else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => {}
            TicketPoll::Ready(Ok(plan)) => {
                // The mock opens Diff for a passing, rejected or conflicting dry run and Edit,
                // with the error line marked, for text that is not valid.
                self.view = if plan.checks().iter().any(is_invalid) {
                    View::Edit
                } else {
                    View::Diff
                };
                self.held = Some(Held {
                    plan,
                    text: self.text.clone(),
                });
                self.prepare = Prepare::Idle;
            }
            TicketPoll::Ready(Err(error)) => {
                self.prepare = Prepare::Failed(format!("{}: {}", error.kind, error.message));
            }
            TicketPoll::Lost => {
                self.prepare = Prepare::Failed("the dry run stopped before it answered".to_owned());
            }
        }
    }

    /// The text was edited: whatever the server looked at is not what is on screen any more
    /// (rule A5). The plan, the pending dry run and a conflict about the old text are dropped.
    pub(super) fn edited(&mut self) {
        self.held = None;
        self.prepare = Prepare::Idle;
        self.moved = None;
        self.banner = None;
        self.warned = false;
    }

    /// Whether something is in flight or open that the text must not change under: a dry run, or
    /// a confirmation holding this text's plan.
    pub(super) fn is_waiting(&self) -> bool {
        matches!(self.prepare, Prepare::Running(_)) || self.awaiting.is_some()
    }

    /// Whether the apply confirmation holds the plan for the text on screen: the text is locked.
    pub(super) fn is_confirming(&self) -> bool {
        self.awaiting.is_some()
    }

    /// Whether a dry run may be asked for now.
    pub(super) fn can_dry_run(&self) -> bool {
        matches!(self.load, Load::Ready)
            && !matches!(self.prepare, Prepare::Running(_))
            && self.awaiting.is_none()
            && self.outbox.is_none()
    }

    /// Asks the server for a dry run of the text on screen.
    pub(super) fn dry_run(&mut self, api: &Api) {
        if !self.can_dry_run() {
            return;
        }
        self.held = None;
        self.moved = None;
        self.banner = None;
        self.prepare = Prepare::Running(api.prepare_apply(self.target.clone(), self.text.clone()));
    }

    /// The plan for the text on screen, if the dry run has answered.
    pub(super) fn plan(&self) -> Option<&ApplyPlan> {
        self.held
            .as_ref()
            .filter(|held| held.text == self.text)
            .map(|held| &held.plan)
    }

    /// The conflict to show, with the version the editor opened: the plan's (the object had
    /// already moved) or the one a confirmed apply ended with.
    pub(super) fn conflict(&self) -> Option<(&str, &ApplyConflict)> {
        if let Some(moved) = &self.moved {
            return Some((moved.opened.as_str(), &moved.conflict));
        }
        let plan = self.plan()?;
        plan.conflict().map(|c| (plan.opened_version(), c))
    }

    /// Whether Apply may be pressed: a plan for exactly this text that the gate would not refuse
    /// at once, and no confirmation already open.
    pub(super) fn can_apply(&self) -> bool {
        self.plan().is_some_and(|plan| plan.blocked().is_none())
            && self.awaiting.is_none()
            && self.outbox.is_none()
    }

    /// Apply: hands the plan to the app, which opens the confirmation. Nothing is sent yet.
    pub(super) fn request_apply(&mut self) {
        if !self.can_apply() {
            return;
        }
        if let Some(held) = self.held.take() {
            self.awaiting = Some(held.text);
            held.plan
                .opened_version()
                .clone_into(&mut self.awaiting_version);
            self.outbox = Some(held.plan);
        }
    }

    /// The plan the app should open the confirmation for, once.
    pub(crate) fn take_apply_request(&mut self) -> Option<ApplyPlan> {
        self.outbox.take()
    }

    /// The confirmation could not open (another dialog was open): the plan comes back.
    pub(crate) fn apply_refused(&mut self, plan: ApplyPlan) {
        if let Some(text) = self.awaiting.take() {
            self.held = Some(Held { plan, text });
        }
    }

    /// The confirmation ended.
    pub(crate) fn apply_ended(&mut self, end: ApplyEnd) {
        let sent = self.awaiting.take();
        match end {
            ApplyEnd::Applied { summary } => {
                self.banner = Some(format!(
                    "Applied: {summary}. The object was read again, so the text below is what \
                     the cluster has now."
                ));
                self.held = None;
                self.moved = None;
                self.reload = true;
                self.view = View::Edit;
            }
            ApplyEnd::Conflict(conflict) => {
                let opened = std::mem::take(&mut self.awaiting_version);
                self.moved = Some(Moved { opened, conflict });
                self.held = None;
                // The diff belongs to a plan, and there is none for a conflict found at confirm.
                self.view = View::Edit;
            }
            ApplyEnd::Dismissed(Some(plan)) => {
                if let Some(text) = sent {
                    self.held = Some(Held { plan, text });
                }
            }
            ApplyEnd::Dismissed(None) => {
                self.held = None;
                self.banner = Some(
                    "The apply did not replace the object. Run the dry run again before you \
                     apply."
                        .to_owned(),
                );
            }
        }
    }

    /// "Reload, keep my edits": the text stays, bound to the version the cluster has now, and the
    /// dry run runs again on it. Nothing is merged and nothing is applied (rule A5). When the
    /// version line cannot be found the text is left as it is and the banner says so.
    pub(super) fn reload_keeping_edits(&mut self, api: &Api) {
        let Some((_, conflict)) = self.conflict() else {
            return;
        };
        let (now_version, cluster_now) =
            (conflict.now_version.clone(), conflict.cluster_now.clone());
        let Some(rebound) = rebind_version(&self.text, &now_version) else {
            self.banner = Some(
                "The text has no metadata.resourceVersion line this screen can rewrite. Use \
                 Discard my edits, or set the version by hand."
                    .to_owned(),
            );
            return;
        };
        self.text = rebound;
        self.base = cluster_now;
        self.held = None;
        self.moved = None;
        self.prepare = Prepare::Idle;
        self.dry_run(api);
        self.banner = Some(format!(
            "Your edits are kept and bound to resourceVersion {now_version}. Review the dry run \
             below: it compares your text with the object as it is now."
        ));
    }

    /// "Discard my edits": the text becomes the object as the cluster has it now.
    pub(super) fn discard_edits(&mut self) {
        let Some((_, conflict)) = self.conflict() else {
            return;
        };
        let (now_version, cluster_now) =
            (conflict.now_version.clone(), conflict.cluster_now.clone());
        self.text.clone_from(&cluster_now);
        self.base = cluster_now;
        self.held = None;
        self.moved = None;
        self.prepare = Prepare::Idle;
        self.view = View::Edit;
        self.banner = Some(format!(
            "Your edits were discarded. The text is the object at resourceVersion {now_version}."
        ));
    }
}

fn is_invalid(check: &ApplyCheck) -> bool {
    matches!(check, ApplyCheck::Invalid { .. })
}

/// `text` with the `metadata.resourceVersion` line set to `version`, quoted as the API server
/// writes it. `None` when `metadata:` has no such line. Only that one line changes.
pub(super) fn rebind_version(text: &str, version: &str) -> Option<String> {
    let mut in_metadata = false;
    let mut child_indent: Option<usize> = None;
    let mut out = String::with_capacity(text.len() + 8);
    let mut done = false;
    for piece in text.split_inclusive('\n') {
        let line = piece.trim_end_matches(['\n', '\r']);
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && !line.trim().is_empty() {
            in_metadata = line.trim_end() == "metadata:";
            child_indent = None;
        } else if in_metadata && !line.trim().is_empty() {
            let wanted = *child_indent.get_or_insert(indent);
            if !done && indent == wanted && line.trim_start().starts_with("resourceVersion:") {
                out.push_str(&" ".repeat(indent));
                let _ = write!(out, "resourceVersion: \"{version}\"");
                out.push_str(piece.get(line.len()..).unwrap_or(""));
                done = true;
                continue;
            }
        }
        out.push_str(piece);
    }
    done.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from rule D7 (the text is the user's and is never printed).
    #[test]
    fn debug_never_prints_the_text() {
        let target = ObjectRef {
            context: lens_core::ContextId("c".to_owned()),
            namespace: None,
            kind: lens_core::ResourceKind::Node,
            name: "n".to_owned(),
        };
        let mut editor = Editor::with(target, Load::Ready);
        editor.text = "secret-marker: hunter2\n".to_owned();
        let printed = format!("{editor:?}");
        assert!(!printed.contains("hunter2") && !printed.contains("secret-marker"));
        assert!(printed.contains("text_bytes"));
    }

    // provenance: derived from rule D7 and the Api contract (`Api::get_yaml` never serves a
    // Secret, `Api::prepare_apply` refuses one): the editor shows the Api's refusal as the load
    // failure, with no text and no dry run, and decides nothing about the kind itself (rule C5).
    #[test]
    fn a_secret_the_api_will_not_read_opens_as_a_failure_with_no_text() {
        use lens_api::FixtureBackend;
        use std::sync::Arc;
        let backend = Arc::new(FixtureBackend::demo());
        let clock = Arc::new(lens_core::SystemClock);
        let api = Api::new(backend, clock, Arc::new(|| {})).expect("the api starts");
        let target = ObjectRef {
            context: lens_core::ContextId("staging-eu".to_owned()),
            namespace: Some("payments".to_owned()),
            kind: lens_core::ResourceKind::Secret,
            name: "db-credentials".to_owned(),
        };
        let mut editor = Editor::open(&api, target);
        for _ in 0..200 {
            editor.poll(&api);
            if !matches!(editor.load, Load::Loading(_)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(editor.load, Load::Failed(_)));
        assert_eq!(editor.text, "");
        assert!(!editor.can_dry_run());
    }

    // provenance: derived from how the API server writes an object: `resourceVersion` is a
    // quoted string directly under `metadata`; a nested `resourceVersion` (in `ownerReferences`
    // or a template) is another field and must not change.
    #[test]
    fn only_the_metadata_resource_version_line_is_rewritten() {
        let text = "kind: X\nmetadata:\n  name: a\n  resourceVersion: \"1\"\n  other:\n    resourceVersion: \"9\"\nspec:\n  resourceVersion: \"7\"\n";
        let got = rebind_version(text, "42").expect("a version line");
        assert_eq!(
            got,
            "kind: X\nmetadata:\n  name: a\n  resourceVersion: \"42\"\n  other:\n    resourceVersion: \"9\"\nspec:\n  resourceVersion: \"7\"\n"
        );
    }

    #[test]
    fn a_text_without_the_line_is_left_alone() {
        assert_eq!(rebind_version("kind: X\nmetadata:\n  name: a\n", "2"), None);
        assert_eq!(rebind_version("", "2"), None);
    }

    #[test]
    fn a_bare_version_and_crlf_endings_are_kept_in_shape() {
        let got = rebind_version("metadata:\r\n  resourceVersion: 5\r\n", "6").expect("found");
        assert_eq!(got, "metadata:\r\n  resourceVersion: \"6\"\r\n");
    }
}
