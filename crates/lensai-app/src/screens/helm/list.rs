//! The releases table (`SCREENS.helm` in `design/mock/index.html`): Release, Namespace, Chart,
//! App version, Revision, Status and Updated, in the engine's order (namespace, name; rule A7),
//! virtualised by the shared table (rule D10). A release whose Secret did not decode is listed
//! after the rows from its name only, with "unknown" for everything the Secret would have said.

use crate::screens::pill::{PillTone, pill};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use crate::shell::matches_any;
use crate::theme;
use egui::{RichText, Ui};
use lensai_core::{ReleaseList, ReleaseRow, UnreadableRelease, age_since};

const RELEASE: usize = 0;
const NAMESPACE: usize = 1;
const CHART: usize = 2;
const APP_VERSION: usize = 3;
const REVISION: usize = 4;
const STATUS: usize = 5;
const UPDATED: usize = 6;

pub(super) fn columns() -> Vec<Column> {
    let fixed = |title, width, right, optional| Column {
        title,
        width: Some(width),
        min_width: 120.0,
        right,
        enabled: true,
        optional,
    };
    vec![
        Column {
            title: "Release",
            width: None,
            min_width: 140.0,
            right: false,
            enabled: true,
            optional: false,
        },
        fixed("Namespace", 100.0, false, true),
        fixed("Chart", 190.0, false, false),
        fixed("App version", 100.0, false, true),
        fixed("Revision", 80.0, true, false),
        fixed("Status", 210.0, false, false),
        fixed("Updated", 90.0, false, true),
    ]
}

/// The rows the header filter lets through: readable releases, then unreadable ones.
#[derive(Debug, Clone, Default)]
pub(super) struct Shown<'a> {
    /// Readable releases, in the engine's order.
    pub(super) rows: Vec<&'a ReleaseRow>,
    /// Releases whose Secret did not decode, in the engine's order.
    pub(super) unreadable: Vec<&'a UnreadableRelease>,
}

impl<'a> Shown<'a> {
    /// The releases of `list` whose name, chart or (while the list spans namespaces) namespace
    /// contains `filter`, ignoring case (the mock's `lfAny(r.name, r.chart, r.ns)`). An
    /// unreadable release has no chart to match: only its name and namespace are (the mock's
    /// `lfAny("legacy-batch", "batch")`), so the "unknown" it shows is never matched.
    pub(super) fn of(list: &'a ReleaseList, filter: &str, by_namespace: bool) -> Self {
        let namespace = |ns: &'a str| by_namespace.then_some(ns);
        Self {
            rows: list
                .rows
                .iter()
                .filter(|r| {
                    let chart = r.chart_label();
                    let fields = [
                        Some(r.name.as_str()),
                        chart.as_deref(),
                        namespace(&r.namespace),
                    ];
                    matches_any(filter, fields.into_iter().flatten())
                })
                .collect(),
            unreadable: list
                .unreadable
                .iter()
                .filter(|u| {
                    let fields = [Some(u.name.as_str()), namespace(&u.namespace)];
                    matches_any(filter, fields.into_iter().flatten())
                })
                .collect(),
        }
    }

    /// How many rows are shown, readable or not (the "N" of "N of M").
    pub(super) fn len(&self) -> usize {
        self.rows.len() + self.unreadable.len()
    }

    /// Whether the filter hid every row.
    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// What the user did to the table in one frame: rows are indexes into [`Shown::rows`].
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Picked {
    /// A row was clicked once: its pane opens beside the list.
    pub(super) clicked: Option<usize>,
    /// A row was double clicked: its pane expands.
    pub(super) opened: Option<usize>,
}

/// Draws the table of the rows shown. The unreadable rows come after the readable ones and
/// cannot be selected: there is nothing to read of them. `narrowed` is a list beside a side pane
/// (the mock's `.split .t .opt`).
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    list: &Shown<'_>,
    current: Option<&ReleaseRow>,
    narrowed: bool,
) -> Picked {
    let mut columns = columns();
    if narrowed {
        table::drop_optional(&mut columns);
    }
    let spec = TableSpec {
        id: "helm-table",
        columns: &columns,
        // The engine's order; no header sorts, so no arrow (an index no column has).
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: list.rows.len() + list.unreadable.len(),
    };
    let p = ctx.theme.palette;
    let unknown = |ui: &mut Ui| text_cell(ui, RichText::new("unknown").color(p.ink_3));
    let events = table::show(
        ui,
        &ctx.theme,
        &spec,
        &|row| {
            list.rows
                .get(row)
                .zip(current)
                .is_some_and(|(r, c)| r.namespace == c.namespace && r.name == c.name)
        },
        &mut |ui, row, col| {
            if let Some(r) = list.rows.get(row) {
                row_cell(ui, ctx, r, col);
                return;
            }
            let Some(u) = row
                .checked_sub(list.rows.len())
                .and_then(|i| list.unreadable.get(i))
            else {
                return;
            };
            match col {
                RELEASE => text_cell(
                    ui,
                    RichText::new(&u.name)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                ),
                NAMESPACE => text_cell(ui, RichText::new(&u.namespace).color(p.ink)),
                REVISION => match u.revision {
                    Some(n) => text_cell(ui, RichText::new(n.to_string()).color(p.ink)),
                    None => unknown(ui),
                },
                STATUS => {
                    pill(ui, &p, PillTone::Warn, "Could not be read").on_hover_text(&u.reason);
                }
                CHART | APP_VERSION | UPDATED => unknown(ui),
                _ => {}
            }
        },
    );
    let readable = |row: &usize| *row < list.rows.len();
    Picked {
        clicked: events.row_clicked.filter(readable),
        opened: events.row_double_clicked.filter(readable),
    }
}

