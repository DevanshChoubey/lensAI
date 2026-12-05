//! The results that are not a list of rows, each drawn as itself (rule A1): forbidden, partial,
//! empty, connecting, unsupported and failed. Shared by every list screen. None of them is ever
//! an empty table.
//!
//! Copy and look follow `.notice` and `.empty` in `design/mock/index.html`.

use super::table::{self, Column};
use crate::shell::ContentCtx;
use crate::skeleton;
use crate::theme::{self, Palette, Theme};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};
use kubecortex_core::{QueryError, QueryErrorKind, QueryResult, ResultScope};
use std::time::SystemTime;

/// What a watch's latest result means for the body of a list screen.
#[derive(Debug)]
pub(super) enum Body<'a, T> {
    /// No answer yet.
    Connecting,
    /// Rows to show. `missing` is set when the list is partial and names what is left out.
    Rows {
        /// The rows, in the backend's order.
        rows: &'a [T],
        /// Whether a watch is connected behind them (otherwise they are the last state seen).
        live: bool,
        /// What the list covers, when that is not everything; `None` for a complete list.
        missing: Option<&'a ResultScope>,
    },
    /// RBAC refused the list.
    Forbidden(&'a QueryError),
    /// The request failed for another reason.
    Failed(&'a QueryError),
    /// The backend does not handle this request.
    Unsupported(&'a str),
}

/// Sorts a result into the state to draw.
pub(super) fn classify<T>(result: Option<&QueryResult<Vec<T>>>) -> Body<'_, T> {
    match result {
        None => Body::Connecting,
        Some(QueryResult::Value(snapshot)) => Body::Rows {
            rows: &snapshot.value,
            live: snapshot.freshness.is_live(),
            missing: snapshot.scope.is_partial().then_some(&snapshot.scope),
        },
        Some(QueryResult::Unsupported { reason }) => Body::Unsupported(reason),
        Some(QueryResult::Error(error)) => match error.kind {
            QueryErrorKind::Forbidden => Body::Forbidden(error),
            // Will never work here: said as the unsupported state, with the reason.
            QueryErrorKind::Unsupported => Body::Unsupported(&error.message),
            QueryErrorKind::NotServed
            | QueryErrorKind::ConnectionFailed
            | QueryErrorKind::AuthExpired
            | QueryErrorKind::BadKubeconfig
            | QueryErrorKind::Conflict
            | QueryErrorKind::Refused
            | QueryErrorKind::Other => Body::Failed(error),
        },
    }
}

/// Which colours an icon box and a notice use.
#[derive(Debug, Clone, Copy)]
pub(super) enum Tone {
    Info,
    Warn,
    Bad,
    Quiet,
}

impl Tone {
    /// Ink and soft fill.
    fn colors(self, p: &Palette) -> (Color32, Color32) {
        match self {
            Self::Info => (p.info, p.info_soft),
            Self::Warn => (p.warn, p.warn_soft),
            Self::Bad => (p.bad, p.bad_soft),
            Self::Quiet => (p.ink_3, p.sheet_2),
        }
    }
}

/// The banner above a partial list: which parts are missing, and that rows from there are
/// missing, not empty (`.notice.warn`). Nothing for a list read from several namespaces: the note
/// under the bar names the ones that differ (Wave 23).
pub(super) fn partial_notice(ui: &mut Ui, theme: &Theme, kind: &str, scope: &ResultScope) {
    let missing = match scope {
        ResultScope::Partial { missing } => missing,
        ResultScope::Complete | ResultScope::Namespaces { .. } => return,
    };
    let title = if missing.is_empty() {
        "Partial list: part of what was asked is missing".to_owned()
    } else {
        format!("Partial list: {} could not be read", missing.len())
    };
    warn_banner(ui, theme, &title, |ui| {
        partial_body(ui, theme, kind, missing);
    });
}

/// A warning banner (`.notice.warn`): the warning icon, a bold title and a body the caller draws.
/// For a partial result whose words are not about credentials (the Custom resources screen).
pub(super) fn warn_banner(ui: &mut Ui, theme: &Theme, title: &str, body: impl FnOnce(&mut Ui)) {
    let p = &theme.palette;
    Frame::new()
        .fill(p.warn_soft)
        .stroke(Stroke::new(1.0, p.warn.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(
                    RichText::new(theme::icons::WARNING)
                        .size(18.0)
                        .color(p.warn),
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new(title)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    );
                    body(ui);
                });
            });
        });
    ui.add_space(14.0);
}

