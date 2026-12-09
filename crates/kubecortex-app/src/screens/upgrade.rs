//! The Upgrade check screen (`SCREENS.upgrade` in `design/mock/index.html`, Wave 39, feature 7):
//! what would stop the cluster from moving to a chosen Kubernetes version. Read only. Every figure
//! comes from the [`kubecortex_core::UpgradeReport`] that `Api::upgrade_check` works out (rule C5);
//! a part that was not read says so and is never "nothing found". Targets offered are the next
//! three minor versions after the control plane's.

use super::Feeds;
use super::checks_ui::{LineTone, line, note, panel};
use super::pill::{PillTone, pill};
use crate::shell::{ContentCtx, format_hms};
use crate::theme;
use egui::{Button, Grid, RichText, ScrollArea, Ui, WidgetInfo, WidgetType};
use kubecortex_api::{Ticket, TicketPoll, UpgradeReads};
use kubecortex_core::{
    ContextId, GUIDE_COVERS_THROUGH, GUIDE_SOURCE, KubeVersion, ReadScope, SkewVerdict,
    UpgradePart, UpgradeReport, sanitize_log_text,
};
use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

/// How long a read stays before the screen reads again while it is open.
const READ_AGAIN: Duration = Duration::from_secs(60);

/// What the screen remembers between frames.
#[derive(Default)]
pub(crate) struct State {
    context: Option<ContextId>,
    /// The minor version asked about; `None` until chosen (the first offered one then).
    target: Option<u32>,
    reads: Option<(UpgradeReads, SystemTime)>,
    ticket: Option<Ticket<UpgradeReads>>,
    asked: Option<SystemTime>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("context", &self.context)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// A copy keeps what was read and drops the request in flight (a ticket has one owner).
impl Clone for State {
    fn clone(&self) -> Self {
        Self {
            context: self.context.clone(),
            target: self.target,
            reads: self.reads.clone(),
            ticket: None,
            asked: None,
        }
    }
}

impl State {
    /// Forgets what was read (another context, or leaving the screen).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn poll(&mut self, now: SystemTime) {
        if let Some(ticket) = &mut self.ticket {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(reads) => {
                    self.reads = Some((reads, now));
                    self.ticket = None;
                }
                TicketPoll::Lost => self.ticket = None,
            }
        }
    }
}

/// The three minor versions after the control plane's, from what the server reported.
fn offered(reads: &UpgradeReads) -> Vec<KubeVersion> {
    use kubecortex_core::sre::Input;
    let Input::Read { rows, .. } = &reads.server_version else {
        return Vec::new();
    };
    let Some(current) = rows.first().and_then(|t| KubeVersion::parse(t).ok()) else {
        return Vec::new();
    };
    (1..=3)
        .map(|n| KubeVersion {
            major: current.major,
            minor: current.minor + n,
        })
        .collect()
}

fn tone(chip: bool) -> PillTone {
    if chip { PillTone::Bad } else { PillTone::Ok }
}

