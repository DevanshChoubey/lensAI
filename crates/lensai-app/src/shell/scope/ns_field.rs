//! The one namespace control (Wave 20, the mock's `w20Field`): namespace tokens on the left (the
//! scope: what lensAI watches), then the text. On a list screen the text hides rows only (rule C5);
//! on a screen without a list filter it only narrows the namespace list.
//!
//! The scope is the engine's single namespace or all of them ([`NamespaceScope`]), so there is at
//! most one token: ticking another namespace replaces it, ticking the current one, its x or
//! Backspace in an empty field gives "All namespaces". A pick is never applied here: it is stashed
//! for [`super::begin`], which hands it to the shell on the next frame (the app owns the
//! scope, rule D4).
//!
//! Two callers draw the same field, in the top bar and as wide as what is in it: the list filter
//! (with its row counts) and, for a screen without one, the shell.

mod list;

use super::NamespaceChoices;
use crate::shell::{bar, fit};
use crate::theme::Theme;
use egui::{
    Area, Context, CornerRadius, EventFilter, FontId, Frame, Id, Key, Margin, Modifiers, Order,
    Rect, RichText, Sense, Stroke, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};
use egui_phosphor::regular::{CARET_DOWN, FOLDER_SIMPLE, FUNNEL_SIMPLE, MAGNIFYING_GLASS, X};
use lensai_core::{ContextId, NamespaceScope};
use list::{ListIn, list};

/// The text's width at rest and while the field is in use (`.nsf input{width:84px}`, 200 px with
/// the keyboard in it or the list open; Y3).
const TEXT_REST: f32 = 84.0;
const TEXT_USED: f32 = 200.0;
/// The narrowest the text gets while it is drawn at all.
const TEXT_MIN: f32 = 48.0;
/// The widest and narrowest the namespace's name is drawn in its token.
const TOKEN_MAX: f32 = 180.0;
/// The widest in a narrow window, where the tabs need the room.
const TOKEN_COMPACT: f32 = 100.0;
const TOKEN_MIN: f32 = 44.0;
/// The field's height inside its outline.
const HEIGHT: f32 = 26.0;
/// The space between two parts of the field.
const SPACE: f32 = 6.0;

const STATE: &str = "ns-field-state";
const PICK: &str = "ns-field-pick";
const VIEW: &str = "ns-field-view";
/// Where a screen offers its per-namespace row counts: `(pass, complete, counts)` with `complete`
/// true only when the rows cover every namespace (scope All, a complete list).
const COUNTS: &str = "ns-field-counts";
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

/// What the field did that the caller needs.
#[derive(Debug)]
pub(in crate::shell) struct Out {
    /// Down or Enter moved from the field to the rows.
    pub down: bool,
    /// The left edge of what was drawn.
    pub left: f32,
}

/// The text a field without a list filter keeps.
pub(in crate::shell) fn standalone_text(ctx: &Context) -> String {
    ctx.data(|d| d.get_temp::<String>(Id::new(STANDALONE_TEXT)))
        .unwrap_or_default()
}

pub(in crate::shell) fn store_standalone_text(ctx: &Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(Id::new(STANDALONE_TEXT), text.to_owned()));
}

