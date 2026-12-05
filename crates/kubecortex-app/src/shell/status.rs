//! What a context's health words and colour say (the switcher's rows; the cluster rail's ring
//! until Wave 28), worked out in one place from a query result.
//!
//! The ring only shows what the app last saw (mock: `design/mock/NOTES.md`, "The cluster rail is
//! labelled"). The UI never derives it from cluster state itself (rule C5): the app passes the
//! result of the context's watch through [`rail_status`] and hands the answer to the shell.

use super::ContextView;
use super::freshness::LineKind;
use super::time::{ClockZone, format_hms};
use crate::theme::Palette;
use egui::{
    FontId, Id, Popup, PopupCloseBehavior, Response, RichText, Sense, Ui, Vec2, WidgetInfo,
    WidgetType,
};
use kubecortex_core::{Freshness, QueryErrorKind, QueryResult};
use std::time::SystemTime;

/// The colour of a context's health ring (`.ring-av.ok|bad|warn|none` in the mock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailHealth {
    /// Green: a live watch.
    Ok,
    /// Red: failing or disconnected.
    Bad,
    /// Amber: stale, a snapshot, or signed out.
    Warn,
    /// Grey, no fill: the app has not opened this context, has not heard back yet, or paused its
    /// watches.
    NotOpened,
}

/// A ring colour with the words for the tooltip and accessible name (`kind-dev: not opened`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailStatus {
    /// The ring colour.
    pub health: RailHealth,
    /// What the ring says, in words ("live", "stale", "signed out").
    pub note: String,
}

impl RailStatus {
    /// The status of a context nothing has been heard from.
    pub fn not_opened() -> Self {
        Self {
            health: RailHealth::NotOpened,
            note: "not opened".to_owned(),
        }
    }
}

impl RailStatus {
    /// The status of a context whose watches stopped at `time` (paused, Wave 21 X5). The words say
    /// what was seen and when, never "live", and the ring is the unfilled grey one: no colour of a
    /// watch that no longer runs reads as the state now (rule A2).
    #[must_use]
    pub fn paused_at(&self, time: SystemTime, zone: ClockZone) -> Self {
        match self.health {
            RailHealth::NotOpened => self.clone(),
            RailHealth::Ok | RailHealth::Bad | RailHealth::Warn => Self {
                health: RailHealth::NotOpened,
                note: format!("last seen {} at {}", self.note, format_hms(time, zone)),
            },
        }
    }
}

/// Maps the latest result of a context's watch to its ring (rule A2: only a live watch is green).
///
/// - no result yet (not opened, or connecting): [`RailHealth::NotOpened`]
/// - live: `Ok`; stale or snapshot: `Warn`
/// - `AuthExpired`: `Warn`, "signed out"; every other error kind: `Bad`
/// - `Unsupported`: `Warn`, because the app cannot tell, and green or red would claim to.
pub fn rail_status<T>(result: Option<&QueryResult<T>>) -> RailStatus {
    let (health, note) = match result {
        None => return RailStatus::not_opened(),
        Some(QueryResult::Value(snapshot)) => match snapshot.freshness {
            Freshness::Live => (RailHealth::Ok, "live".to_owned()),
            Freshness::Stale { .. } => (RailHealth::Warn, "stale".to_owned()),
            Freshness::Snapshot { .. } => (RailHealth::Warn, "snapshot".to_owned()),
        },
        Some(QueryResult::Unsupported { .. }) => (RailHealth::Warn, "not supported".to_owned()),
        Some(QueryResult::Error(error)) => match error.kind {
            QueryErrorKind::AuthExpired => (RailHealth::Warn, "signed out".to_owned()),
            QueryErrorKind::Unsupported => (RailHealth::Warn, "not supported".to_owned()),
            QueryErrorKind::Forbidden
            | QueryErrorKind::NotServed
            | QueryErrorKind::ConnectionFailed
            | QueryErrorKind::BadKubeconfig
            | QueryErrorKind::Conflict
            | QueryErrorKind::Refused
            | QueryErrorKind::Other => (RailHealth::Bad, error.kind.to_string()),
        },
    };
    RailStatus { health, note }
}

/// The status bar's connection word (the mock's `renderStatus`: "Live", "Stale since 14:02:10",
/// "Snapshot 14:05:22", "Disconnected", "Signed out") and the line state that colours its dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusWord {
    /// The word or words drawn on the button.
    pub text: String,
    /// The state, for the dot's colour and whether Reconnect is offered.
    pub kind: LineKind,
}

