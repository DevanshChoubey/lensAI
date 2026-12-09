//! How the pod detail is laid out: as a full page, or as the content of a side pane
//! ([`crate::screens::side_pane`]) beside the Pods list.

use super::{
    DetailTab, DetailView, PodDetailEvent, PodDetailScreen, body, metrics_tab, overview, yaml,
};
use egui::{Button, Frame, Margin, Rect, RichText, ScrollArea, Ui, WidgetInfo, WidgetType};
use kubecortex_api::Api;

/// The inset and widest content of a layout.
#[derive(Debug, Clone, Copy)]
pub(super) struct Page {
    /// Inset on each side.
    pub(super) margin: i8,
    /// The widest the content draws.
    pub(super) max_width: f32,
    /// Space above the first line.
    top: f32,
    /// A side pane beside the list (the narrow layout of Wave 19, U7): the actions fold into
    /// More, and the header has the back link when the pane covers the list.
    pub(super) narrow: bool,
}

impl Page {
    /// The expanded pane: the mock's `.expanded-page .in{max-width:900px}` column inset 24, with
    /// the same head as the pane (the pane's header row above it has the kind and the buttons).
    pub(super) const PAGE: Self = Self {
        margin: 24,
        max_width: 900.0,
        top: 0.0,
        narrow: false,
    };
    /// A side pane's content: as wide as the pane, inset 16 (`.dhead{padding:16px}`).
    pub(super) const PANE: Self = Self {
        margin: 16,
        max_width: f32::INFINITY,
        top: 0.0,
        narrow: true,
    };
}

impl PodDetailScreen {
    /// "← Pods (15)" in the pane's header row, at its left, when the pane covers the list
    /// (Wave 19, U20): a way back that says where it goes. The count is left out unless the app
    /// told the pane (`set_list_count`).
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn back_link(&self, ui: &mut Ui, view: &DetailView<'_>, events: &mut Vec<PodDetailEvent>) {
        let p = view.theme.palette;
        let words = self
            .list_count
            .map_or_else(|| "Pods".to_owned(), |n| format!("Pods ({n})"));
        // The header row is the strip above the content (`side_pane::BAR_HEIGHT`).
        let bar = crate::screens::side_pane::bar_rect(ui);
        let rect = Rect::from_min_size(
            bar.min + egui::vec2(8.0, 0.0),
            egui::vec2(bar.width() - 120.0, bar.height()),
        );
        let text = RichText::new(format!("{}  {words}", egui_phosphor::regular::ARROW_LEFT))
            .size(12.5)
            .color(p.ink_2);
        let response = ui
            .put(rect, Button::new(text).frame(false))
            .on_hover_text("Back to the list (Esc)");
        response.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("Back to {words}"))
        });
        if response.clicked() {
            events.push(PodDetailEvent::Close);
        }
    }

    /// Draws the screen into `ui` in `page`'s layout and returns what the user asked for.
    #[expect(
        clippy::too_many_lines,
        reason = "the page or pane layout in drawing order"
    )]
    pub(super) fn show_in(
        &mut self,
        ui: &mut Ui,
        view: &DetailView<'_>,
        api: &Api,
        page: Page,
    ) -> Vec<PodDetailEvent> {
        self.page = page;
        self.poll();
        let mut events = Vec::new();
        // The keys (Esc, L, Y) are rows of the keymap table; this screen only says what they do.
        for action in crate::keymap::take(ui.ctx(), &[crate::keymap::Scope::PodDetail]) {
            self.key(action, &mut events);
        }
        let theme = view.theme;
        let context = view.context.map_or("this context", |c| c.name.as_str());
        ui.add_space(page.top);
        if page.narrow && crate::screens::side_pane::covers_list(ui.ctx()) {
            self.back_link(ui, view, &mut events);
        }
        Frame::new()
            .inner_margin(Margin::symmetric(page.margin, 0))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(page.max_width));
                if self.snapshot_line(ui, view) {
                    self.refresh(api, view.now);
                    crate::screens::object_details::read_again(ui.ctx());
                }
                ui.add_space(10.0);
                self.head(ui, view, context, api, &mut events);
                self.tab_bar(ui, &theme);
            });
        self.drop_logs_unless_shown();
        match self.tab {
            // The scroll area spans the content slot, so its bar sits at the slot's right edge
            // and not in the middle of the page; the content keeps its own maximum width.
            DetailTab::Overview => {
                ScrollArea::vertical()
                    .id_salt("pod-detail-overview")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        body(ui, page, |ui| {
                            overview::show(
                                ui,
                                view,
                                (context, self.pod_asked),
                                (&self.pod, &self.target, api),
                                &mut events,
                            );
                        });
                    });
            }
            DetailTab::Metrics => {
                ScrollArea::vertical()
                    .id_salt("pod-detail-metrics")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        body(ui, page, |ui| {
                            let input = metrics_tab::TabInput {
                                view,
                                api,
                                target: &self.target,
                                pod: &self.pod,
                                context,
                            };
                            self.metrics.show(ui, &input, &mut events);
                        });
                    });
            }
            DetailTab::History => body(ui, page, |ui| {
                crate::screens::history_tab::show(ui, (&view.theme, view.zone), api, &self.target);
            }),
            DetailTab::Yaml => body(ui, page, |ui| {
                if yaml::show(
                    ui,
                    view,
                    (context, self.yaml_asked),
                    &self.yaml,
                    &self.yaml_lines,
                ) {
                    events.push(PodDetailEvent::Edit(self.target.clone()));
                }
            }),
            DetailTab::Events => body(ui, page, |ui| {
                super::events::show(
                    ui,
                    view,
                    context,
                    &self.events,
                    &self.target,
                    self.events_since,
                );
            }),
            DetailTab::Logs => self.show_logs(ui, view, context, api),
        }
        events
    }
}