/// Draws the Upgrade check body.
#[expect(
    clippy::too_many_lines,
    reason = "one screen: the target bar, the read and the panels"
)]
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let theme = ctx.theme;
    let p = theme.palette;
    let now = ctx.view.now;
    let Some(context) = ctx.view.current.cloned() else {
        return;
    };
    if state.context.as_ref() != Some(&context) {
        state.clear();
        state.context = Some(context.clone());
    }
    state.poll(now);
    let due = state
        .asked
        .is_none_or(|at| now.duration_since(at).is_ok_and(|age| age >= READ_AGAIN));
    if state.ticket.is_none() && due {
        state.ticket = Some(feeds.api.upgrade_reads(&context, &ReadScope::All));
        state.asked = Some(now);
    }
    if state.ticket.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    ui.label(
        RichText::new(
            "What would stop this cluster from moving to a newer Kubernetes version. Read only: \
             KubeCortex AI does not upgrade clusters.",
        )
        .color(p.ink_3),
    );
    ui.add_space(8.0);
    let Some((reads, read_at)) = state.reads.as_ref() else {
        ui.label(RichText::new("Reading what the check works from\u{2026}").color(p.ink_2));
        return;
    };
    let targets = offered(reads);
    let target = state
        .target
        .filter(|m| targets.iter().any(|t| t.minor == *m))
        .or_else(|| targets.first().map(|t| t.minor));
    let mut picked = None;
    if !targets.is_empty() {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Target").color(p.ink_3));
            for t in &targets {
                let on = Some(t.minor) == target;
                let label = t.to_string();
                let response = ui.add(Button::new(label.as_str()).selected(on));
                response.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Button, true, on, format!("Target {label}"))
                });
                if response.clicked() {
                    picked = Some(t.minor);
                }
            }
        });
        ui.add_space(8.0);
    }
    if let Some(minor) = picked {
        state.target = Some(minor);
    }
    let Some(minor) = picked.or(target) else {
        let why = match &reads.server_version {
            kubecortex_core::sre::Input::Unsupported { reason } => {
                format!(
                    "The server version was not read: {}.",
                    sanitize_log_text(reason.clone())
                )
            }
            kubecortex_core::sre::Input::Read { .. } => {
                "The server's version could not be used, so no target can be offered.".to_owned()
            }
        };
        ui.label(RichText::new(why).color(p.ink_2));
        return;
    };
    let version = targets
        .iter()
        .find(|t| t.minor == minor)
        .copied()
        .unwrap_or(KubeVersion { major: 1, minor });
    let report = feeds.api.upgrade_check(version, reads);
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            body(ui, &theme, (&report, *read_at, ctx.view.zone));
        });
}

fn body(
    ui: &mut Ui,
    theme: &theme::Theme,
    (report, read_at, zone): (&UpgradeReport, SystemTime, crate::shell::ClockZone),
) {
    let target = report.target;
    let when = format_hms(read_at, zone);
    match &report.control_plane {
        UpgradePart::Read(c) => line(
            ui,
            theme,
            LineTone::Info,
            egui_phosphor::regular::INFO,
            &format!(
                "Control plane {}. Read at {when}.",
                sanitize_log_text(c.reported.clone())
            ),
        ),
        UpgradePart::Unsupported(why) => line(
            ui,
            theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "Control plane version: {}. Read at {when}.",
                sanitize_log_text(why.clone())
            ),
        ),
    }
    verdict(ui, theme, report);
    if let UpgradePart::Read(c) = &report.control_plane
        && c.steps.len() > 1
    {
        let path: Vec<String> = c.steps.iter().map(ToString::to_string).collect();
        line(
            ui,
            theme,
            LineTone::Info,
            egui_phosphor::regular::STAIRS,
            &format!(
                "Control planes move one minor version at a time: {} goes through {}. This check \
                 looks at {target} as the end point.",
                c.version,
                path.join(", then ")
            ),
        );
    }
    removed_panel(ui, theme, report);
    skew_panel(ui, theme, report);
    budgets_panel(ui, theme, report);
    aggregated_panel(ui, theme, report);
    for line_text in &report.partial {
        note(
            ui,
            theme,
            &format!("Partial: {}", sanitize_log_text(line_text.clone())),
        );
    }
}

/// "N things block vX and M need a look." with the verbs agreeing with the numbers.
fn counts_words(blocks: usize, looks: usize, target: KubeVersion) -> String {
    let what = if blocks == 1 {
        "thing blocks"
    } else {
        "things block"
    };
    let mut s = format!("{blocks} {what} {target}");
    if looks > 0 {
        let need = if looks == 1 { "needs" } else { "need" };
        let _written = write!(s, " and {looks} {need} a look");
    }
    s.push('.');
    s
}