/// The banner's sentence, with each missing part as a code chip (`code` in the mock).
fn partial_body(ui: &mut Ui, theme: &Theme, kind: &str, missing: &[String]) {
    let p = &theme.palette;
    if missing.is_empty() {
        ui.label(RichText::new(format!(
            "The backend did not say which parts. Some {kind} may be missing, which is not the same as none."
        )).color(p.ink));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(format!("Your credentials cannot list {kind} in")).color(p.ink));
        for part in missing {
            Frame::new()
                .fill(p.sheet_2)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(4, 0))
                .show(ui, |ui| {
                    ui.label(RichText::new(part).monospace().size(12.0).color(p.ink));
                });
        }
        ui.label(RichText::new("Rows from there are missing, not empty.").color(p.ink));
    });
}

/// The dashed card (`.empty`): an icon box, a title and words under it.
pub(super) fn card(
    ui: &mut Ui,
    theme: &Theme,
    tone: Tone,
    icon: &str,
    title: &str,
    lines: &[String],
) {
    card_with(ui, theme, tone, icon, title, lines, |_| {});
}

/// [`card`] with something drawn under the words, inside the card (a button).
pub(super) fn card_with(
    ui: &mut Ui,
    theme: &Theme,
    tone: Tone,
    icon: &str,
    title: &str,
    lines: &[String],
    extra: impl FnOnce(&mut Ui),
) {
    let p = &theme.palette;
    let (ink, soft) = tone.colors(p);
    let outline = Frame::new()
        .fill(p.sheet)
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .inner_margin(Margin::symmetric(32, 40))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(12), soft);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    icon,
                    egui::FontId::proportional(22.0),
                    ink,
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font(15.0))
                        .color(p.ink),
                );
                ui.add_space(6.0);
                for line in lines {
                    ui.label(RichText::new(line).color(p.ink_2));
                }
                extra(ui);
            });
        })
        .response
        .rect;
    dashed_outline(ui, outline, theme.radii.xl, Stroke::new(1.0, p.line_2));
}

/// A dashed rounded rectangle (`border: 1px dashed`), which egui's frames cannot draw.
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
fn dashed_outline(ui: &Ui, rect: egui::Rect, radius: u8, stroke: Stroke) {
    let r = f32::from(radius);
    let corner = |centre: egui::Pos2, start: f32| -> Vec<egui::Pos2> {
        (0..=6u8)
            .map(|i| {
                let angle = start + std::f32::consts::FRAC_PI_2 * f32::from(i) / 6.0;
                centre + vec2(angle.cos(), angle.sin()) * r
            })
            .collect()
    };
    let pi = std::f32::consts::PI;
    let mut path = Vec::new();
    path.extend(corner(rect.left_top() + vec2(r, r), pi));
    path.extend(corner(rect.right_top() + vec2(-r, r), pi * 1.5));
    path.extend(corner(rect.right_bottom() + vec2(-r, -r), 0.0));
    path.extend(corner(rect.left_bottom() + vec2(r, -r), pi * 0.5));
    path.push(path.first().copied().unwrap_or(rect.left_top()));
    ui.painter()
        .extend(egui::Shape::dashed_line(&path, stroke, 4.0, 3.0));
}

/// "No pods in checkout" or "No pods in this cluster": nothing, and the watch says so.
pub(super) fn empty(ui: &mut Ui, theme: &Theme, kind: &str, scope: &str, live: bool) {
    let basis = if live {
        "The watch is connected and found none."
    } else {
        "The last state seen had none."
    };
    card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::CUBE,
        &format!("No {kind} in {scope}"),
        &[basis.to_owned()],
    );
}

