//! The one namespace control (Wave 20, the mock's `w20Field`): namespace tokens on the left (the
//! scope: what lensAI watches), then the text. On a list screen the text hides rows only (rule C5);
//! on a screen without a list filter it only narrows the namespace list.
//!
//! The scope is the engine's single namespace or all of them ([`NamespaceScope`]), so there is at
//! most one token: ticking another namespace replaces it, ticking the current one, its x or
//! Backspace in an empty field gives "All namespaces". A pick is never applied here: it is stashed
//! for [`super::scope_chips`], which hands it to the shell on the next frame (the app owns the
//! scope, rule D4).
//!
//! Two callers draw the same field: the list filter (with its row counts) and, for a screen
//! without one, the scope chips. [`mark_filter_drawn`] and [`take_filter_seen`] tell the second
//! whether the first will draw it, so one frame never shows two fields.

use super::NamespaceChoices;
use crate::theme::Palette;
use egui::{
    Align2, Area, Context, CornerRadius, EventFilter, FontId, Frame, Id, Key, Margin, Modifiers,
    Order, Rect, RichText, Sense, Stroke, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};
use egui_phosphor::regular::{CARET_DOWN, FOLDER_SIMPLE, FUNNEL_SIMPLE, MAGNIFYING_GLASS, X};
use lensai_core::{ContextId, NamespaceScope};

/// The field's narrowest and widest (`.nsf{min-width:300px;max-width:480px}`, 200 px in a narrow
/// header, N6).
pub(in crate::shell) const MIN_WIDTH: f32 = 200.0;
/// See [`MIN_WIDTH`].
pub(in crate::shell) const MAX_WIDTH: f32 = 480.0;

/// The list's width (`.nsf-menu{width:340px}`).
const LIST_WIDTH: f32 = 340.0;

const STATE: &str = "ns-field-state";
const PICK: &str = "ns-field-pick";
const VIEW: &str = "ns-field-view";
/// Where a screen offers its per-namespace row counts: `(pass, complete, counts)` with `complete`
/// true only when the rows cover every namespace (scope All, a complete list).
const COUNTS: &str = "ns-field-counts";
const FILTER_SEEN: &str = "ns-field-filter-seen";
const FILTER_PASS: &str = "ns-field-filter-pass";
const STANDALONE: &str = "ns-field-standalone";
const WANT_FOCUS: &str = "ns-field-want-focus";
const STANDALONE_TEXT: &str = "ns-field-text";

/// Whether the namespace list under the field is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::shell) enum Open {
    /// Open while the text matches namespaces.
    #[default]
    Auto,
    /// Opened on purpose (the caret, N).
    Shown,
    /// Closed on purpose (Esc, a click outside) until the text changes.
    Closed,
}

fn open_state(ctx: &Context) -> Open {
    ctx.data(|d| d.get_temp::<Open>(Id::new(STATE)))
        .unwrap_or_default()
}

fn set_open(ctx: &Context, open: Open) {
    ctx.data_mut(|d| d.insert_temp(Id::new(STATE), open));
}

/// New text, new matches: a list closed on purpose may open again; one opened on purpose stays.
fn reopen_for_text(ctx: &Context) {
    if open_state(ctx) == Open::Closed {
        set_open(ctx, Open::Auto);
    }
}

/// Whether the list shows, from its state and whether the text matches a namespace (pure).
pub(in crate::shell) fn list_shows(open: Open, text_matches: bool) -> bool {
    match open {
        Open::Shown => true,
        Open::Auto => text_matches,
        Open::Closed => false,
    }
}

/// Opens the list and puts the keyboard in the field (the topology's "Choose namespaces", N).
pub(in crate::shell) fn open_and_focus(ctx: &Context) {
    set_open(ctx, Open::Shown);
    ctx.data_mut(|d| d.insert_temp(Id::new(WANT_FOCUS), true));
    ctx.request_repaint();
}

/// The namespaces whose name contains `needle`, ignoring case, in the order given (pure). Empty
/// text matches all of them.
pub(in crate::shell) fn matching<'a>(names: &'a [String], needle: &str) -> Vec<&'a String> {
    let needle = needle.trim().to_lowercase();
    names
        .iter()
        .filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle))
        .collect()
}