/// The verdict sentence: how many things block `target` and how many need a look, with the
/// words agreeing with the numbers.
fn verdict_text(report: &UpgradeReport) -> String {
    let target = report.target;
    let blocks = report.blocks();
    let looks = report.aggregated_count().unwrap_or(0);
    let unchecked = report.unchecked();
    let gap = matches!(&report.removed, UpgradePart::Read(r) if r.not_covered.is_some());
    let mut text = if blocks == 0 {
        "Nothing found that blocks it in what was checked.".to_owned()
    } else {
        counts_words(blocks, looks, target)
    };
    if !unchecked.is_empty() {
        let _written = write!(text, " Not checked: {}.", unchecked.join(", "));
    }
    if gap {
        let _written = write!(
            text,
            " Removed APIs after v1.{GUIDE_COVERS_THROUGH} are not known."
        );
    }
    text
}

fn verdict(ui: &mut Ui, theme: &theme::Theme, report: &UpgradeReport) {
    let blocks = report.blocks();
    let unchecked = report.unchecked();
    let gap = matches!(&report.removed, UpgradePart::Read(r) if r.not_covered.is_some());
    let text = verdict_text(report);
    let (tone, icon) = if blocks > 0 {
        (LineTone::Bad, egui_phosphor::regular::X_CIRCLE)
    } else if unchecked.is_empty() && !gap {
        (LineTone::Ok, egui_phosphor::regular::CHECK_CIRCLE)
    } else {
        (LineTone::Warn, egui_phosphor::regular::QUESTION)
    };
    line(ui, theme, tone, icon, &text);
}

fn unsupported_chip(ui: &mut Ui, theme: &theme::Theme, text: &str) {
    pill(ui, &theme.palette, PillTone::Warn, text);
}

#[expect(clippy::too_many_lines, reason = "one panel: the table and its notes")]
fn removed_panel(ui: &mut Ui, theme: &theme::Theme, report: &UpgradeReport) {
    let p = theme.palette;
    let target = report.target;
    let title = ("Removed APIs still in use", egui_phosphor::regular::TRASH);
    match &report.removed {
        UpgradePart::Unsupported(why) => panel(
            ui,
            theme,
            (title.1, title.0),
            Some((PillTone::Warn, "Unsupported")),
            |ui| {
                ui.label(
                    RichText::new(format!("Unsupported: {}.", sanitize_log_text(why.clone())))
                        .color(p.ink_2),
                );
            },
        ),
        UpgradePart::Read(r) => {
            let chip = if r.used.is_empty() {
                (PillTone::Ok, "Nothing found".to_owned())
            } else {
                (tone(true), format!("{} in use", r.used.len()))
            };
            panel(
                ui,
                theme,
                (title.1, title.0),
                Some((chip.0, &chip.1)),
                |ui| {
                    if !r.used.is_empty() {
                        Grid::new("upgrade-removed").num_columns(5).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                        for h in ["API", "Kind", "Where it is used", "Gone since", "Use instead"] {
                            ui.label(RichText::new(h).font(theme::semibold_font(12.0)).color(p.ink_3));
                        }
                        ui.end_row();
                        for u in &r.used {
                            ui.label(RichText::new(&u.api_version).monospace().color(p.ink));
                            ui.label(RichText::new(&u.kind).color(p.ink));
                            ui.label(
                                RichText::new(format!(
                                    "{} {}, Helm release {} in {}, stored manifest of revision {}",
                                    u.kind, sanitize_log_text(u.name.clone()), u.release.name, u.release.namespace, u.revision
                                ))
                                .color(p.ink_2),
                            );
                            ui.label(RichText::new(format!("v1.{}", u.removed_in)).color(p.ink_2));
                            ui.label(RichText::new(u.replacement).monospace().color(p.ink));
                            ui.end_row();
                        }
                    });
                        ui.add_space(6.0);
                    }
                    if let Some((first, last)) = r.not_covered {
                        ui.horizontal(|ui| {
                        unsupported_chip(ui, theme, "Unsupported");
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Removals in v1.{first} to v1.{last} are not known: the guide has no entry for those releases. This is not none."
                                ))
                                .color(p.ink_2),
                            )
                            .wrap(),
                        );
                    });
                        ui.add_space(4.0);
                    }
                    note(
                        ui,
                        theme,
                        &format!(
                            "From the Kubernetes deprecated API guide ({GUIDE_SOURCE}), bundled with this version of KubeCortex AI. {} Helm release manifests were checked against {target}. Objects in the cluster are converted by the API server; what breaks is a client or a stored manifest that still asks for the old version, and clients are not seen here.",
                            if r.used.is_empty() {
                                ""
                            } else {
                                "Its removals apply to every later release too."
                            },
                        ),
                    );
                },
            );
        }
    }
}

