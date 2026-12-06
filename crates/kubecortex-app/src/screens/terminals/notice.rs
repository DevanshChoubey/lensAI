//! The notices above the Terminals table: a node-shell pod left on a cluster, and what became of
//! the debug pod of a shell that was just closed.

use super::{TerminalRequest, button};
use crate::screens::states::warn_banner;
use crate::screens::{Feeds, Request};
use crate::shell::ContentCtx;
use egui::{Frame, Margin, RichText, Ui};
use kubecortex_core::{NodeShellPod, QueryResult, age_since};

/// `.notice.warn` "A node-shell pod was left from an earlier session", one per leftover pod, or
/// the reason the list could not be read (an error is never "none left", rule A1).
pub(super) fn leftover(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feeds: &Feeds<'_>,
    requests: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    match feeds.leftover {
        None => {}
        Some(QueryResult::Value(snapshot)) => {
            for pod in &snapshot.value {
                one(ui, ctx, pod, requests);
            }
        }
        Some(QueryResult::Unsupported { reason }) => {
            ui.label(
                RichText::new(format!(
                    "Leftover node-shell pods cannot be listed: {reason}"
                ))
                .color(p.ink_3),
            );
            ui.add_space(8.0);
        }
        Some(QueryResult::Error(error)) => {
            ui.label(
                RichText::new(format!(
                    "Leftover node-shell pods could not be listed: {}: {}",
                    error.kind, error.message
                ))
                .color(p.bad),
            );
            ui.add_space(8.0);
        }
    }
}

fn one(ui: &mut Ui, ctx: &ContentCtx<'_>, pod: &NodeShellPod, requests: &mut Vec<Request>) {
    let p = ctx.theme.palette;
    let context = ctx
        .view
        .contexts
        .iter()
        .find(|c| c.id == pod.context)
        .map_or(pod.context.0.as_str(), |c| c.name.as_str());
    let created = pod.created.map_or_else(String::new, |at| {
        format!(", created {} ago", age_since(at, ctx.view.now))
    });
    let words = format!(
        "{} in {} on {context}{created} and still privileged on {}. KubeCortex AI does not delete it \
         without asking.",
        pod.name, pod.namespace, pod.node
    );
    warn_banner(
        ui,
        &ctx.theme,
        "A node-shell pod was left from an earlier session",
        |ui| {
            ui.label(RichText::new(words).color(p.ink));
            ui.add_space(6.0);
            if button(ui, &ctx.theme, "Delete pod", &pod.name, true).clicked() {
                requests.push(Request::Terminal(TerminalRequest::DeleteLeftover(
                    pod.object(),
                )));
            }
        },
    );
}

/// What became of the debug pods of node shells closed in this session, in the engine's words.
pub(super) fn closed_shells(ui: &mut Ui, ctx: &ContentCtx<'_>, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    for note in feeds.terminal_notes {
        let ink = if note.failed { p.bad } else { p.ink_2 };
        Frame::new()
            .inner_margin(Margin::symmetric(0, 2))
            .show(ui, |ui| {
                ui.label(RichText::new(&note.text).color(ink));
            });
    }
    if feeds.terminal_closing {
        ui.label(RichText::new("Deleting the debug pod of a closed node shell…").color(p.ink_3));
    }
}