/// What a tick on `name` asks for: ticking the namespace in scope clears the scope, ticking any
/// other replaces it (pure; the engine's scope holds one).
pub(in crate::shell) fn tick(scope: &NamespaceScope, name: &str) -> NamespaceScope {
    match scope {
        NamespaceScope::One(current) if current == name => NamespaceScope::All,
        NamespaceScope::One(_) | NamespaceScope::All => NamespaceScope::One(name.to_owned()),
    }
}

/// The scope and the namespace list the header drew this pass, for the filter drawn after it.
#[derive(Clone)]
struct View {
    pass: u64,
    context: Option<ContextId>,
    scope: NamespaceScope,
    choices: NamespaceChoices,
}

/// Stashes what the header knows, once per pass, for the list filter.
pub(in crate::shell) fn offer_view(
    ctx: &Context,
    context: Option<&ContextId>,
    scope: &NamespaceScope,
    choices: &NamespaceChoices,
) {
    let view = View {
        pass: ctx.cumulative_pass_nr(),
        context: context.cloned(),
        scope: scope.clone(),
        choices: choices.clone(),
    };
    ctx.data_mut(|d| d.insert_temp(Id::new(VIEW), view));
}

fn view_now(ctx: &Context) -> Option<View> {
    ctx.data(|d| d.get_temp::<View>(Id::new(VIEW)))
        .filter(|v| v.pass == ctx.cumulative_pass_nr())
}

/// A scope picked in the field, with the context it was picked in.
type Pick = Option<(Option<ContextId>, NamespaceScope)>;

/// Takes the scope a pick asked for since the last call (the header hands it to the shell). A pick
/// made in another context than `context` is dropped: it must never scope a cluster it was not
/// made for (rule A5).
pub(in crate::shell) fn take_pick(
    ctx: &Context,
    context: Option<&ContextId>,
) -> Option<NamespaceScope> {
    ctx.data_mut(|d| d.remove_temp::<Pick>(Id::new(PICK)))
        .flatten()
        .filter(|(of, _)| of.as_ref() == context)
        .map(|(_, scope)| scope)
}

fn stash_pick(ctx: &Context, scope: NamespaceScope) {
    let context = view_now(ctx).and_then(|v| v.context);
    ctx.data_mut(|d| d.insert_temp::<Pick>(Id::new(PICK), Some((context, scope))));
    ctx.request_repaint();
}

/// Pod counts per namespace, as (pass, complete, counts). The Pods screen offers them with the
/// same tuple type under the key `"ns-field-counts"` (the shell re-exports nothing for it).
type Counts = (u64, bool, Vec<(String, usize)>);

fn counts_now(ctx: &Context) -> Option<Counts> {
    ctx.data(|d| d.get_temp::<Counts>(Id::new(COUNTS)))
        .filter(|c| c.0 == ctx.cumulative_pass_nr())
}

/// The count to show beside `name`: known when the rows hold the namespace, or when they cover
/// every namespace (then absent means none). Unknown is not shown (rule A1).
pub(in crate::shell) fn count_for(counts: &Counts, name: &str) -> Option<usize> {
    match counts.2.iter().find(|(n, _)| n == name) {
        Some((_, n)) => Some(*n),
        None => counts.1.then_some(0),
    }
}

/// Records that the list filter drew the field this pass.
pub(in crate::shell) fn mark_filter_drawn(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(Id::new(FILTER_SEEN), true);
        d.insert_temp(Id::new(FILTER_PASS), pass);
    });
}

/// End of a pass: if the header and the screen did not agree on who draws the field (a screen
/// changed between having a list filter and not), one frame drew it twice or not at all; draw
/// again, when the marks agree.
pub(in crate::shell) fn settle(ctx: &Context) {
    if view_now(ctx).is_none() {
        // No header this pass (Home, an empty sheet): nothing to agree on.
        return;
    }
    let pass = ctx.cumulative_pass_nr();
    let filter = ctx
        .data(|d| d.get_temp::<u64>(Id::new(FILTER_PASS)))
        .is_some_and(|p| p == pass);
    if standalone_now(ctx) == filter {
        // Drawn twice or not at all: throw this pass away, so the frame that is shown has the one
        // field, and the rows do not jump under the pointer a frame later.
        ctx.request_discard("namespace field drawn by both the header and the list filter");
        ctx.request_repaint();
    }
}

/// Whether the screen drawn under the last header had a list filter; clears the mark.
pub(in crate::shell) fn take_filter_seen(ctx: &Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FILTER_SEEN)))
        .unwrap_or(false)
}