/// Where an empty list was looked for, for [`empty_scoped`].
#[derive(Debug, Clone, Copy)]
pub(super) enum EmptyScope<'a> {
    /// Every namespace the credentials can list, in this context.
    AllNamespaces {
        /// The open context's name.
        context: &'a str,
    },
    /// This one namespace.
    Namespace(&'a str),
    /// These namespaces, every one of which answered.
    Several(&'a [String]),
}

/// "No pods in staging-eu ... This is all namespaces, not a filter", or, scoped, the namespace in
/// scope (Wave 19, U23): the empty state agrees with the namespace control.
pub(super) fn empty_scoped(
    ui: &mut Ui,
    theme: &Theme,
    kind: &str,
    scope: EmptyScope<'_>,
    live: bool,
) {
    let (place, tail) = match scope {
        EmptyScope::AllNamespaces { context } => (
            context.to_owned(),
            format!("no namespace you can list has {kind}. This is all namespaces, not a filter."),
        ),
        EmptyScope::Namespace(name) => (
            name.to_owned(),
            format!("1 namespace in scope ({name}) has no {kind}. Pick another namespace."),
        ),
        EmptyScope::Several(names) => (
            crate::shell::join_and(names),
            format!(
                "none of the {} namespaces in scope has {kind}. Pick other namespaces.",
                names.len()
            ),
        ),
    };
    let basis = if live {
        format!("The watch is connected and {tail}")
    } else {
        format!("The last state seen had none: {tail}")
    };
    card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::CUBE,
        &format!("No {kind} in {place}"),
        &[basis],
    );
}

/// An empty partial list: the namespaces that answered had none, the rest could not be read.
pub(super) fn empty_but_partial(ui: &mut Ui, theme: &Theme, kind: &str) {
    card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::CUBE,
        &format!("No {kind} in the namespaces that could be read"),
        &[
            "The ones that could not be read are listed above; they are not shown as empty."
                .to_owned(),
        ],
    );
}

/// An empty list of an operator's objects: none in scope, or none in the part that was read.
pub(super) fn empty_in_scope(ui: &mut Ui, theme: &Theme, kind: &str, partial: bool) {
    if partial {
        empty_but_partial(ui, theme, kind);
    } else {
        empty(ui, theme, kind, "this scope", true);
    }
}

/// Whether `result` leaves out part of what was asked.
pub(super) fn is_partial<T>(result: Option<&QueryResult<T>>) -> bool {
    match result {
        Some(QueryResult::Value(snapshot)) => snapshot.scope.is_partial(),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => false,
    }
}

/// A filter that matches nothing, as opposed to a list that is empty.
pub(super) fn no_match(ui: &mut Ui, theme: &Theme, kind: &str, filter: &str) {
    card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::MAGNIFYING_GLASS,
        &format!("No {kind} match \u{201c}{filter}\u{201d}"),
        &["Clear the filter to see the whole list.".to_owned()],
    );
}

/// What a list filter hid, for [`list_no_match`].
pub(super) struct Miss<'a> {
    /// The rows, singular and plural: ("pod", "pods").
    pub(super) nouns: (&'a str, &'a str),
    /// The filter's text.
    pub(super) filter: &'a str,
    /// The rows in the list, all hidden.
    pub(super) total: usize,
    /// The namespace scope of a namespaced list, for "not an empty namespace" or "cluster";
    /// `None` for a cluster-scoped list (Nodes, Namespaces).
    pub(super) scope: Option<&'a kubecortex_core::NamespaceScope>,
}