impl StatusWord {
    /// Whether the button offers Reconnect: the watch dropped, or the request failed (UXR-F3).
    pub fn offers_reconnect(&self) -> bool {
        match self.kind {
            LineKind::Stale | LineKind::Down | LineKind::ConnectingSlow => true,
            LineKind::Live
            | LineKind::Part
            | LineKind::Snapshot
            | LineKind::Unsupported
            | LineKind::Connecting
            | LineKind::Rereading => false,
        }
    }
}

/// The status bar's word for the open context's watch result (`None` is connecting).
pub fn status_word<T>(result: Option<&QueryResult<T>>, zone: ClockZone) -> StatusWord {
    let (text, kind) = match result {
        None => ("Connecting".to_owned(), LineKind::Connecting),
        Some(QueryResult::Value(snapshot)) => match snapshot.freshness {
            Freshness::Live => ("Live".to_owned(), LineKind::Live),
            Freshness::Stale { since } => (
                format!("Stale since {}", format_hms(since, zone)),
                LineKind::Stale,
            ),
            Freshness::Snapshot { at } => (
                format!("Snapshot {}", format_hms(at, zone)),
                LineKind::Snapshot,
            ),
        },
        Some(QueryResult::Unsupported { .. }) => {
            ("Not supported".to_owned(), LineKind::Unsupported)
        }
        Some(QueryResult::Error(error)) => (error_word(error.kind).to_owned(), LineKind::Down),
    };
    StatusWord { text, kind }
}

fn error_word(kind: QueryErrorKind) -> &'static str {
    match kind {
        QueryErrorKind::AuthExpired => "Signed out",
        QueryErrorKind::ConnectionFailed => "Disconnected",
        QueryErrorKind::Forbidden => "Forbidden",
        QueryErrorKind::NotServed => "Not served",
        QueryErrorKind::BadKubeconfig => "Kubeconfig entry unusable",
        QueryErrorKind::Conflict => "Changed since shown",
        QueryErrorKind::Refused => "Refused",
        QueryErrorKind::Unsupported => "Not supported",
        QueryErrorKind::Other => "Request failed",
    }
}

/// What the status bar's right side asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusAction {
    /// Reconnect was clicked in the connection details: restart the open context's watches.
    Reconnect,
}

/// Draws the status bar's right side, right to left: the connection word as a button that opens
/// the connection details (UXR-F3), the context's display name cut to 32 characters with the full
/// name on hover (UXR-C1), and the namespace scope (its names on hover when
/// it is a number). Returns what was clicked.
pub fn status_right(
    ui: &mut Ui,
    p: &Palette,
    (scope, scope_names): (&str, &str),
    context: Option<&ContextView>,
    word: Option<&StatusWord>,
) -> Option<StatusAction> {
    let mut action = None;
    if let (Some(c), Some(word)) = (context, word) {
        action = connection_button(ui, p, c, word);
    }
    if let Some(c) = context {
        let name = c.name_cut(super::CONTEXT_CHIP_CHARS);
        status_label(ui, p, &name).on_hover_text(c.name_tip());
    }
    if context.is_some() {
        let label = status_label(ui, p, scope);
        if scope != scope_names {
            label.on_hover_text(scope_names);
        }
    }
    action
}

fn status_label(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(12.0), p.ink_3);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, p.ink_3);
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("Status: {text}")));
    response
}

fn dot_color(p: &Palette, kind: LineKind) -> egui::Color32 {
    match kind {
        LineKind::Live => p.ok,
        LineKind::Stale | LineKind::Part | LineKind::ConnectingSlow => p.warn,
        LineKind::Down => p.bad,
        LineKind::Snapshot | LineKind::Unsupported | LineKind::Connecting | LineKind::Rereading => {
            p.ink_3
        }
    }
}