fn skew_panel(ui: &mut Ui, theme: &theme::Theme, report: &UpgradeReport) {
    let p = theme.palette;
    let target = report.target;
    let title = ("Kubelet version skew", egui_phosphor::regular::HARD_DRIVES);
    match &report.skew {
        UpgradePart::Unsupported(why) => panel(
            ui,
            theme,
            (title.1, title.0),
            Some((PillTone::Warn, "Unsupported")),
            |ui| {
                ui.label(
                    RichText::new(format!("Unsupported: {}.", sanitize_log_text(why.clone())))
                        .color(p.ink_2),
                );
            },
        ),
        UpgradePart::Read(rows) => {
            let bad = report.skew_blockers().unwrap_or(0);
            let chip = if bad == 0 {
                (PillTone::Ok, "Nothing found".to_owned())
            } else {
                (PillTone::Bad, format!("{bad} outside the policy"))
            };
            panel(
                ui,
                theme,
                (title.1, title.0),
                Some((chip.0, &chip.1)),
                |ui| {
                    Grid::new("upgrade-skew").num_columns(4).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                    for h in ["Node", "Kubelet", &format!("Behind {target}"), ""] {
                        ui.label(RichText::new(h).font(theme::semibold_font(12.0)).color(p.ink_3));
                    }
                    ui.end_row();
                    for r in rows {
                        ui.label(RichText::new(short_node(&r.node)).font(theme::semibold_font(13.0)).color(p.ink));
                        ui.label(RichText::new(r.kubelet.clone().unwrap_or_default()).color(p.ink_2));
                        match &r.verdict {
                            SkewVerdict::Ok { behind } => {
                                ui.label(RichText::new(minors(*behind)).color(p.ink_2));
                                pill(ui, &p, PillTone::Ok, "OK");
                            }
                            SkewVerdict::TooOld { behind, allowed } => {
                                ui.label(RichText::new(minors(*behind)).color(p.ink_2));
                                ui.horizontal(|ui| {
                                    pill(ui, &p, PillTone::Bad, "Blocks");
                                    ui.label(RichText::new(format!("the policy allows {allowed}; upgrade or replace it first")).color(p.ink_3));
                                });
                            }
                            SkewVerdict::Newer { ahead } => {
                                ui.label(RichText::new(format!("{} newer", minors(*ahead))).color(p.ink_2));
                                ui.horizontal(|ui| {
                                    pill(ui, &p, PillTone::Bad, "Blocks");
                                    ui.label(RichText::new("a kubelet must not be newer than the API server").color(p.ink_3));
                                });
                            }
                            SkewVerdict::Unsupported(why) => {
                                ui.label("");
                                ui.horizontal(|ui| {
                                    pill(ui, &p, PillTone::Warn, "Unsupported");
                                    ui.label(RichText::new(sanitize_log_text(why.clone())).color(p.ink_3));
                                });
                            }
                        }
                        ui.end_row();
                    }
                });
                    ui.add_space(6.0);
                    note(
                        ui,
                        theme,
                        "A kubelet may be up to 3 minor versions older than the API server (2 below v1.25) and never newer (Kubernetes version skew policy).",
                    );
                },
            );
        }
    }
}

fn minors(n: u32) -> String {
    format!("{n} minor {}", if n == 1 { "version" } else { "versions" })
}

/// The node name up to its first dot, as the mock shows it.
fn short_node(name: &str) -> String {
    name.split('.').next().unwrap_or(name).to_owned()
}