/// Records that the header drew the field itself this pass.
pub(in crate::shell) fn mark_standalone(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::new(STANDALONE), pass));
}

/// Whether the header drew the field itself this pass (the filter then draws a plain one, and the
/// screen draws again).
pub(in crate::shell) fn standalone_now(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(Id::new(STANDALONE)))
        .is_some_and(|p| p == ctx.cumulative_pass_nr())
}

/// What a list screen tells the field about its rows.
pub(in crate::shell) struct Info<'a> {
    /// The rows, plural: "pods".
    pub noun: &'a str,
    /// Rows the text lets through.
    pub shown: usize,
    /// Rows in the list.
    pub total: usize,
    /// Whether the namespace is matched too.
    pub by_namespace: bool,
    /// The placeholder to show.
    pub hint: &'a str,
    /// Whether Enter and the down arrow move to the rows.
    pub to_rows: bool,
}

/// How to draw the field.
pub(in crate::shell) struct Look<'a> {
    pub palette: &'a Palette,
    pub radius: u8,
    pub width: f32,
    /// `/` was pressed: the text takes the keyboard.
    pub focus_text: bool,
    /// Draw the plain text filter, with no namespace parts (the header drew the field already).
    pub plain: bool,
}

/// What the field did that the caller needs.
#[derive(Debug, Default)]
pub(in crate::shell) struct Out {
    /// Down or Enter moved from the field to the rows.
    pub down: bool,
}

/// The text a field without a list filter keeps.
pub(in crate::shell) fn standalone_text(ctx: &Context) -> String {
    ctx.data(|d| d.get_temp::<String>(Id::new(STANDALONE_TEXT)))
        .unwrap_or_default()
}

pub(in crate::shell) fn store_standalone_text(ctx: &Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(Id::new(STANDALONE_TEXT), text.to_owned()));
}

