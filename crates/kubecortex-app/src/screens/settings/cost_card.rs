//! Settings > Context > Cost source (Wave 40, `w40CostRow` in the mock): the same card as the
//! metrics source for `OpenCost`, one state at a time: reachable, not installed, no permission
//! (403 with the `services/proxy` rule to add), no data yet. Opening the pane asks nothing (rule
//! D6): until Check is pressed, or the Cost screen was opened, the card says it has not been
//! checked. Read only: nothing is installed or changed.

use super::context_pane::ContextMetrics;
use super::widgets::{self, Tone, row};
use super::{Action, SettingsView};
use crate::screens::insights::cost::{PROXY_RULE, rule_box};
use crate::screens::pill::{PillTone, pill};
use crate::shell::format_hms;
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_api::CostSourceView;
use kubecortex_core::{CostSourceStatus, OpenCostService, ProxyAccess, sanitize_log_text};

/// What the card says.
struct Card {
    chip: (PillTone, &'static str),
    title: String,
    body: String,
    facts: Vec<(&'static str, String)>,
    rule: bool,
    copy: bool,
}

fn service_fact(s: &OpenCostService) -> String {
    format!("{}/{} port {}", s.namespace, s.service, s.port)
}

/// A card with a chip, a title and a body, and no facts, rule or copy button.
fn base(chip: (PillTone, &'static str), title: String, body: String) -> Card {
    Card {
        chip,
        title,
        body,
        facts: Vec::new(),
        rule: false,
        copy: false,
    }
}

fn build(context: &str, view: &CostSourceView) -> Card {
    if let Some(error) = &view.error {
        return base(
            (PillTone::Warn, "Unknown"),
            "The cost source could not be checked".to_owned(),
            format!("{}.", sanitize_log_text(error.clone())),
        );
    }
    let Some(status) = &view.status else {
        return base(
            (PillTone::Idle, "Not checked"),
            "Not checked yet".to_owned(),
            "Opening Settings asks nothing of the cluster. Check looks for the OpenCost Service \
             and asks it for its allocation."
                .to_owned(),
        );
    };
    match status {
        CostSourceStatus::NotInstalled => base(
            (PillTone::Idle, "Not installed"),
            format!("No OpenCost found in {context}"),
            "KubeCortex AI looked for a Service labelled app.kubernetes.io/name=opencost in the \
             namespaces you can list. The Cost screen says so and shows nothing."
                .to_owned(),
        ),
        CostSourceStatus::ProxyForbidden {
            service, review, ..
        } => forbidden(service, *review),
        CostSourceStatus::NoData { service } => Card {
            facts: vec![
                ("Service", service_fact(service)),
                ("Transport", "via the API server proxy".to_owned()),
            ],
            ..base(
                (PillTone::Warn, "No data yet"),
                format!(
                    "{} is reachable but has no allocations",
                    version_name(service)
                ),
                "OpenCost needs about 10 minutes of Prometheus data after it starts.".to_owned(),
            )
        },
        CostSourceStatus::Reachable { service } => Card {
            facts: vec![
                ("Service", service_fact(service)),
                ("Transport", "via the API server proxy".to_owned()),
                (
                    "Prices",
                    "OpenCost's own, in USD (custom pricing is read as OpenCost reports it)"
                        .to_owned(),
                ),
            ],
            ..base(
                (PillTone::Ok, "Reachable"),
                version_name(service),
                String::new(),
            )
        },
        CostSourceStatus::Unreachable { service, detail } => base(
            (PillTone::Bad, "Unreachable"),
            service.as_ref().map_or_else(
                || "OpenCost could not be asked".to_owned(),
                |s| format!("OpenCost at {} did not answer usefully", service_fact(s)),
            ),
            format!("{}.", sanitize_log_text(detail.clone())),
        ),
    }
}

/// The 403 card: a permission, not a network problem, with the Role that would grant it. The
/// server's own message is not quoted (it names the user; the mock's card does not show it).
fn forbidden(service: &OpenCostService, review: ProxyAccess) -> Card {
    let agrees = match review {
        ProxyAccess::Denied => ", and a SelfSubjectAccessReview agrees",
        ProxyAccess::Allowed => {
            ", although a SelfSubjectAccessReview says it is allowed, so something else refused it"
        }
        ProxyAccess::NotChecked => "",
    };
    Card {
        rule: true,
        copy: true,
        ..base(
            (PillTone::Bad, "No permission"),
            format!(
                "Your account may not use the service proxy in {}",
                service.namespace
            ),
            format!(
                "This is a permission, not a network problem. The API server answered 403 \
                 for get services/proxy on {}{agrees}. A cluster admin can grant it with a \
                 Role in {}:",
                service_fact(service),
                service.namespace
            ),
        )
    }
}

fn version_name(s: &OpenCostService) -> String {
    s.version.as_ref().map_or_else(
        || "OpenCost".to_owned(),
        |v| format!("OpenCost {}", sanitize_log_text(v.clone())),
    )
}

fn card(
    ui: &mut Ui,
    theme: &Theme,
    built: &Card,
    view: &CostSourceView,
    zone: crate::shell::ClockZone,
    context: &ContextMetrics,
    actions: &mut Vec<Action>,
) {
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if view.checking {
                    pill(ui, p, PillTone::Idle, "Checking");
                } else {
                    pill(ui, p, built.chip.0, built.chip.1);
                }
                ui.label(
                    RichText::new(&built.title)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
            });
            if !built.body.is_empty() {
                ui.label(RichText::new(&built.body).color(p.ink_2));
            }
            if built.rule {
                rule_box(ui, p);
            }
            if !built.facts.is_empty() {
                egui::Grid::new("cost-source-facts")
                    .num_columns(2)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        for (k, v) in &built.facts {
                            ui.label(RichText::new(*k).size(12.0).color(p.ink_3));
                            ui.add(
                                egui::Label::new(RichText::new(v).size(12.5).color(p.ink)).wrap(),
                            );
                            ui.end_row();
                        }
                    });
            }
            if let Some(at) = view.checked_at {
                ui.label(
                    RichText::new(format!("Checked {}.", format_hms(at, zone)))
                        .size(12.0)
                        .color(p.ink_3),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if built.copy
                    && widgets::button(ui, theme, "Copy the rule", None, Tone::Plain, None)
                        .clicked()
                {
                    ui.ctx().copy_text(PROXY_RULE.to_owned());
                }
                let busy = view.checking.then_some("Checking");
                let label = if view.status.is_none() && view.error.is_none() {
                    "Check"
                } else {
                    "Check again"
                };
                if widgets::button(ui, theme, label, None, Tone::Plain, busy).clicked() {
                    actions.push(Action::CostCheck(context.id.clone()));
                }
            });
        });
}

/// The Cost source row, under the Metrics source row.
pub(super) fn show(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    current: &ContextMetrics,
    actions: &mut Vec<Action>,
) {
    let theme = view.theme;
    let kept = view
        .cost
        .iter()
        .find(|(id, _)| id == &current.id)
        .map_or_default(|(_, v)| v.clone());
    if kept.checking {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let built = build(&current.name, &kept);
    row(
        ui,
        theme,
        "Cost source",
        "OpenCost, asked through the API server's service proxy like the metrics source. Read \
         only: nothing is installed or changed. The Cost screen under Insights shows what it \
         returns.",
        |ui| card(ui, theme, &built, &kept, view.zone, current, actions),
    );
}