/// The index of the row `step` rows from `at` (the first when nothing is at `at`), kept inside
/// the readable rows; `None` when there are none.
pub(super) fn step_index(at: Option<usize>, step: i32, len: usize) -> Option<usize> {
    crate::screens::crds::step_index(at, step, len)
}

/// One cell of a readable row. A field Helm did not store is "unknown", never blank (rule A1).
fn row_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &ReleaseRow, col: usize) {
    let p = ctx.theme.palette;
    let or_unknown = |ui: &mut Ui, text: Option<String>| match text {
        Some(text) => text_cell(ui, RichText::new(text).color(p.ink)),
        None => text_cell(ui, RichText::new("unknown").color(p.ink_3)),
    };
    match col {
        RELEASE => {
            text_cell_response(
                ui,
                RichText::new(&row.name)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            )
            .on_hover_text(&row.name);
        }
        NAMESPACE => text_cell(ui, RichText::new(&row.namespace).color(p.ink)),
        CHART => or_unknown(ui, row.chart_label()),
        APP_VERSION => or_unknown(ui, row.app_version.clone()),
        REVISION => text_cell(ui, RichText::new(row.revision.to_string()).color(p.ink)),
        STATUS => {
            ui.horizontal(|ui| {
                pill(ui, &p, PillTone::of(row.status.tone()), row.status.label());
                // The engine counted the pods (rule C5): the badge appears for a number above
                // zero, and an unread count (`None`) draws nothing, as the mock's badge-less rows.
                if row.pods_failing.is_some_and(|n| n > 0) {
                    pill(ui, &p, PillTone::Bad, "pods failing");
                }
            });
        }
        UPDATED => match row.updated {
            Some(at) => text_cell(
                ui,
                RichText::new(format!("{} ago", age_since(at, ctx.view.now))).color(p.ink_3),
            ),
            None => text_cell(ui, RichText::new("unknown").color(p.ink_3)),
        },
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    //! provenance: derived from `design/mock/NOTES.md` at 15fb0ad, "List filter on Argo CD, Flux,
    //! Secrets and Helm (Wave 15)": Helm matches release name, chart and namespace; an unreadable
    //! release matches on its name and namespace only; in the app the list follows the namespace
    //! scope, and the Wave 14 rule holds (the namespace is matched only while the list spans more
    //! than one namespace). The rows are fictional.
    use super::Shown;
    use lensai_core::{ReleaseList, ReleaseRow, ReleaseStatus, UnreadableRelease};

    fn list() -> ReleaseList {
        ReleaseList {
            rows: vec![ReleaseRow {
                name: "relay".to_owned(),
                namespace: "monitoring".to_owned(),
                revision: 6,
                status: ReleaseStatus::Deployed,
                chart: Some("metrics-relay".to_owned()),
                chart_version: Some("0.8.4".to_owned()),
                app_version: Some("0.8.4".to_owned()),
                updated: None,
                pods_failing: None,
            }],
            unreadable: vec![UnreadableRelease {
                namespace: "batch".to_owned(),
                name: "nightly-report".to_owned(),
                revision: Some(2),
                reason: "the release Secret did not decode".to_owned(),
            }],
        }
    }

    fn names(shown: &Shown<'_>) -> Vec<String> {
        shown
            .rows
            .iter()
            .map(|r| r.name.clone())
            .chain(shown.unreadable.iter().map(|u| u.name.clone()))
            .collect()
    }

    #[test]
    fn name_and_chart_match_in_any_scope() {
        let list = list();
        for by_namespace in [true, false] {
            assert_eq!(names(&Shown::of(&list, "RELAY", by_namespace)), ["relay"]);
            assert_eq!(names(&Shown::of(&list, "0.8.4", by_namespace)), ["relay"]);
            assert_eq!(
                names(&Shown::of(&list, "nightly", by_namespace)),
                ["nightly-report"]
            );
        }
    }

    #[test]
    fn the_namespace_matches_only_while_the_list_spans_namespaces() {
        let list = list();
        assert_eq!(names(&Shown::of(&list, "monitoring", true)), ["relay"]);
        assert!(Shown::of(&list, "monitoring", false).is_empty());
        assert_eq!(names(&Shown::of(&list, "batch", true)), ["nightly-report"]);
        assert!(Shown::of(&list, "batch", false).is_empty());
    }

    #[test]
    fn an_unreadable_release_counts_and_its_unknown_fields_never_match() {
        let list = list();
        assert_eq!(Shown::of(&list, "", true).len(), 2);
        assert!(Shown::of(&list, "unknown", true).is_empty());
        assert!(Shown::of(&list, "decode", true).is_empty());
    }
}
