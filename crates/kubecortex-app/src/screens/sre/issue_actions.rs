//! The issue's actions block (the mock's `actBlock`): the state line of an issue that is no longer
//! open, the buttons that work for its state, the sent and push lines or the hint before sending,
//! the protected-context note, and "What the AI tool gets" with the masked brief.
//!
//! Only an open issue can be sent, snoozed or triaged (the engine answers `NotOpen` otherwise), so
//! an issue in another state shows a line saying what it is and only the buttons that work (rule
//! F7: nothing greyed and silent).
//!
//! provenance: derived: `design/mock/index.html` `sreDetail` (`acts`, `sentLine`, `prodNote`,
//! `sendsWhat`) and the actions `sresend`, `sresnooze` (2026-12-09).

use super::issue::{IssueCx, Press};
use super::issue_words::{self as words, BRIEF_LEAD};
use super::{IssueExtra, SreAction, draw};
use crate::shell::format_hms;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;
use kubecortex_core::sre::{Issue, IssueState, SnoozeFor};

/// Draws the block and adds what was pressed to `pressed`.
pub(super) fn block(
    ui: &mut Ui,
    cx: &IssueCx<'_>,
    issue: &Issue,
    extra: Option<&IssueExtra>,
    pressed: &mut Vec<Press>,
) {
    let theme = cx.theme;
    if let Some(line) = words::state_line(&issue.state, cx.zone) {
        ui.add(egui::Label::new(RichText::new(line).color(theme.palette.ink_2)).wrap());
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        buttons(ui, cx, issue, extra, pressed);
    });
    match &issue.sent {
        Some(sent) => {
            line(ui, cx, &words::sent_line(sent, cx.zone));
            line(ui, cx, &words::push_line(sent.push.as_ref(), cx.zone));
        }
        None if issue.state == IssueState::Open => {
            if let Some(extra) = extra {
                draw::muted(ui, theme, words::send_hint(extra.mcp_listening));
            }
        }
        None => {}
    }
    if let Some(extra) = extra
        && let Some(note) =
            words::context_note(&cx.context.name, cx.context.protected, extra.exposed)
    {
        let mark = if cx.context.protected {
            icon::LOCK_SIMPLE
        } else {
            icon::INFO
        };
        draw::muted(ui, theme, &format!("{mark}  {note}"));
    }
    if let Some(extra) = extra {
        brief(ui, cx, issue, extra);
    }
}

fn line(ui: &mut Ui, cx: &IssueCx<'_>, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(cx.theme.palette.ink)).wrap());
}

/// The buttons for the issue's state, in the mock's order.
fn buttons(
    ui: &mut Ui,
    cx: &IssueCx<'_>,
    issue: &Issue,
    extra: Option<&IssueExtra>,
    pressed: &mut Vec<Press>,
) {
    let theme = cx.theme;
    let id = &issue.id;
    let (open, dismissable) = match issue.state {
        IssueState::Open => (true, true),
        IssueState::Snoozed { .. } => (false, true),
        IssueState::Cleared { .. } | IssueState::Dismissed { .. } => (false, false),
        // Every finding is muted already: another rule would add nothing.
        IssueState::Muted => return,
    };
    if open {
        let send = if issue.sent.is_some() {
            draw::button(ui, theme, icon::TRAY_ARROW_UP, "Send again")
        } else {
            draw::primary(ui, theme, icon::TRAY_ARROW_UP, "Send to AI")
        };
        if send {
            pressed.push(Press::Act(SreAction::Send(id.clone())));
        }
        let busy = extra.and_then(|e| e.job.as_ref()).is_some();
        if issue.verdict().is_none() && !busy && draw::button(ui, theme, icon::SCALES, "Triage now")
        {
            pressed.push(Press::Act(SreAction::TriageNow(id.clone())));
        }
    }
    if dismissable && draw::button(ui, theme, icon::X, "Dismiss") {
        pressed.push(Press::Dismiss);
    }
    if open {
        snooze(ui, cx, issue, pressed);
    }
    if draw::button(ui, theme, icon::SPEAKER_SLASH, "Mute this kind here") {
        pressed.push(Press::Mute);
    }
}

/// Snooze and its menu: 1 hour, 1 day, with the time each ends by the injected clock.
fn snooze(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue, pressed: &mut Vec<Press>) {
    let p = &cx.theme.palette;
    let response = ui.add(egui::Button::new(
        RichText::new(format!("{}  Snooze  {}", icon::CLOCK, icon::CARET_DOWN)).color(p.ink),
    ));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Snooze"));
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .show(|ui| {
            ui.label(RichText::new("Snooze until").size(12.0).color(p.ink_3));
            for (how, word) in [(SnoozeFor::Hour, "1 hour"), (SnoozeFor::Day, "1 day")] {
                let until = format_hms(cx.now + how.duration(), cx.zone);
                let text = match how {
                    SnoozeFor::Hour => format!("{word}, until {until}"),
                    SnoozeFor::Day => format!("{word}, until {until} tomorrow"),
                };
                if ui.button(text).clicked() {
                    pressed.push(Press::Act(SreAction::Snooze(issue.id.clone(), how)));
                }
            }
        });
}

/// "What the AI tool gets": the sentence, then the masked brief in a monospace scroll area.
fn brief(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue, extra: &IssueExtra) {
    let p = &cx.theme.palette;
    egui::CollapsingHeader::new(RichText::new("What the AI tool gets").color(p.ink_2))
        .id_salt(("sre-brief", issue.id.as_str()))
        .default_open(false)
        .show(ui, |ui| {
            draw::muted(ui, cx.theme, BRIEF_LEAD);
            match &extra.brief {
                Ok((text, withheld)) => {
                    if *withheld > 0 {
                        draw::muted(
                            ui,
                            cx.theme,
                            &format!(
                                "Lines withheld because they looked like credentials, env \
                                 values or kubeconfig paths: {withheld}."
                            ),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(("sre-brief-text", issue.id.as_str()))
                        .max_height(260.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(text).monospace().size(11.5)).wrap(),
                            );
                        });
                }
                Err(why) => draw::muted(ui, cx.theme, &format!("No brief: {why}.")),
            }
        });
}