/// Draws the field at the right end of `free`, as wide as what is in it. `info` is the list's, or
/// `None` on a screen with no list filter. With no scope offered this pass the namespace parts are
/// left out and it is a plain filter.
pub(in crate::shell) fn show(
    ui: &mut Ui,
    theme: &Theme,
    free: Rect,
    (id, text): (Id, &mut String),
    info: Option<&Info<'_>>,
) -> Out {
    let ctx = ui.ctx().clone();
    let view = view_now(&ctx);
    let scope = view.as_ref().map(|v| v.scope.clone());
    let names: Vec<String> = match view.as_ref().map(|v| &v.choices) {
        Some(NamespaceChoices::Names { names, .. }) => names.clone(),
        Some(NamespaceChoices::Loading | NamespaceChoices::Unavailable(_)) | None => Vec::new(),
    };
    let modal = crate::keymap::modal_open(&ctx);
    // The Namespaces screen's rows are the namespaces: typing there does not offer them twice.
    let offers_from_text = info.is_none_or(|i| i.noun != "namespaces");
    let matches = offers_from_text && !text.trim().is_empty() && !matching(&names, text).is_empty();
    let open = view.is_some() && list_shows(open_state(&ctx), matches) && !modal;
    let has_focus = ui.memory(|m| m.has_focus(id));
    let mut down = false;
    // Keys that are the field's while it has the keyboard, before the text edit sees them.
    if has_focus && !modal {
        let first = matching(&names, text)
            .first()
            .filter(|_| open && matches)
            .map(|n| (*n).clone());
        down = keys(ui, (id, text), scope.as_ref(), info, (first, open));
    }
    let wants = take_wants(&ctx, info.is_some());
    let on = !text.trim().is_empty();
    let mode = if modal {
        Mode::Modal
    } else if has_focus || open || wants {
        Mode::Used
    } else {
        Mode::Rest
    };
    let parts = Parts {
        theme,
        scope: scope.as_ref(),
        info,
        open,
        mode,
        wants,
        on,
        room: bar::field_room(free, mode == Mode::Used),
    };
    let mut row = bar::from_right(ui, free);
    let field_rect = parts.draw(&mut row, (id, text));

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
        let input = ListIn {
            palette: &theme.palette,
            radius: theme.radii.l,
            scope,
            choices: view.as_ref().map(|v| &v.choices),
            query: &q,
            info,
            offers_from_text,
            counts: counts_now(&ctx),
        };
        let area = list_under(&ctx, field_rect, &input);
        if let Some(pick) = area.inner {
            stash_pick(&ctx, pick);
            text.clear();
            set_open(&ctx, Open::Auto);
        }
        close_on_click_away(&ctx, field_rect, area.response.rect);
    }
    Out {
        down,
        left: field_rect.left(),
    }
}

/// The list under the field. It hangs from the field's right end, so it leaves the screen's own
/// toolbar, at the left, free.
fn list_under(
    ctx: &Context,
    field: Rect,
    input: &ListIn<'_>,
) -> egui::InnerResponse<Option<NamespaceScope>> {
    Area::new(Id::new("ns-field-list"))
        .order(Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(field.right_bottom() + vec2(0.0, 4.0))
        .show(ctx, |ui| list(ui, input))
}

/// Whether something asked for the keyboard to go to the field: `N` or the caret, or `/` on a list
/// screen.
fn take_wants(ctx: &Context, list: bool) -> bool {
    let asked = ctx
        .data_mut(|d| d.remove_temp::<bool>(Id::new(WANT_FOCUS)))
        .unwrap_or(false);
    let slash = list && crate::shell::list_filter::take_focus(ctx);
    asked || slash
}

/// The field's own keys: Enter scopes to the `first` match (or goes to the rows), Backspace in an
/// empty field clears the scope, Esc clears, closes, then leaves. Returns whether the keyboard
/// went to the rows.
fn keys(
    ui: &Ui,
    (id, text): (Id, &mut String),
    scope: Option<&NamespaceScope>,
    info: Option<&Info<'_>>,
    (first, open): (Option<String>, bool),
) -> bool {
    let ctx = ui.ctx();
    let to_rows = info.is_some_and(|i| i.to_rows);
    if let Some(name) = first.filter(|_| !to_rows)
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
    {
        if let Some(scope) = scope {
            stash_pick(ctx, tick(scope, &name));
        }
        text.clear();
        set_open(ctx, Open::Auto);
    }
    if text.is_empty()
        && matches!(scope, Some(NamespaceScope::One(_)))
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace))
    {
        stash_pick(ctx, NamespaceScope::All);
    }
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if !text.is_empty() {
            text.clear();
            reopen_for_text(ctx);
        } else if open {
            set_open(ctx, Open::Closed);
        } else {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        ctx.request_repaint();
    }
    let down = to_rows
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::ArrowDown)
                || i.consume_key(Modifiers::NONE, Key::Enter)
        });
    if down {
        ui.memory_mut(|m| m.surrender_focus(id));
        ctx.request_repaint();
    }
    down
}

/// What the field's text is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Nobody is typing in it.
    Rest,
    /// It has the keyboard, or takes it now, or its list is open.
    Used,
    /// A dialog is open: the text is only shown.
    Modal,
}

