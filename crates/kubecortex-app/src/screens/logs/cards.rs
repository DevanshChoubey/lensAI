//! What the logs view says about its stream: the pill, and the cards and the banner that stand in
//! for lines.

use crate::screens::pill::{PillTone, pill};
use crate::screens::states::{self, Tone};
use crate::theme::{self, Palette, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::{QueryError, QueryErrorKind, StreamState};

/// The stream's state as a pill: exhaustive over [`StreamState`] (rule A3). Each names its
/// subject, the log stream, so it is not read as the pod's freshness (UXR-F2).
pub(super) fn state_pill(ui: &mut Ui, p: &Palette, state: &StreamState) {
    let (tone, text) = match state {
        StreamState::Connecting => (PillTone::Warn, "Log stream: connecting"),
        StreamState::Open => (PillTone::Ok, "Log stream: live"),
        StreamState::Ended => (PillTone::Idle, "Stream ended"),
        StreamState::Failed(_) => (PillTone::Bad, "Stream failed"),
    };
    pill(ui, p, tone, text);
}

/// A stream that failed before any line arrived: what failed, and what the user can do. Exhaustive
/// over [`QueryErrorKind`] (rule A3).
pub(super) fn failed_card(ui: &mut Ui, theme: &Theme, context: &str, error: &QueryError) {
    let (tone, icon, title, tail) = match error.kind {
        QueryErrorKind::Forbidden => (
            Tone::Warn,
            theme::icons::LOCK_SIMPLE,
            "You cannot read these logs".to_owned(),
            format!(
                "Your credentials for {context} are not allowed to read this pod's log. This is an RBAC refusal, not an empty log. Ask a cluster admin for the pods/log: get permission, or switch context."
            ),
        ),
        QueryErrorKind::AuthExpired => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Sign in to {context} again"),
            "No log lines are shown, because the stream could not be opened.".to_owned(),
        ),
        QueryErrorKind::ConnectionFailed => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Cannot reach {context}"),
            "No log lines are shown, because the stream could not be opened.".to_owned(),
        ),
        QueryErrorKind::NotServed => (
            Tone::Bad,
            theme::icons::WARNING,
            "This cluster does not serve this pod's logs".to_owned(),
            "The log endpoint is not available, which is not the same as an empty log.".to_owned(),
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
            "The log stream failed".to_owned(),
            "No log lines are shown, because the stream could not be opened.".to_owned(),
        ),
    };
    let mut lines = Vec::new();
    if !error.message.is_empty() {
        lines.push(error.message.clone());
    }
    lines.push(tail);
    states::card(ui, theme, tone, icon, &title, &lines);
}

/// A stream that failed after lines arrived: the lines stay, and a banner says it stopped.
pub(super) fn failure_banner(ui: &mut Ui, theme: &Theme, context: &str, error: &QueryError) {
    let p = &theme.palette;
    let what = match error.kind {
        QueryErrorKind::Forbidden => format!("{context} refused the log stream"),
        QueryErrorKind::AuthExpired => format!("The session on {context} expired"),
        QueryErrorKind::ConnectionFailed => format!("The connection to {context} broke"),
        QueryErrorKind::NotServed => format!("{context} stopped serving the log"),
        QueryErrorKind::BadKubeconfig => format!("The kubeconfig entry for {context} failed"),
        QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => "The log stream failed".to_owned(),
    };
    Frame::new()
        .fill(p.bad_soft)
        .stroke(Stroke::new(1.0, p.bad.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!(
                    "{what}: {}. The lines below are all that arrived; no more will.",
                    if error.message.is_empty() {
                        "no reason given"
                    } else {
                        error.message.as_str()
                    }
                ))
                .color(p.ink),
            );
        });
}

/// No line yet, and why that is not an empty log.
pub(super) fn empty_card(
    ui: &mut Ui,
    theme: &Theme,
    state: &StreamState,
    (context, asked): (&str, std::time::SystemTime),
) {
    match state {
        StreamState::Connecting => {
            // No line has arrived: bars shaped like log lines (time, pod, level, message), and
            // the label (Wave 18). The log is not empty; it is not here yet.
            let region = crate::skeleton::Region {
                what: "the log",
                from: context,
                since: Some(asked),
            };
            let top = ui.cursor().min;
            crate::skeleton::label(ui, theme, &region);
            ui.add_space(8.0);
            crate::skeleton::log_lines(ui, 10);
            let rect =
                egui::Rect::from_min_max(top, ui.cursor().min.max(top + egui::vec2(1.0, 1.0)));
            crate::skeleton::name_region(ui, rect, &region);
        }
        StreamState::Open => states::card(
            ui,
            theme,
            Tone::Quiet,
            theme::icons::SCROLL,
            "No lines yet",
            &["The stream is open and the container has written nothing so far.".to_owned()],
        ),
        StreamState::Ended => states::card(
            ui,
            theme,
            Tone::Quiet,
            theme::icons::SCROLL,
            "Stream ended with no lines",
            &["The server closed the log and the container had written nothing.".to_owned()],
        ),
        StreamState::Failed(_) => {}
    }
}