/// Draws the field at the cursor of `ui`. `info` is the list's, or `None` on a screen with no list
/// filter. With no header view this pass the namespace parts are left out and it is the plain
/// filter it was before.
#[expect(
    clippy::too_many_lines,
    clippy::float_arithmetic,
    reason = "one field: keys, tokens, text and list in the order they are drawn; layout in points (rule A8)"
)]
pub(in crate::shell) fn show(
    ui: &mut Ui,
    look: &Look<'_>,
    (id, text): (Id, &mut String),
    info: Option<&Info<'_>>,
) -> Out {
    let ctx = ui.ctx().clone();
    let p = look.palette;
    let view = if look.plain { None } else { view_now(&ctx) };
    let scope = view.as_ref().map(|v| v.scope.clone());
    let names: Vec<String> = match view.as_ref().map(|v| &v.choices) {
        Some(NamespaceChoices::Names { names, .. }) => names.clone(),
        Some(NamespaceChoices::Loading | NamespaceChoices::Unavailable(_)) | None => Vec::new(),
    };
    let modal = crate::keymap::modal_open(&ctx);
    // The Namespaces screen's rows are the namespaces: typing there does not offer them twice.
    let offers_from_text = info.is_none_or(|i| i.noun != "namespaces");
    let hits = if offers_from_text {
        matching(&names, text).len()
    } else {
        0
    };
    let text_matches = !text.trim().is_empty() && hits > 0;
    let open = view.is_some() && list_shows(open_state(&ctx), text_matches) && !modal;
    let on = !text.trim().is_empty();
    let has_focus = ui.memory(|m| m.has_focus(id));
    let mut out = Out::default();

    // Keys that are the field's while it has the keyboard, before the text edit sees them.
    if has_focus && !modal {
        let first = matching(&names, text).first().map(|n| (*n).clone());
        let enter_scopes = open
            && text_matches
            && offers_from_text
            && info.is_none_or(|i| !i.to_rows)
            && first.is_some();
        if enter_scopes
            && let Some(name) = first
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        {
            if let Some(scope) = &scope {
                stash_pick(&ctx, tick(scope, &name));
            }
            text.clear();
            set_open(&ctx, Open::Auto);
        }
        if text.is_empty()
            && matches!(scope, Some(NamespaceScope::One(_)))
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace))
        {
            stash_pick(&ctx, NamespaceScope::All);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if !text.is_empty() {
                text.clear();
                reopen_for_text(&ctx);
            } else if open {
                set_open(&ctx, Open::Closed);
            } else {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            ctx.request_repaint();
        }
        if info.is_some_and(|i| i.to_rows) {
            let pressed = ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::ArrowDown)
                    || i.consume_key(Modifiers::NONE, Key::Enter)
            });
            if pressed {
                ui.memory_mut(|m| m.surrender_focus(id));
                ctx.request_repaint();
                out.down = true;
            }
        }
    }

    let outline = if on || open || has_focus {
        (p.accent_soft, p.accent_line)
    } else {
        (p.sheet, p.line_2)
    };
    let inner_width = (look.width - 12.0).max(MIN_WIDTH - 12.0);
    let frame = Frame::new()
        .fill(outline.0)
        .stroke(Stroke::new(1.0, outline.1))
        .corner_radius(CornerRadius::same(look.radius))
        .inner_margin(Margin {
            left: 9,
            right: 3,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.set_width(inner_width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let icon = if info.is_some() {
                    FUNNEL_SIMPLE
                } else {
                    MAGNIFYING_GLASS
                };
                ui.label(RichText::new(icon).color(p.ink_3));
                if let Some(scope) = &scope {
                    tokens(ui, p, scope, look.radius, &ctx, open);
                }
                let reserve = if on && info.is_some() { 96.0 } else { 56.0 };
                let width = (ui.available_width() - reserve).max(60.0);
                if modal {
                    let words = if text.is_empty() {
                        hint_for(info, scope.as_ref())
                    } else {
                        text.as_str()
                    };
                    let colour = if text.is_empty() { p.ink_3 } else { p.ink };
                    ui.add_sized(
                        [width, ui.spacing().interact_size.y],
                        egui::Label::new(RichText::new(words).color(colour)).truncate(),
                    );
                } else {
                    let before = text.clone();
                    let response = TextEdit::singleline(text)
                        .id(id)
                        .hint_text(hint_for(info, scope.as_ref()))
                        .frame(Frame::NONE)
                        .desired_width(width)
                        .event_filter(EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                            tab: false,
                        })
                        .show(ui)
                        .response;
                    let name = match info {
                        Some(i) => format!("Filter {}", i.noun),
                        None => "Filter the namespace list".to_owned(),
                    };
                    ctx.accesskit_node_builder(response.id, |node| node.set_label(name));
                    let wants = ctx
                        .data_mut(|d| d.remove_temp::<bool>(Id::new(WANT_FOCUS)))
                        .unwrap_or(false);
                    if look.focus_text || wants {
                        response.request_focus();
                    }
                    if *text != before {
                        reopen_for_text(&ctx);
                        ctx.request_repaint();
                    }
                }
                right_end(ui, p, (text, on), info, &ctx, open);
            });
        });
    let field_rect = frame.response.rect;

    // N opens the field with the list; it is a letter only while nothing takes text.
    if !modal
        && !has_focus
        && scope.is_some()
        && !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::N))
    {
        open_and_focus(&ctx);
    }

    if open && let Some(scope) = &scope {
        let q = text.trim().to_owned();
        let area = Area::new(Id::new("ns-field-list"))
            .order(Order::Foreground)
            .fixed_pos(field_rect.left_bottom() + vec2(0.0, 4.0))
            .show(&ctx, |ui| {
                list(
                    ui,
                    &ListIn {
                        palette: p,
                        radius: look.radius,
                        scope,
                        choices: view.as_ref().map(|v| &v.choices),
                        query: &q,
                        info,
                        offers_from_text,
                        counts: counts_now(&ctx),
                    },
                )
            });
        if let Some(pick) = area.inner {
            stash_pick(&ctx, pick);
            text.clear();
            set_open(&ctx, Open::Auto);
        }
        close_on_click_away(&ctx, field_rect, area.response.rect);
    }
    out
}

fn hint_for<'a>(info: Option<&Info<'a>>, scope: Option<&NamespaceScope>) -> &'a str {
    match (info, scope) {
        (Some(i), _) => i.hint,
        (None, Some(NamespaceScope::One(_))) => "Add a namespace",
        (None, Some(NamespaceScope::All) | None) => "Pick namespaces",
    }
}

