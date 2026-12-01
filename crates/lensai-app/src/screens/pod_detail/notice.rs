//! The non-value results of the one-shot reads on the detail screen (rule A1): reading, lost,
//! unsupported, forbidden, failed. The cards are the list screens' (`states::card`); the words
//! name a single object, not a list. Never an empty section.

use super::{Read, ReadState};
use crate::screens::states::{self, Tone};
use crate::theme::{self, Theme};
use egui::Ui;
use lensai_core::{QueryError, QueryErrorKind, QueryResult, ResultScope, Snapshot};

/// The value of `read` when there is one; otherwise draws the state it is in and returns `None`.
/// A partial value is returned after its banner (`what` names it in the banner's words).
pub(super) fn value_or_notice<'a, T>(
    ui: &mut Ui,
    theme: &Theme,
    read: &'a Read<T>,
    what: &str,
    context: &str,
) -> Option<&'a Snapshot<T>> {
    match &read.state {
        ReadState::Pending => {
            reading(ui, theme, what, context);
            None
        }
        ReadState::Lost => {
            lost(ui, theme, what);
            None
        }
        ReadState::Done(QueryResult::Value(snapshot)) => {
            match &snapshot.scope {
                ResultScope::Complete => {}
                ResultScope::Partial { missing } => {
                    states::partial_notice(ui, theme, what, missing);
                }
            }
            Some(snapshot)
        }
        ReadState::Done(QueryResult::Unsupported { reason }) => {
            unsupported(ui, theme, what, reason);
            None
        }
        ReadState::Done(QueryResult::Error(error)) => {
            failed(ui, theme, what, context, error);
            None
        }
    }
}

/// Waiting for the first answer (Wave 18): bars where the text will be, and the label "Reading
/// <what> from <context>... N s" (hidden for 2 s, amber from 15 s). The pane has no start time of
/// its own, so the first frame it was drawn counts.
fn reading(ui: &mut Ui, theme: &Theme, what: &str, context: &str) {
    let region = crate::skeleton::Region {
        what,
        from: context,
        since: None,
    };
    let top = ui.cursor().min;
    crate::skeleton::label(ui, theme, &region);
    ui.add_space(8.0);
    crate::skeleton::lines(ui, 8, what.contains("YAML"), 0);
    let rect = egui::Rect::from_min_max(top, ui.cursor().min.max(top + egui::vec2(1.0, 1.0)));
    crate::skeleton::name_region(ui, rect, &region);
}

/// The read's ticket was lost: the runtime stopped before it answered.
fn lost(ui: &mut Ui, theme: &Theme, what: &str) {
    states::card(
        ui,
        theme,
        Tone::Bad,
        theme::icons::WARNING,
        &format!("The read of {what} stopped before it answered"),
        &["Nothing is shown, because nothing was read. Use Refresh to read it again.".to_owned()],
    );
}

/// The backend does not handle the request, and says why.
fn unsupported(ui: &mut Ui, theme: &Theme, what: &str, reason: &str) {
    states::card(
        ui,
        theme,
        Tone::Warn,
        theme::icons::WARNING,
        &format!("Reading {what} is not supported here"),
        &[reason.to_owned()],
    );
}

/// The request failed; each kind says its own thing. Exhaustive (rule A3).
fn failed(ui: &mut Ui, theme: &Theme, what: &str, context: &str, error: &QueryError) {
    let (tone, icon, title, tail) = match error.kind {
        QueryErrorKind::Forbidden => (
            Tone::Warn,
            theme::icons::LOCK_SIMPLE,
            format!("You cannot read {what} here"),
            format!(
                "Your credentials for {context} are not allowed to read it. This is an RBAC refusal, not an empty object. Ask a cluster admin for the get permission, or switch context."
            ),
        ),
        QueryErrorKind::AuthExpired => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Sign in to {context} again"),
            "The app keeps no cached view of this cluster, so there is nothing to show instead."
                .to_owned(),
        ),
        QueryErrorKind::ConnectionFailed => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Cannot reach {context}"),
            format!("Nothing is shown for {what}, because none of it would be current."),
        ),
        QueryErrorKind::NotServed => (
            Tone::Bad,
            theme::icons::WARNING,
            "This cluster does not serve pods".to_owned(),
            "The API group is not available, which is not the same as having none.".to_owned(),
        ),
        QueryErrorKind::BadKubeconfig => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("The kubeconfig entry for {context} cannot be used"),
            "Fix the entry, then open the context again.".to_owned(),
        ),
        QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Could not read {what}"),
            format!("Nothing is shown for {what}, because none of it would be current."),
        ),
    };
    let mut lines = Vec::new();
    if !error.message.is_empty() {
        lines.push(error.message.clone());
    }
    lines.push(tail);
    states::card(ui, theme, tone, icon, &title, &lines);
}
