//! The words of the Helm screen that are not the engine's: the banner after a run, and the
//! sentences of the states (`helmBanner`, `SCREENS.helm` in `design/mock/index.html`).
//!
//! Every figure in them comes from the engine's answer (a revision, a status, a count, Helm's own
//! text); this module only puts them in the mock's sentences (rule C5). The banner is the one
//! place Helm's own text lives after a failure: shown here, never logged (rule D7), so its
//! `Debug` prints sizes only.

use crate::confirm::HelmRan;
use kubecortex_core::{HelmOp, HelmOutcome, NamespaceScope, ReleaseRow, release_secret_name};
use std::fmt;

/// How a banner reads: green for done, red for not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mood {
    Done,
    NotDone,
}

/// What a run left on screen until the user dismisses it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Banner {
    pub(super) mood: Mood,
    pub(super) title: String,
    pub(super) text: String,
}

impl fmt::Debug for Banner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Banner")
            .field("mood", &self.mood)
            .field("title_bytes", &self.title.len())
            .field("text_bytes", &self.text.len())
            .finish()
    }
}

impl Banner {
    /// The banner for a run Helm answered. A refusal by the gate never gets here: it stays in the
    /// dialog.
    pub(crate) fn of(ran: &HelmRan) -> Option<Self> {
        let name = &ran.release.name;
        match &ran.outcome {
            HelmOutcome::Done { summary, .. } => Some(Self {
                mood: Mood::Done,
                title: match ran.op {
                    HelmOp::Rollback { .. } => format!("Rolled back {name}"),
                    HelmOp::Uninstall => format!("Uninstalled {name}"),
                },
                text: summary.clone(),
            }),
            HelmOutcome::Conflict(conflict) => Some(Self {
                mood: Mood::NotDone,
                title: format!("Nothing was changed: {name} moved"),
                text: format!(
                    "You confirmed at revision {bound}. When KubeCortex AI checked just before running \
                     Helm, the release was at revision {now}, so it did not run Helm. Look at what \
                     revision {now} changed, then start the action again.",
                    bound = conflict.bound,
                    now = conflict.now
                ),
            }),
            HelmOutcome::Failed { error, release_now } => Some(Self {
                mood: Mood::NotDone,
                title: format!("Helm failed on {name}"),
                text: format!(
                    "{} Helm said: {} This text is shown here only; it is not written to the app \
                     log.",
                    read_again(release_now.as_deref()),
                    error.message
                ),
            }),
            HelmOutcome::Cancelled { .. } => None,
        }
    }
}

/// "The release was read again: it is at revision 16, status failed." or why it was not.
fn read_again(row: Option<&ReleaseRow>) -> String {
    match row {
        Some(row) => format!(
            "The release was read again: it is at revision {}, status {}.",
            row.revision,
            row.status.label()
        ),
        None => "The release could not be read again, so its state now is not known.".to_owned(),
    }
}

/// "any namespace" or the namespace, as the mock's `S.ns.length?S.ns.join(", "):"any namespace"`.
pub(super) fn scope_phrase(scope: &NamespaceScope) -> String {
    match scope {
        NamespaceScope::All => "any namespace".to_owned(),
        NamespaceScope::One(_) | NamespaceScope::Several(_) => crate::shell::scope_label(scope),
    }
}

/// The forbidden card's lines (`You cannot read Helm releases here`).
pub(super) fn forbidden_lines(context: &str, scope: &NamespaceScope, message: &str) -> Vec<String> {
    let mut lines = vec![
        "Helm keeps each release as a Secret named sh.helm.release.v1.NAME.vN.".to_owned(),
        format!(
            "Your credentials for {context} are not allowed to list secrets in {}. This is an \
             RBAC refusal, not a cluster without releases.",
            scope_phrase(scope)
        ),
    ];
    if !message.is_empty() {
        lines.push(message.to_owned());
    }
    lines.push(
        "Ask a cluster admin for the secrets: list permission, or switch context.".to_owned(),
    );
    lines
}

/// The empty card's lines (`No Helm releases in ...`).
pub(super) fn empty_lines() -> Vec<String> {
    vec![
        "KubeCortex AI found no release Secrets. If the team installs with Helm, they may use the \
         ConfigMap or SQL storage driver, which KubeCortex AI does not read yet."
            .to_owned(),
        "Install a chart to create the first release, or pick other namespaces with N.".to_owned(),
    ]
}

/// `1 release could not be read` and the sentence under it, for the list's unreadable Secrets.
pub(super) fn unreadable_title(count: usize) -> String {
    match count {
        1 => "1 release could not be read".to_owned(),
        n => format!("{n} releases could not be read"),
    }
}

/// One unreadable Secret, in the mock's words.
pub(super) fn unreadable_line(name: &str, namespace: &str, revision: Option<i64>) -> String {
    match revision {
        Some(revision) => format!(
            "The Secret {} in {namespace} did not decode. It is listed from its name only. Its \
             chart, status and values are unknown.",
            release_secret_name(name, revision)
        ),
        None => format!(
            "A release Secret for {name} in {namespace} did not decode. It is listed from its \
             name only. Its chart, status and values are unknown."
        ),
    }
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the mock's `helmBanner` sentences ("Nothing was changed: NAME
    //! moved", "Helm failed on NAME") and rule D7 (Helm's text is shown, never logged or
    //! printed); the numbers are the ones given to the outcome.
    use super::*;
    use kubecortex_core::{
        ContextId, HelmConflict, QueryError, QueryErrorKind, ReleaseRef, Target,
    };

    const SENTINEL: &str = "fictional-helm-text-9Kq";

    fn ran(outcome: HelmOutcome) -> HelmRan {
        HelmRan {
            release: ReleaseRef {
                context: ContextId("lab".to_owned()),
                namespace: "payments".to_owned(),
                name: "payments-gateway".to_owned(),
            },
            op: HelmOp::Rollback { to: 14 },
            bound: 15,
            outcome,
        }
    }

    #[test]
    fn a_conflict_says_nothing_was_changed_and_names_both_revisions() {
        let banner = Banner::of(&ran(HelmOutcome::Conflict(HelmConflict {
            bound: 15,
            now: 16,
        })))
        .expect("a banner");
        assert_eq!(banner.mood, Mood::NotDone);
        assert_eq!(banner.title, "Nothing was changed: payments-gateway moved");
        assert!(banner.text.contains("confirmed at revision 15"));
        assert!(banner.text.contains("at revision 16"));
    }

    #[test]
    fn a_gate_refusal_leaves_no_banner() {
        let cancelled = HelmOutcome::Cancelled {
            reason: "refused".to_owned(),
        };
        assert!(Banner::of(&ran(cancelled)).is_none());
    }

    #[test]
    fn helms_text_is_on_the_banner_but_in_no_debug_output() {
        let error = QueryError {
            kind: QueryErrorKind::Forbidden,
            target: Target {
                context: ContextId("lab".to_owned()),
                namespace: None,
                kind: "HelmRelease".to_owned(),
                name: None,
            },
            message: SENTINEL.to_owned(),
        };
        let run = ran(HelmOutcome::Failed {
            error: Box::new(error),
            release_now: None,
        });
        let banner = Banner::of(&run).expect("a banner");
        assert!(banner.text.contains(SENTINEL));
        assert_eq!(banner.title, "Helm failed on payments-gateway");
        assert!(!format!("{banner:?}").contains(SENTINEL));
        assert!(!format!("{run:?}").contains(SENTINEL));
    }
}