/// The namespace token: "All namespaces", or the scoped namespace with its x.
fn tokens(ui: &mut Ui, p: &Palette, scope: &NamespaceScope, radius: u8, ctx: &Context, open: bool) {
    let label = super::scope_label(scope);
    match scope {
        NamespaceScope::All => {
            let button = egui::Button::new(RichText::new(label).size(12.0).color(p.ink_2))
                .fill(egui::Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0, p.line_2))
                .corner_radius(CornerRadius::same(radius.saturating_sub(2)));
            let response = ui.add(button).on_hover_text("Namespace scope (N)");
            response.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    format!("Namespace scope: {label}"),
                )
            });
            if response.clicked() {
                toggle(ctx, open);
            }
        }
        NamespaceScope::One(name) => {
            Frame::new()
                .fill(p.sheet_3)
                .corner_radius(CornerRadius::same(radius.saturating_sub(2)))
                .inner_margin(Margin {
                    left: 7,
                    right: 2,
                    top: 1,
                    bottom: 1,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.set_max_width(220.0);
                    ui.label(RichText::new(FOLDER_SIMPLE).size(12.0).color(p.ink_3));
                    let body = ui
                        .add(
                            egui::Label::new(RichText::new(name).size(12.0).color(p.ink))
                                .truncate()
                                .sense(Sense::click()),
                        )
                        .on_hover_text("Namespace scope (N)");
                    body.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            true,
                            format!("Namespace scope: {name}"),
                        )
                    });
                    if body.clicked() {
                        toggle(ctx, open);
                    }
                    let remove = ui
                        .add(
                            egui::Button::new(RichText::new(X).size(12.0).color(p.ink_3))
                                .frame(false),
                        )
                        .on_hover_text("Remove from the scope");
                    remove.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            true,
                            format!("Remove {name} from the scope"),
                        )
                    });
                    if remove.clicked() {
                        stash_pick(ctx, NamespaceScope::All);
                    }
                });
        }
    }
}

/// A click on the token or the caret: closes the list, or opens it with the keyboard in the field
/// (the mock's `openNs`).
fn toggle(ctx: &Context, open: bool) {
    if open {
        set_open(ctx, Open::Closed);
        ctx.request_repaint();
    } else {
        open_and_focus(ctx);
    }
}

/// The count and clear button (a list with text), or the key hint, and the caret.
fn right_end(
    ui: &mut Ui,
    p: &Palette,
    (text, on): (&mut String, bool),
    info: Option<&Info<'_>>,
    ctx: &Context,
    open: bool,
) {
    if let (true, Some(info)) = (on, info) {
        ui.label(
            RichText::new(format!("{} of {}", info.shown, info.total))
                .size(11.0)
                .color(p.ink_3),
        );
        let clear = ui
            .add(egui::Button::new(RichText::new(X).color(p.ink_3)).frame(false))
            .on_hover_text("Clear filter (Esc)");
        clear.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear filter"));
        if clear.clicked() {
            text.clear();
            reopen_for_text(ctx);
            ctx.request_repaint();
        }
    } else {
        let key = if info.is_some() { "/" } else { "N" };
        let hint = if info.is_some() {
            "Filter this list (/). Esc clears, then leaves the field."
        } else {
            "Namespaces (N)"
        };
        ui.label(RichText::new(key).size(11.0).color(p.ink_3))
            .on_hover_text(hint);
    }
    let caret = ui
        .add(egui::Button::new(RichText::new(CARET_DOWN).color(p.ink_3)).frame(false))
        .on_hover_text("Namespaces (N)");
    caret.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Namespaces (N)"));
    if caret.clicked() {
        toggle(ctx, open);
    }
}

fn close_on_click_away(ctx: &Context, field: Rect, list: Rect) {
    let away = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer
                .interact_pos()
                .is_some_and(|at| !field.contains(at) && !list.contains(at))
    });
    if away {
        set_open(ctx, Open::Closed);
        ctx.request_repaint();
    }
}

/// What the list shows.
struct ListIn<'a> {
    palette: &'a Palette,
    radius: u8,
    scope: &'a NamespaceScope,
    choices: Option<&'a NamespaceChoices>,
    query: &'a str,
    info: Option<&'a Info<'a>>,
    offers_from_text: bool,
    counts: Option<Counts>,
}

/// The line that says what the text does (N2).
pub(in crate::shell) fn text_line(info: &Info<'_>, query: &str) -> String {
    let what = if info.by_namespace {
        "name or namespace"
    } else {
        "name"
    };
    format!(
        "Rows whose {what} contains \u{201c}{query}\u{201d} are shown: {} of {} {}. This hides \
         rows; it does not change what lensAI watches.",
        info.shown, info.total, info.noun
    )
}