/// The connection word as a button (`.status .live` in the mock, `data-act="connstatus"`). It
/// opens a popup with the context's full name and server, and Reconnect when it is offered.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn connection_button(
    ui: &mut Ui,
    p: &Palette,
    c: &ContextView,
    word: &StatusWord,
) -> Option<StatusAction> {
    let galley =
        ui.painter()
            .layout_no_wrap(word.text.clone(), FontId::proportional(12.0), p.ink_3);
    let size = Vec2::new(galley.size().x + 21.0, galley.size().y + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 4, p.sheet_3);
    }
    let dot = egui::pos2(rect.left() + 7.5, rect.center().y);
    ui.painter()
        .circle_filled(dot, 3.5, dot_color(p, word.kind));
    let text_pos = egui::pos2(rect.left() + 17.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, p.ink_3);
    let tip = if word.offers_reconnect() {
        "Connection details, Reconnect"
    } else {
        "Connection details"
    };
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            true,
            format!("Connection: {}", word.text),
        )
    });
    let response = response.on_hover_text(tip);
    let mut action = None;
    Popup::from_toggle_button_response(&response)
        .id(Id::new("status-connection"))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_max_width(340.0);
            ui.label(RichText::new(&c.name).strong().color(p.ink));
            ui.label(RichText::new(&c.full).monospace().size(11.0).color(p.ink_3));
            ui.label(RichText::new(&c.server_host).size(12.0).color(p.ink_3));
            ui.label(
                RichText::new(&word.text)
                    .size(12.0)
                    .color(dot_color(p, word.kind)),
            );
            if word.offers_reconnect() && ui.button("Reconnect").clicked() {
                action = Some(StatusAction::Reconnect);
                Popup::close_id(ui.ctx(), Id::new("status-connection"));
            }
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, QueryError, ResultScope, Snapshot, Target};
    use std::time::{Duration, UNIX_EPOCH};

    fn value(freshness: Freshness) -> QueryResult<Vec<u8>> {
        QueryResult::Value(Snapshot {
            value: Vec::new(),
            freshness,
            scope: ResultScope::Complete,
        })
    }

    fn error(kind: QueryErrorKind) -> QueryResult<Vec<u8>> {
        QueryResult::Error(QueryError {
            kind,
            target: Target {
                context: ContextId("edge-lab".to_owned()),
                namespace: None,
                kind: "Namespace".to_owned(),
                name: None,
            },
            message: "example".to_owned(),
        })
    }

    // provenance: derived from design/mock/index.html (contract, F5: "green live or healthy, red
    // failing or disconnected, amber stale or signed out, grey when not opened") and rule A2.
    #[test]
    fn live_is_green_and_stale_or_snapshot_is_amber() {
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        assert_eq!(
            rail_status(Some(&value(Freshness::Live))).health,
            RailHealth::Ok
        );
        assert_eq!(
            rail_status(Some(&value(Freshness::Stale { since: t }))).health,
            RailHealth::Warn
        );
        assert_eq!(
            rail_status(Some(&value(Freshness::Snapshot { at: t }))).health,
            RailHealth::Warn
        );
    }

    #[test]
    fn signed_out_is_amber_and_other_errors_are_red() {
        let signed_out = rail_status(Some(&error(QueryErrorKind::AuthExpired)));
        assert_eq!(signed_out.health, RailHealth::Warn);
        assert_eq!(signed_out.note, "signed out");
        for kind in [
            QueryErrorKind::Forbidden,
            QueryErrorKind::NotServed,
            QueryErrorKind::ConnectionFailed,
            QueryErrorKind::BadKubeconfig,
            QueryErrorKind::Other,
        ] {
            assert_eq!(rail_status(Some(&error(kind))).health, RailHealth::Bad);
        }
    }

    #[test]
    fn no_result_is_not_opened_and_unsupported_is_never_green_or_red() {
        let none: Option<&QueryResult<Vec<u8>>> = None;
        assert_eq!(rail_status(none), RailStatus::not_opened());
        let unsupported = QueryResult::<Vec<u8>>::Unsupported {
            reason: "no".to_owned(),
        };
        assert_eq!(rail_status(Some(&unsupported)).health, RailHealth::Warn);
    }

    // derived: the mock's `renderStatus`: `{live:"Live", stale:"Stale since 14:02:10",
    // snapshot:"Snapshot 14:05:22", down:"Disconnected"}`, "Signed out" for an expired session, and
    // its title "Connection details, Reconnect" only when stale or down (UXR-F3). 1_000_000_000 s
    // after the epoch is 01:46:40 UTC (hand-derived: 1e9 mod 86400 = 6400 s = 1 h 46 m 40 s).
    #[test]
    fn the_status_word_follows_the_mock_and_offers_reconnect_when_stale_or_down() {
        let t = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let word = |r: Option<&QueryResult<Vec<u8>>>| status_word(r, ClockZone::Utc);
        let live = word(Some(&value(Freshness::Live)));
        assert_eq!(live.text, "Live");
        assert!(!live.offers_reconnect());
        let stale = word(Some(&value(Freshness::Stale { since: t })));
        assert_eq!(stale.text, "Stale since 01:46:40");
        assert!(stale.offers_reconnect());
        let snap = word(Some(&value(Freshness::Snapshot { at: t })));
        assert_eq!(snap.text, "Snapshot 01:46:40");
        assert!(!snap.offers_reconnect());
        let down = word(Some(&error(QueryErrorKind::ConnectionFailed)));
        assert_eq!(down.text, "Disconnected");
        assert!(down.offers_reconnect());
        assert_eq!(
            word(Some(&error(QueryErrorKind::AuthExpired))).text,
            "Signed out"
        );
        assert_eq!(word(None).text, "Connecting");
    }
}