/// The field as it is drawn this frame.
struct Parts<'a> {
    theme: &'a Theme,
    /// The scope; `None` leaves the namespace parts out.
    scope: Option<&'a NamespaceScope>,
    info: Option<&'a Info<'a>>,
    /// The namespace list is open.
    open: bool,
    mode: Mode,
    /// The text takes the keyboard this frame.
    wants: bool,
    /// There is text.
    on: bool,
    /// The widest the field may be.
    room: f32,
}

impl Parts<'_> {
    /// Draws the pill at the cursor of `row`, which places from the right edge inwards, so its
    /// width is exactly its parts'.
    fn draw(&self, row: &mut Ui, (id, text): (Id, &mut String)) -> Rect {
        let p = &self.theme.palette;
        let radius = CornerRadius::same(self.theme.radii.pill);
        let (fill, line) = if self.on || self.mode == Mode::Used {
            (p.accent_soft, p.accent_line)
        } else {
            (p.sheet, p.line_2)
        };
        Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, line))
            .corner_radius(radius)
            .shadow(self.theme.shadows.sh_1)
            .inner_margin(Margin {
                left: 11,
                right: 7,
                top: 0,
                bottom: 0,
            })
            .show(row, |ui| {
                ui.set_height(HEIGHT);
                ui.spacing_mut().item_spacing.x = SPACE;
                ui.spacing_mut().interact_size.y = 20.0;
                ui.spacing_mut().button_padding = vec2(8.0, 2.0);
                self.right_end(ui, text);
                let token = self.token_width(ui);
                self.text(ui, (id, text), token);
                self.token(ui, token);
                let icon = if self.info.is_some() {
                    FUNNEL_SIMPLE
                } else {
                    MAGNIFYING_GLASS
                };
                ui.label(RichText::new(icon).color(p.ink_3));
            })
            .response
            .rect
    }

    /// What else is left of the text: the token's padding (and its x and folder), the icon, the
    /// spaces between them and the field's own margins.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn around_token(&self) -> f32 {
        let token = match self.scope {
            Some(NamespaceScope::One(_)) => 50.0,
            Some(NamespaceScope::All) => 16.0,
            None => 0.0,
        };
        token + 14.0 + 3.0 * SPACE + 20.0
    }

    /// How wide the text is drawn: 0 in a narrow window while the field is not in use (its token
    /// is then all of it).
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn text_width(&self, ui: &Ui, token: f32) -> f32 {
        let wanted = if self.mode == Mode::Used {
            TEXT_USED
        } else if self.on || !bar::compact(ui.ctx()) {
            TEXT_REST
        } else {
            return 0.0;
        };
        // What else is in the field: what is drawn already, the token, the icon and the margins.
        let others = ui.min_rect().width() + token + self.around_token();
        let width = wanted.min(self.room - others);
        if width < TEXT_MIN && self.mode == Mode::Rest {
            // No room for both: the count and its clear button say there is a filter.
            return 0.0;
        }
        width.max(TEXT_MIN)
    }

    /// The text, or with a dialog open its words.
    fn text(&self, ui: &mut Ui, (id, text): (Id, &mut String), token: f32) {
        let p = &self.theme.palette;
        let width = self.text_width(ui, token);
        if width <= 0.0 {
            return;
        }
        let hint = if self.info.is_some() {
            "Filter"
        } else {
            "Namespace"
        };
        if self.mode == Mode::Modal {
            let (words, colour) = if text.is_empty() {
                (hint, p.ink_3)
            } else {
                (text.as_str(), p.ink)
            };
            // From the left, where the text field draws them, so they stay put as a menu opens.
            let size = vec2(width, ui.spacing().interact_size.y);
            let from_left = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(size, from_left, |ui| {
                ui.set_min_size(size);
                ui.add(egui::Label::new(RichText::new(words).color(colour)).truncate());
            });
            return;
        }
        let ctx = ui.ctx().clone();
        let before = text.clone();
        let response = TextEdit::singleline(text)
            .id(id)
            .hint_text(hint)
            .frame(Frame::NONE)
            .desired_width(width)
            .event_filter(EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
                tab: false,
            })
            .show(ui)
            .response
            .response;
        let name = match self.info {
            Some(i) => format!("Filter {}", i.noun),
            None => "Filter the namespace list".to_owned(),
        };
        // Both are too long for the resting field: the painted hint is one word, and what is
        // matched is the tooltip and what a screen reader hears as the placeholder.
        let matched = self.info.map_or("Pick a namespace", |i| i.hint);
        ctx.accesskit_node_builder(response.id, |node| {
            node.set_label(name);
            node.set_placeholder(matched);
        });
        if self.wants {
            response.request_focus();
        }
        if *text != before {
            reopen_for_text(&ctx);
            ctx.request_repaint();
        }
        response.on_hover_text(matched);
    }

    /// How wide the namespace's name is drawn in its token.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn token_width(&self, ui: &Ui) -> f32 {
        let Some(scope) = self.scope else {
            return 0.0;
        };
        let name = super::scope_label(scope);
        let width = ui
            .painter()
            .layout_no_wrap(
                name.to_owned(),
                FontId::proportional(12.0),
                self.theme.palette.ink,
            )
            .size()
            .x;
        let widest = if bar::compact(ui.ctx()) {
            TOKEN_COMPACT
        } else {
            TOKEN_MAX
        };
        let free = self.room - ui.min_rect().width() - self.around_token() - TEXT_MIN;
        width.min(widest).min(free.max(TOKEN_MIN))
    }

    /// The namespace token: "All namespaces", or the scoped namespace with its x. A name too long
    /// for its `width` is cut in the middle and whole in the tooltip.
    fn token(&self, ui: &mut Ui, width: f32) {
        let Some(scope) = self.scope else {
            return;
        };
        let p = &self.theme.palette;
        let label = super::scope_label(scope);
        let radius = CornerRadius::same(self.theme.radii.pill);
        let shown = fit::mid_fit(
            ui.painter(),
            label,
            &FontId::proportional(12.0),
            width.ceil(),
        );
        let name = format!("Namespace scope: {label}");
        let tip = format!("{label}\nNamespace scope (N)");
        let response = match scope {
            NamespaceScope::All => ui.add(
                egui::Button::new(RichText::new(shown).size(12.0).color(p.ink_2))
                    .fill(egui::Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.0, p.line_2))
                    .corner_radius(radius),
            ),
            NamespaceScope::One(namespace) => {
                let inner = Frame::new()
                    .fill(p.sheet_3)
                    .corner_radius(radius)
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.remove(ui, namespace);
                        let body = ui.add(
                            egui::Label::new(RichText::new(shown).size(12.0).color(p.ink))
                                .selectable(false)
                                .sense(Sense::click()),
                        );
                        ui.label(RichText::new(FOLDER_SIMPLE).size(12.0).color(p.ink_3));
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

    /// The x of a scoped namespace.
    fn remove(&self, ui: &mut Ui, namespace: &str) {
        let x = RichText::new(X).size(12.0).color(self.theme.palette.ink_3);
        let remove = ui
            .add(egui::Button::new(x).frame(false))
            .on_hover_text("Remove from the scope");
        let name = format!("Remove {namespace} from the scope");
        remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        if remove.clicked() {
            stash_pick(ui.ctx(), NamespaceScope::All);
        }
    }

    /// The caret, then left of it the count and clear button (a list with text) or the key hint.
    fn right_end(&self, ui: &mut Ui, text: &mut String) {
        let p = &self.theme.palette;
        let ctx = ui.ctx().clone();
        let caret = ui
            .add(egui::Button::new(RichText::new(CARET_DOWN).color(p.ink_3)).frame(false))
            .on_hover_text("Namespaces (N)");
        caret.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Namespaces (N)"));
        if caret.clicked() {
            toggle(&ctx, self.open);
        }
        if let (true, Some(info)) = (self.on, self.info) {
            let clear = ui
                .add(egui::Button::new(RichText::new(X).color(p.ink_3)).frame(false))
                .on_hover_text("Clear filter (Esc)");
            clear.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear filter"));
            if clear.clicked() {
                text.clear();
                reopen_for_text(&ctx);
                ctx.request_repaint();
            }
            let count = format!("{} of {}", info.shown, info.total);
            ui.label(RichText::new(count).size(11.0).color(p.ink_3));
        } else if !bar::compact(&ctx) {
            let (key, hint) = if self.info.is_some() {
                (
                    "/",
                    "Filter this list (/). Esc clears, then leaves the field.",
                )
            } else {
                ("N", "Namespaces (N)")
            };
            ui.label(RichText::new(key).size(11.0).color(p.ink_3))
                .on_hover_text(hint);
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

#[cfg(test)]
mod tests;
