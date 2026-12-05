//! The namespaces in scope as the field shows them (Wave 23, Z1): the first by name, the rest as
//! "+2". One that differs (no access, connecting, stale) makes its token amber and is named with
//! the reason in the tooltip.

use super::{Parts, SPACE, TEXT_MIN, TOKEN_COMPACT, TOKEN_MAX, TOKEN_MIN, stash_pick, toggle};
use crate::shell::parts::odd_now;
use crate::shell::{bar, fit};
use egui::{
    Color32, Context, CornerRadius, FontId, Frame, Margin, RichText, Sense, Stroke, Ui, WidgetInfo,
    WidgetType,
};
use egui_phosphor::regular::{FOLDER_SIMPLE, X};
use kubecortex_core::NamespaceScope;

/// What is left and right of the number in "+2".
const MORE_PADDING: f32 = 8.0;
const MORE_HEIGHT: f32 = 20.0;

/// `name`, with how it differs: "payments (no access)".
fn say(ctx: &Context, name: &str) -> String {
    odd_now(ctx, name).map_or_else(
        || name.to_owned(),
        |odd| format!("{name} ({})", odd.words()),
    )
}

impl Parts<'_> {
    /// The namespaces after the first.
    fn rest(&self) -> &[String] {
        self.scope
            .and_then(|s| s.names().split_first())
            .map_or(&[], |(_, rest)| rest)
    }

    /// The name the first token shows.
    fn first(&self) -> &str {
        self.scope
            .and_then(|s| s.names().first())
            .map_or("All namespaces", String::as_str)
    }

    /// What else is left of the text: the token's padding (and its x and folder), "+2", the icon,
    /// the spaces between them and the field's own margins.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn around_token(&self, ui: &Ui) -> f32 {
        let token = match self.scope {
            Some(NamespaceScope::One(_) | NamespaceScope::Several(_)) => 50.0,
            Some(NamespaceScope::All) => 16.0,
            None => 0.0,
        };
        let more = if self.rest().is_empty() {
            0.0
        } else {
            SPACE + 2.0 * MORE_PADDING + self.width(ui, &format!("+{}", self.rest().len()))
        };
        token + more + 14.0 + 3.0 * SPACE + 20.0
    }

    fn width(&self, ui: &Ui, words: &str) -> f32 {
        let ink = self.theme.palette.ink;
        ui.painter()
            .layout_no_wrap(words.to_owned(), FontId::proportional(12.0), ink)
            .size()
            .x
    }

    /// How wide the namespace's name is drawn in its token.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn token_width(&self, ui: &Ui) -> f32 {
        if self.scope.is_none() {
            return 0.0;
        }
        let widest = if bar::compact(ui.ctx()) {
            TOKEN_COMPACT
        } else {
            TOKEN_MAX
        };
        let free = self.room - ui.min_rect().width() - self.around_token(ui) - TEXT_MIN;
        self.width(ui, self.first())
            .min(widest)
            .min(free.max(TOKEN_MIN))
    }

    /// The first token: "All namespaces", or a namespace with its x. A name too long for its
    /// `width` is cut in the middle and whole in the tooltip.
    pub(super) fn token(&self, ui: &mut Ui, width: f32) {
        let Some(scope) = self.scope else {
            return;
        };
        let p = &self.theme.palette;
        let label = self.first();
        let radius = CornerRadius::same(self.theme.radii.pill);
        let font = FontId::proportional(12.0);
        let shown = fit::mid_fit(ui.painter(), label, &font, width.ceil());
        let name = format!("Namespace scope: {label}");
        let tip = format!("{}\nNamespace scope (N)", say(ui.ctx(), label));
        let response = match scope {
            NamespaceScope::All => ui.add(
                egui::Button::new(RichText::new(shown).size(12.0).color(p.ink_2))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.0, p.line_2))
                    .corner_radius(radius),
            ),
            NamespaceScope::One(_) | NamespaceScope::Several(_) => {
                let odd = odd_now(ui.ctx(), label).is_some();
                let (fill, ink, soft) = if odd {
                    (p.warn_soft, p.warn, p.warn)
                } else {
                    (p.sheet_3, p.ink, p.ink_3)
                };
                let inner = Frame::new()
                    .fill(fill)
                    .corner_radius(radius)
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.remove(ui, scope, label);
                        let body = ui.add(
                            egui::Label::new(RichText::new(shown).size(12.0).color(ink))
                                .selectable(false)
                                .sense(Sense::click()),
                        );
                        ui.label(RichText::new(FOLDER_SIMPLE).size(12.0).color(soft));
                        body
                    });
                inner.inner
            }
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        if response.on_hover_text(tip).clicked() {
            toggle(ui.ctx(), self.open);
        }
    }

    /// The x of a namespace: it alone leaves the scope.
    fn remove(&self, ui: &mut Ui, scope: &NamespaceScope, namespace: &str) {
        let x = RichText::new(X).size(12.0).color(self.theme.palette.ink_3);
        let remove = ui
            .add(egui::Button::new(x).frame(false))
            .on_hover_text("Remove from the scope");
        let name = format!("Remove {namespace} from the scope");
        remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        if remove.clicked() {
            stash_pick(ui.ctx(), scope.without(namespace));
        }
    }

    /// "+2": the other namespaces in scope, which the tooltip names. Opens the list.
    pub(super) fn more(&self, ui: &mut Ui) {
        let rest = self.rest();
        if rest.is_empty() {
            return;
        }
        let p = &self.theme.palette;
        let odd = rest.iter().any(|n| odd_now(ui.ctx(), n).is_some());
        let (fill, ink) = if odd {
            (p.warn_soft, p.warn)
        } else {
            (p.sheet_3, p.ink_2)
        };
        let names: Vec<String> = rest.iter().map(|n| say(ui.ctx(), n)).collect();
        let names = names.join(", ");
        let words = RichText::new(format!("+{}", rest.len()))
            .size(12.0)
            .color(ink);
        let more = ui.add(
            egui::Button::new(words)
                .fill(fill)
                .stroke(Stroke::NONE)
                .min_size(egui::vec2(0.0, MORE_HEIGHT))
                .corner_radius(CornerRadius::same(self.theme.radii.pill)),
        );
        more.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("And {names}")));
        if more.on_hover_text(names).clicked() {
            toggle(ui.ctx(), self.open);
        }
    }
}
