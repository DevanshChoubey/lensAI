//! How the pod detail is laid out: as a full page, or as the content of a side pane
//! ([`crate::screens::side_pane`]) beside the Pods list.

use super::{DetailTab, DetailView, PodDetailEvent, PodDetailScreen, body, overview, yaml};
use egui::{Frame, Margin, ScrollArea, Ui};
use lens_api::Api;

/// The inset and widest content of a layout.
#[derive(Debug, Clone, Copy)]
pub(super) struct Page {
    /// Inset on each side.
    pub(super) margin: i8,
    /// The widest the content draws.
    pub(super) max_width: f32,
    /// Whether the page has its own crumb and title (a pane's header row has them).
    title: bool,
    /// Space above the first line.
    top: f32,
}

impl Page {
    /// The full page: the mock's `max-width:900px` column inset 24.
    pub(super) const PAGE: Self = Self {
        margin: 24,
        max_width: 900.0,
        title: true,
        top: 18.0,
    };
    /// A side pane's content: as wide as the pane, inset 16 (`.dhead{padding:16px}`).
    pub(super) const PANE: Self = Self {
        margin: 16,
        max_width: f32::INFINITY,
        title: false,
        top: 0.0,
    };
}

impl PodDetailScreen {
    /// Draws the screen into `ui` in `page`'s layout and returns what the user asked for.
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
        Frame::new()
            .inner_margin(Margin::symmetric(page.margin, 0))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(page.max_width));
                if page.title {
                    self.title(ui, view, context, &mut events);
                    ui.add_space(8.0);
                }
                if self.snapshot_line(ui, view) {
                    self.refresh(api);
                }
                ui.add_space(10.0);
                self.head(ui, view, context, &mut events);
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
                            overview::show(ui, view, context, &self.pod, &mut events);
                        });
                    });
            }
            DetailTab::Yaml => body(ui, page, |ui| {
                if yaml::show(ui, view, context, &self.yaml, &self.yaml_lines) {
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