/// The header filter hides every row (the mock's `noMatch`): only drawn when the list has rows,
/// so it never stands in for the empty, forbidden or partial states. Returns whether its Clear
/// filter button was pressed.
pub(super) fn list_no_match(ui: &mut Ui, theme: &Theme, miss: &Miss<'_>) -> bool {
    let (singular, plural) = miss.nouns;
    let noun = if miss.total == 1 { singular } else { plural };
    let place = match miss.scope {
        Some(kubecortex_core::NamespaceScope::One(_)) => "namespace",
        Some(kubecortex_core::NamespaceScope::Several(_)) => "set of namespaces",
        Some(kubecortex_core::NamespaceScope::All) | None => "cluster",
    };
    let mut clear = false;
    card_with(
        ui,
        theme,
        Tone::Quiet,
        egui_phosphor::regular::FUNNEL_SIMPLE,
        &format!("No {plural} match \u{201c}{}\u{201d}", miss.filter),
        &[format!(
            "The list has {} {noun}; the filter hides all of them. This is the filter, not an \
             empty {place}.",
            miss.total
        )],
        |ui| {
            ui.add_space(12.0);
            let button = egui::Button::new(format!("{}  Clear filter", egui_phosphor::regular::X));
            let response = ui
                .add(button)
                .on_hover_text("Clear filter (Esc in the field)");
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Clear filter")
            });
            clear = response.clicked();
        },
    );
    clear
}

/// The columns a list that has no column set of its own shows while it loads.
const GENERIC_COLUMNS: [Column; 3] = [
    Column {
        title: "Name",
        width: None,
        min_width: 220.0,
        right: false,
        enabled: true,
        optional: false,
    },
    Column {
        title: "Status",
        width: Some(170.0),
        min_width: 170.0,
        right: false,
        enabled: true,
        optional: false,
    },
    Column {
        title: "Age",
        width: Some(76.0),
        min_width: 76.0,
        right: true,
        enabled: true,
        optional: true,
    },
];

/// Waiting for the first answer, for a list with no column set of its own: the skeleton over
/// generic columns. Lists with real columns call [`loading`].
pub(super) fn connecting(ui: &mut Ui, theme: &Theme, kind: &str, context: &str) {
    loading(ui, theme, (kind, context), &GENERIC_COLUMNS, None);
}

/// Waiting for the first answer of a list whose columns come with its rows (a custom kind's are
/// the CRD's printer columns, known only from the answer): the one header every kind has. No
/// other header is invented (rule A1).
pub(super) fn loading_names(
    ui: &mut Ui,
    theme: &Theme,
    (kind, context): (&str, &str),
    since: Option<SystemTime>,
) {
    let name = Column {
        title: "Name",
        width: None,
        min_width: 220.0,
        right: false,
        enabled: true,
        optional: false,
    };
    loading(ui, theme, (kind, context), &[name], since);
}

/// Waiting for the first answer (Wave 18): the list's real headers over ten fading rows of bars,
/// and a label "Reading <kind> from <context>... N s" (hidden for 2 s, amber from 15 s). Nothing
/// has been read, so no row text, count or status colour is drawn (rule A1). `since` is when the
/// request started, if the screen knows.
pub(super) fn loading(
    ui: &mut Ui,
    theme: &Theme,
    (kind, context): (&str, &str),
    columns: &[Column],
    since: Option<SystemTime>,
) {
    let region = skeleton::Region {
        what: kind,
        from: context,
        since,
    };
    let top = ui.cursor().min;
    skeleton::label(ui, theme, &region);
    ui.add_space(4.0);
    table::show_skeleton(ui, theme, columns);
    let rect = egui::Rect::from_min_max(top, ui.cursor().min.max(top + vec2(1.0, 1.0)));
    skeleton::name_region(ui, rect, &region);
}

/// RBAC refused: not an empty list (the mock's secrets screen, adapted).
pub(super) fn forbidden(
    ui: &mut Ui,
    theme: &Theme,
    plural: &str,
    context: &str,
    scope: &str,
    error: &QueryError,
) {
    let mut lines = vec![format!(
        "Your credentials for {context} are not allowed to list {plural} in {scope}. This is an RBAC refusal, not an empty list."
    )];
    if !error.message.is_empty() {
        lines.push(error.message.clone());
    }
    lines.push(format!(
        "Ask a cluster admin for the {plural}: list permission, or switch context."
    ));
    card(
        ui,
        theme,
        Tone::Warn,
        theme::icons::LOCK_SIMPLE,
        &format!("You cannot list {plural} here"),
        &lines,
    );
}

