//! The pieces both views share: the broad-access panel, verb chips and the rules table. Every
//! word and every flag is from `kubecortex-core`; these only lay it out (rule C5).

use crate::screens::checks_ui::{LineTone, line, note, panel};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Grid, Margin, RichText, Ui};
use kubecortex_core::{Flag, FlagKind, MergedRule, UrlRule};

/// The tone of a flag's chip: `pods/exec` is a warning, the rest are bad (the mock).
fn flag_tone(kind: FlagKind) -> PillTone {
    match kind {
        FlagKind::PodsExec => PillTone::Warn,
        FlagKind::Wildcard
        | FlagKind::SecretsClusterWide
        | FlagKind::EscalateOrBind
        | FlagKind::Impersonate
        | FlagKind::NodesProxy => PillTone::Bad,
    }
}

/// The Broad access panel: one row per flag, or the line saying none was found.
pub(super) fn flags_panel(ui: &mut Ui, theme: &Theme, flags: &[Flag], none_found: &str) {
    let p = theme.palette;
    let icon = egui_phosphor::regular::SHIELD_WARNING;
    if flags.is_empty() {
        panel(
            ui,
            theme,
            (icon, "Broad access"),
            Some((PillTone::Ok, "None found")),
            |ui| {
                ui.add(egui::Label::new(RichText::new(none_found).color(p.ink_2)).wrap());
            },
        );
        return;
    }
    let count = format!("{} found", flags.len());
    panel(
        ui,
        theme,
        (icon, "Broad access"),
        Some((PillTone::Warn, &count)),
        |ui| {
            for f in flags {
                ui.horizontal_wrapped(|ui| {
                    pill(ui, &p, flag_tone(f.kind), &f.title());
                    ui.add(egui::Label::new(RichText::new(f.explanation()).color(p.ink_2)).wrap());
                });
                ui.add_space(2.0);
            }
            note(
                ui,
                theme,
                "Flags describe what the rules allow. They do not say the access is wrong.",
            );
        },
    );
}

/// The verbs as small chips.
pub(super) fn verbs(ui: &mut Ui, theme: &Theme, verbs: &[String]) {
    let p = theme.palette;
    // One row: inside a Grid cell a wrapped layout gets the column's minimum width and breaks
    // each chip a letter per line.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for v in verbs {
            Frame::new()
                .fill(p.sheet_3)
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(5, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new(v).monospace().size(11.5).color(p.ink_2));
                });
        }
    });
}

fn resource_cell(ui: &mut Ui, theme: &Theme, rule: &MergedRule) {
    let p = theme.palette;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if !rule.api_group.is_empty() {
                ui.label(RichText::new(format!("{}/", rule.api_group)).color(p.ink_3));
            }
            let text = if rule.resource == "*" {
                "* (every resource)"
            } else {
                rule.resource.as_str()
            };
            ui.label(
                RichText::new(text)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
        });
        if !rule.names.is_empty() {
            ui.label(
                RichText::new(format!("only {}", rule.names.join(", ")))
                    .size(12.0)
                    .color(p.ink_3),
            );
        }
    });
}

/// The merged rules and, after them, the non-resource URLs. `from` adds the column of the
/// bindings that give each row (only Who has access knows it).
/// The narrowest table that still shows the From column (points).
const FROM_MIN_WIDTH: f32 = 900.0;

pub(super) fn rules_table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    id: &str,
    rules: &[MergedRule],
    urls: &[UrlRule],
    from: bool,
) {
    let (theme, p) = (ctx.theme, ctx.theme.palette);
    // Beside a pane there is no room for From: the mock hides that column there.
    let from = from && ui.available_width() >= FROM_MIN_WIDTH;
    Grid::new(id)
        .num_columns(if from { 4 } else { 3 })
        .spacing([18.0, 8.0])
        .striped(false)
        .show(ui, |ui| {
            for head in ["Resource", "Verbs", "Where"] {
                ui.label(RichText::new(head).size(12.0).color(p.ink_3));
            }
            if from {
                ui.label(RichText::new("From").size(12.0).color(p.ink_3));
            }
            ui.end_row();
            for r in rules {
                resource_cell(ui, &theme, r);
                verbs(ui, &theme, &r.verbs);
                ui.label(RichText::new(r.scope.words()).color(p.ink));
                if from {
                    ui.add(
                        egui::Label::new(
                            RichText::new(r.via.join(", ")).monospace().color(p.ink_3),
                        )
                        .wrap(),
                    );
                }
                ui.end_row();
            }
            for u in urls {
                ui.label(RichText::new(format!("URL {}", u.url)).color(p.ink));
                verbs(ui, &theme, &u.verbs);
                ui.label(RichText::new(u.scope.words()).color(p.ink));
                if from {
                    ui.label(RichText::new(u.via.join(", ")).monospace().color(p.ink_3));
                }
                ui.end_row();
            }
        });
}

/// A compact line with a Details toggle: the detail opens under it, closed by default.
pub(super) fn line_with_details(
    ui: &mut Ui,
    theme: &Theme,
    (tone, icon): (LineTone, &str),
    text: &str,
    details: (&mut bool, impl FnOnce(&mut Ui)),
) {
    line(ui, theme, tone, icon, text);
    let (open, body) = details;
    if ui
        .link(if *open { "Hide details" } else { "Details" })
        .clicked()
    {
        *open = !*open;
    }
    if *open {
        body(ui);
    }
}