/// Draws the list; returns the scope a tick or the footer asked for.
#[expect(
    clippy::too_many_lines,
    reason = "one list: the text line, the namespaces and the footer, in the order they are drawn"
)]
fn list(ui: &mut Ui, input: &ListIn<'_>) -> Option<NamespaceScope> {
    let p = input.palette;
    let mut picked = None;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(input.radius))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(LIST_WIDTH);
            ui.spacing_mut().item_spacing.y = 2.0;
            if let (Some(info), false) = (input.info, input.query.is_empty()) {
                ui.add(
                    egui::Label::new(
                        RichText::new(text_line(info, input.query))
                            .size(12.0)
                            .color(p.ink_2),
                    )
                    .wrap(),
                );
                ui.separator();
            }
            let names: &[String] = match input.choices {
                Some(NamespaceChoices::Names { names, .. }) => names,
                Some(NamespaceChoices::Loading | NamespaceChoices::Unavailable(_)) | None => &[],
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Namespace scope").size(12.0).color(p.ink_3));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !names.is_empty() {
                        let words = match input.scope {
                            NamespaceScope::All => format!("all {} in scope", names.len()),
                            NamespaceScope::One(_) => format!("1 of {} in scope", names.len()),
                        };
                        ui.label(RichText::new(words).size(11.5).color(p.ink_3));
                    }
                });
            });
            match input.choices {
                Some(NamespaceChoices::Loading) | None => {
                    ui.label(RichText::new("Loading namespaces...").color(p.ink_3));
                }
                Some(NamespaceChoices::Unavailable(why)) => {
                    ui.label(RichText::new(why).color(p.warn));
                }
                Some(NamespaceChoices::Names { caveat, .. }) => {
                    if let Some(caveat) = caveat {
                        ui.label(RichText::new(caveat).size(12.0).color(p.warn));
                    }
                    // Typing on a list screen narrows the rows; the list below it narrows too.
                    let needle = if input.offers_from_text {
                        input.query
                    } else {
                        ""
                    };
                    let shown = matching(names, needle);
                    if shown.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "No namespace matches \u{201c}{needle}\u{201d}."
                            ))
                            .size(12.5)
                            .color(p.ink_3),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for (index, name) in shown.iter().enumerate() {
                                let ticked =
                                    matches!(input.scope, NamespaceScope::One(n) if n == *name);
                                let count = input.counts.as_ref().and_then(|c| count_for(c, name));
                                let highlight = !needle.is_empty() && index == 0;
                                if row(ui, p, name, ticked, highlight, count) {
                                    picked = Some(tick(input.scope, name));
                                }
                            }
                        });
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let note = match (input.query.is_empty(), input.offers_from_text) {
                    (false, true) => "Enter scopes to the first match \u{b7} One at a time",
                    _ => "One at a time \u{b7} Changes what lensAI watches",
                };
                ui.label(RichText::new(note).size(11.5).color(p.ink_3));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let enabled = matches!(input.scope, NamespaceScope::One(_));
                    let all = ui.add_enabled(enabled, egui::Button::new("All namespaces"));
                    if all.clicked() {
                        picked = Some(NamespaceScope::All);
                    }
                });
            });
        });
    picked
}

/// One namespace row: the single-choice mark, the name and its pod count.
fn row(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    ticked: bool,
    highlight: bool,
    count: Option<usize>,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if highlight || response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), p.sheet_2);
    }
    // A single-choice mark (a radio), not a checkbox: the engine's scope is one namespace or all
    // of them, so picking another replaces the current one. Several namespaces at once (the
    // mock's checkboxes) are a pending owner decision; the engine takes one.
    let centre = rect.left_center() + vec2(16.0, 0.0);
    ui.painter().circle(
        centre,
        8.0,
        p.sheet,
        Stroke::new(1.5, if ticked { p.accent } else { p.line_2 }),
    );
    if ticked {
        ui.painter().circle_filled(centre, 4.0, p.accent);
    }
    ui.painter().text(
        rect.left_center() + vec2(33.0, 0.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(13.0),
        p.ink,
    );
    if let Some(n) = count {
        let words = if n == 1 {
            "1 pod".to_owned()
        } else {
            format!("{n} pods")
        };
        ui.painter().text(
            rect.right_center() - vec2(8.0, 0.0),
            Align2::RIGHT_CENTER,
            words,
            FontId::proportional(12.0),
            p.ink_3,
        );
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, ticked, name));
    response.clicked()
}

#[cfg(test)]
mod tests;