/// [`forbidden`] for a list of the scope's namespaces. With several in scope the refusal names them
/// all and offers to choose others (Wave 23, Z6).
pub(super) fn refused(ui: &mut Ui, ctx: &ContentCtx<'_>, plural: &str, error: &QueryError) {
    let theme = &ctx.theme;
    let names = ctx.view.scope.names();
    if names.len() < 2 {
        let scope = super::scope_words(ctx.view.scope);
        forbidden(ui, theme, plural, super::context_name(ctx), &scope, error);
        return;
    }
    let all = if names.len() == 2 {
        "both".to_owned()
    } else {
        format!("all {}", names.len())
    };
    let title = format!(
        "You cannot list {plural} in {}",
        crate::shell::join_and(names)
    );
    let p = &theme.palette;
    let plain = egui::TextFormat::simple(egui::FontId::proportional(13.0), p.ink_2);
    let code = egui::TextFormat {
        background: p.sheet_2,
        ..egui::TextFormat::simple(egui::FontId::monospace(12.0), p.ink)
    };
    let mut words = egui::text::LayoutJob {
        halign: egui::Align::Center,
        ..egui::text::LayoutJob::default()
    };
    let lead = format!(
        "The cluster refused {all}. This does not mean they are empty. Choose other namespaces, \
         or ask a cluster admin for "
    );
    words.append(&lead, 0.0, plain.clone());
    words.append(&format!("{plural}: list, watch"), 0.0, code);
    words.append(" there.", 0.0, plain);
    let icon = theme::icons::LOCK_SIMPLE;
    card_with(ui, theme, Tone::Warn, icon, &title, &[], |ui| {
        ui.label(words);
        ui.add_space(12.0);
        if ui.button("Choose namespaces").clicked() {
            crate::shell::open_picker(ui.ctx());
        }
    });
}

/// The request failed: signed out, disconnected, not served and the rest.
pub(super) fn failed(ui: &mut Ui, theme: &Theme, plural: &str, context: &str, error: &QueryError) {
    let (title, tail) = match error.kind {
        QueryErrorKind::AuthExpired => (
            format!("Sign in to {context} again"),
            "The app keeps no cached view of this cluster, so there is nothing to show instead."
                .to_owned(),
        ),
        QueryErrorKind::ConnectionFailed => (
            format!("Cannot reach {context}"),
            format!("No {plural} are shown, because none of them would be current."),
        ),
        QueryErrorKind::NotServed => (
            format!("This cluster does not serve {plural}"),
            "The API group is not available, which is not the same as having none.".to_owned(),
        ),
        QueryErrorKind::BadKubeconfig => (
            format!("The kubeconfig entry for {context} cannot be used"),
            "Fix the entry, then open the context again.".to_owned(),
        ),
        QueryErrorKind::Forbidden
        | QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => (
            format!("Could not list {plural}"),
            format!("No {plural} are shown, because none of them would be current."),
        ),
    };
    let mut lines = Vec::new();
    if !error.message.is_empty() {
        lines.push(error.message.clone());
    }
    lines.push(tail);
    card(ui, theme, Tone::Bad, theme::icons::WARNING, &title, &lines);
}

/// Why a list is not shown after a failed read (Wave 19, decision 5): the two sentences differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trust {
    /// Rows were read before, and the watch dropped: what is left cannot be trusted as current.
    Dropped,
    /// The first read has not been answered.
    NeverAnswered,
}

/// The sentence that says why the rows are hidden.
pub(super) fn hidden_because(plural: &str, trust: Trust) -> String {
    let mut words = plural.to_owned();
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    match trust {
        Trust::Dropped => {
            format!("{words} are hidden because the last read can't be trusted as current.")
        }
        Trust::NeverAnswered => {
            format!("{words} are hidden because the API server has not answered yet.")
        }
    }
}

/// Where a click on Reconnect waits for the app: the same request the freshness line's action
/// records (`shell::freshness`, taken once a frame by the app as F5 is). The shell exports only
/// the taker, so this writes the same key.
const REFRESH_REQUEST: &str = "freshness-refresh-request";

/// Where the card keeps whether its connection details are open.
const DETAILS_OPEN: &str = "failed-card-details";