fn budgets_panel(ui: &mut Ui, theme: &theme::Theme, report: &UpgradeReport) {
    let p = theme.palette;
    let title = (
        "Disruption budgets that block a drain",
        egui_phosphor::regular::SHIELD,
    );
    match &report.budgets {
        UpgradePart::Unsupported(why) => panel(
            ui,
            theme,
            (title.1, title.0),
            Some((PillTone::Warn, "Unsupported")),
            |ui| {
                ui.label(
                    RichText::new(format!("Unsupported: {}.", sanitize_log_text(why.clone())))
                        .color(p.ink_2),
                );
            },
        ),
        UpgradePart::Read(rows) => {
            let zero = report.budgets_at_zero().unwrap_or(0);
            let chip = if zero == 0 {
                (PillTone::Ok, "Nothing found".to_owned())
            } else {
                (PillTone::Bad, format!("{zero} allow 0"))
            };
            panel(
                ui,
                theme,
                (title.1, title.0),
                Some((chip.0, &chip.1)),
                |ui| {
                    if rows.is_empty() {
                        ui.label(
                            RichText::new("No disruption budgets in this cluster.").color(p.ink_2),
                        );
                        return;
                    }
                    Grid::new("upgrade-budgets")
                        .num_columns(3)
                        .spacing([14.0, 6.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for h in ["Disruption budget", "Allowed now", ""] {
                                ui.label(
                                    RichText::new(h)
                                        .font(theme::semibold_font(12.0))
                                        .color(p.ink_3),
                                );
                            }
                            ui.end_row();
                            for b in rows {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&b.name)
                                            .font(theme::semibold_font(13.0))
                                            .color(p.ink),
                                    );
                                    ui.label(RichText::new(&b.namespace).size(11.0).color(p.ink_3));
                                });
                                ui.label(
                                    RichText::new(b.allowed.to_string())
                                        .font(theme::semibold_font(13.0))
                                        .color(if b.allowed == 0 { p.bad } else { p.ink_2 }),
                                );
                                if b.allowed == 0 {
                                    pill(ui, &p, PillTone::Bad, "Holds up a drain");
                                } else {
                                    ui.label("");
                                }
                                ui.end_row();
                            }
                        });
                },
            );
        }
    }
}

fn aggregated_panel(ui: &mut Ui, theme: &theme::Theme, report: &UpgradeReport) {
    let p = theme.palette;
    let title = ("Aggregated APIs", egui_phosphor::regular::PLUGS);
    match &report.aggregated {
        UpgradePart::Unsupported(why) => panel(
            ui,
            theme,
            (title.1, title.0),
            Some((PillTone::Warn, "Unsupported")),
            |ui| {
                ui.label(
                    RichText::new(format!("Unsupported: {}.", sanitize_log_text(why.clone())))
                        .color(p.ink_2),
                );
                note(ui, theme, "Webhook configurations are not read.");
            },
        ),
        UpgradePart::Read(rows) => {
            let chip = if rows.is_empty() {
                (PillTone::Ok, "Nothing found".to_owned())
            } else {
                (PillTone::Warn, format!("{} to check", rows.len()))
            };
            panel(
                ui,
                theme,
                (title.1, title.0),
                Some((chip.0, &chip.1)),
                |ui| {
                    for a in rows {
                        ui.horizontal_top(|ui| {
                        pill(ui, &p, PillTone::Warn, "Check");
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "APIService {}: Available is False. {} Discovery and namespace deletion can stall on it.",
                                    sanitize_log_text(a.name.clone()),
                                    sanitize_log_text(a.message.clone()),
                                ))
                                .color(p.ink_2),
                            )
                            .wrap(),
                        );
                    });
                    }
                    note(
                        ui,
                        theme,
                        "Only aggregated APIs that are not available are listed. Webhook configurations are not read, so none is checked.",
                    );
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verdict_words_agree_with_both_counts() {
        // derived: English agreement, one thing blocks and one needs a look; two things block and
        // two need a look.
        let v = KubeVersion {
            major: 1,
            minor: 35,
        };
        assert_eq!(
            counts_words(1, 1, v),
            "1 thing blocks v1.35 and 1 needs a look."
        );
        assert_eq!(
            counts_words(2, 2, v),
            "2 things block v1.35 and 2 need a look."
        );
        assert_eq!(counts_words(3, 0, v), "3 things block v1.35.");
    }
}