/// The failed-read card of a list that knows whether it ever read (Wave 19, U14): the words for a
/// connection that stopped answering say [`hidden_because`], and the card holds Reconnect,
/// Connection details and Copy error.
pub(super) fn failed_with(
    ui: &mut Ui,
    theme: &Theme,
    (plural, context): (&str, &str),
    error: &QueryError,
    trust: Trust,
) {
    let mut lines = Vec::new();
    let title = match error.kind {
        QueryErrorKind::ConnectionFailed => {
            let cause = error.message.trim_end_matches('.');
            lines.push(match (trust, cause.is_empty()) {
                (Trust::Dropped, false) => format!(
                    "{} The API server stopped answering ({cause}).",
                    hidden_because(plural, trust)
                ),
                (Trust::NeverAnswered, false) => {
                    format!("{} Last error: {cause}.", hidden_because(plural, trust))
                }
                (Trust::Dropped | Trust::NeverAnswered, true) => hidden_because(plural, trust),
            });
            format!("Cannot reach {context}")
        }
        QueryErrorKind::AuthExpired
        | QueryErrorKind::NotServed
        | QueryErrorKind::BadKubeconfig
        | QueryErrorKind::Forbidden
        | QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => {
            // Other kinds keep their own words; the card still holds the three actions.
            return failed_card(ui, theme, plural, context, error);
        }
    };
    let details_id = egui::Id::new(DETAILS_OPEN);
    let open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(details_id))
        .unwrap_or(false);
    let mut toggle = false;
    let mut copied = false;
    let mut reconnect = false;
    let details = format!(
        "Context: {context}. Request: {}. Error: {}. Message: {}.",
        error.target.kind, error.kind, error.message
    );
    card_with(
        ui,
        theme,
        Tone::Bad,
        theme::icons::WARNING,
        &title,
        &lines,
        |ui| {
            actions(ui, &mut reconnect, &mut toggle, &mut copied);
            if open {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(&details)
                        .size(12.0)
                        .color(theme.palette.ink_2),
                );
            }
        },
    );
    if reconnect {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new(REFRESH_REQUEST), true));
        ui.ctx().request_repaint();
    }
    if toggle {
        ui.ctx().data_mut(|d| d.insert_temp(details_id, !open));
    }
    if copied {
        ui.ctx()
            .copy_text(format!("{title}. {} {details}", lines.join(" ")));
    }
}

/// [`failed`] with the three actions under it, for the kinds whose words are not about a dropped
/// connection.
fn failed_card(ui: &mut Ui, theme: &Theme, plural: &str, context: &str, error: &QueryError) {
    failed(ui, theme, plural, context, error);
    ui.add_space(8.0);
    let mut reconnect = false;
    let mut toggle = false;
    let mut copied = false;
    ui.horizontal(|ui| actions(ui, &mut reconnect, &mut toggle, &mut copied));
    if reconnect {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new(REFRESH_REQUEST), true));
    }
    if copied {
        ui.ctx()
            .copy_text(format!("{}: {}", error.kind, error.message));
    }
}

/// Reconnect, Connection details and Copy error (the mock's card buttons).
fn actions(ui: &mut Ui, reconnect: &mut bool, details: &mut bool, copied: &mut bool) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let r = ui
            .add(egui::Button::new(format!(
                "{}  Reconnect",
                egui_phosphor::regular::PLUGS_CONNECTED
            )))
            .on_hover_text("Connect to the API server again (F5)");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Reconnect"));
        *reconnect = r.clicked();
        let d = ui.add(egui::Button::new(format!(
            "{}  Connection details",
            egui_phosphor::regular::INFO
        )));
        d.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Connection details")
        });
        *details = d.clicked();
        let c = ui.add(egui::Button::new(format!(
            "{}  Copy error",
            egui_phosphor::regular::COPY
        )));
        c.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Copy error"));
        *copied = c.clicked();
    });
}

/// The backend does not handle the request, and says why.
pub(super) fn unsupported(ui: &mut Ui, theme: &Theme, plural: &str, reason: &str) {
    card(
        ui,
        theme,
        Tone::Warn,
        theme::icons::WARNING,
        &format!("Listing {plural} is not supported here"),
        &[reason.to_owned()],
    );
}
