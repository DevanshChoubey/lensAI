//! The keyboard map: one table of bindings (`design/mock/NOTES.md`, "Keyboard map").
//!
//! The same table is read three ways, so no key is handled in one place and described in another:
//!
//! - [`take`] consumes the keys of some [`Scope`]s from this frame's input and returns the
//!   [`Action`]s they stand for. Whoever owns a scope calls it: the app for the global ones, the
//!   shell for Alt+1 to Alt+9, the pod detail screen for its own keys.
//! - [`view::overlay`] draws the `?` overlay from the rows marked `listed`.
//! - [`view::hint_bar`] draws the bottom bar from the rows with a hint for the screen.
//!
//! Keys with no modifier other than Shift never fire while a text field has the keyboard (the
//! filter, the palette's input, a typed name), so typing `p` does not leave the screen. Chords
//! (Ctrl, Alt) and Esc do, as in the mock.
//!
//! Matching is exact: Alt+1 is not "1", and `L` is not Alt+L or Ctrl+L. (egui's own
//! `consume_key` ignores extra Shift and Alt, which would make them the same.)

mod tabs;
mod types;
mod ux;
pub mod view;
mod wave5;
mod wave6;
mod wave7;

pub use tabs::{SECTIONS, Section, TabPress, take_tab_keys};
pub use types::{Group, HintOn, Scope};
pub use ux::UxAction;

use crate::shell::NavItem;
use egui::{Context, Event, Key, Modifiers};

/// What a key asks for. The owner of the scope decides how; the table only names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Open the command palette.
    OpenPalette,
    /// Open the keyboard map.
    OpenKeymap,
    /// Switch between the light and the dark theme.
    ToggleTheme,
    /// Open the context at this position of the rail (0 is the first).
    SwitchContext(u8),
    /// Go to a screen.
    Go(NavItem),
    /// Move up one row.
    Up,
    /// Move down one row.
    Down,
    /// Open the selected row, or the palette's chosen entry.
    Open,
    /// Put the cursor in the screen's filter box.
    FocusFilter,
    /// Show the selected pod's logs.
    OpenLogs,
    /// Show the pod's YAML.
    ShowYaml,
    /// Ask to delete the selected pod (the confirmation follows; nothing is deleted).
    DeleteSelected,
    /// Go back from a detail to its list.
    Back,
    /// Close the detail panel beside a Deployments, Nodes or other-kinds list.
    CloseDetail,
    /// Close the palette or the keyboard map.
    Close,
    /// Open Edit YAML for the selected row of the list on screen.
    EditYaml,
    /// Show or hide the terminal dock.
    ToggleDock,
    /// Close the Edit YAML screen.
    CloseEditor,
    /// Open a shell in the selected pod (pod exec).
    OpenShell,
    /// Run the Edit YAML screen's server dry run.
    DryRun,
    /// Ask to apply the Edit YAML screen's checked text (the confirmation follows).
    ApplyEdit,
    /// Show or hide the assistant panel (`Ctrl+I`). Nothing is sent to a model by opening it.
    ToggleAssistant,
    /// Lock the window (`Ctrl+L`).
    Lock,
    /// Open Settings (`Ctrl+,`).
    OpenSettings,
    /// A UX recheck key (`C`, `F5`).
    Ux(UxAction),
}

/// One row of the table.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    /// Who listens for it.
    pub scope: Scope,
    /// The overlay column.
    pub group: Group,
    /// The modifiers that must be down, and no others (Shift is ignored for `?`).
    pub modifiers: Modifiers,
    /// The key.
    pub key: Key,
    /// What it asks for.
    pub action: Action,
    /// How the keys are written ("Ctrl+K", "Alt+1…9").
    pub display: &'static str,
    /// What it does, for the overlay.
    pub label: &'static str,
    /// What it does, in two words, for the bottom bar.
    pub short: &'static str,
    /// Where the bottom bar shows it.
    pub hints: &'static [HintOn],
    /// Where the bottom bar shows it under another word (Esc is "Back" on the page, "Close" for
    /// the pane beside the list).
    pub also: (&'static [HintOn], &'static str),
    /// Whether the overlay lists it. A key that shares a row with another (Down with Up, Alt+2
    /// with Alt+1) is not listed twice.
    pub listed: bool,
    /// Whether it fires while a text field has the keyboard.
    pub in_text: bool,
    /// Whether holding the key repeats it.
    pub repeats: bool,
    /// Drawn after the others on the bottom bar (the mock ends it with Search).
    pub bar_order: u8,
}

impl Binding {
    const fn new(
        scope: Scope,
        group: Group,
        modifiers: Modifiers,
        key: Key,
        action: Action,
        display: &'static str,
        label: &'static str,
    ) -> Self {
        Self {
            scope,
            group,
            modifiers,
            key,
            action,
            display,
            label,
            short: label,
            hints: &[],
            also: (&[], ""),
            listed: true,
            in_text: false,
            repeats: false,
            bar_order: 0,
        }
    }

    /// Shown in the bottom bar on `on`, as `short`.
    const fn hint(mut self, on: &'static [HintOn], short: &'static str) -> Self {
        self.hints = on;
        self.short = short;
        self
    }

    /// Also shown in the bottom bar on `on`, as `short`.
    const fn also_hint(mut self, on: &'static [HintOn], short: &'static str) -> Self {
        self.also = (on, short);
        self
    }

    /// The word the bottom bar shows for it on `on`.
    pub fn word(&self, on: HintOn) -> &'static str {
        if self.also.0.contains(&on) {
            self.also.1
        } else {
            self.short
        }
    }

    /// Not a row of its own on the overlay.
    const fn merged(mut self) -> Self {
        self.listed = false;
        self
    }

    /// Fires while a text field has the keyboard.
    const fn in_text(mut self) -> Self {
        self.in_text = true;
        self
    }

    /// Fires again while the key is held.
    const fn bar_last(mut self) -> Self {
        self.bar_order = 1;
        self
    }

    const fn repeats(mut self) -> Self {
        self.repeats = true;
        self
    }

    /// Alt plus a digit: the context at `index`.
    const fn context(key: Key, index: u8, listed: bool) -> Self {
        let binding = Self::new(
            Scope::Contexts,
            Group::Anywhere,
            Modifiers::ALT,
            key,
            Action::SwitchContext(index),
            "Alt+1…9",
            "Switch context",
        )
        .in_text();
        if listed { binding } else { binding.merged() }
    }
}

const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

const HOME: &[HintOn] = &[HintOn::Home];
const POD_LIST: &[HintOn] = &[HintOn::Pods];
const DEPLOYMENT_LIST: &[HintOn] = &[HintOn::Deployments];
const NODE_LIST: &[HintOn] = &[HintOn::Nodes];
const KIND_LIST: &[HintOn] = &[HintOn::Kinds];
const NAMESPACE_LIST: &[HintOn] = &[HintOn::Namespaces];
const DETAIL: &[HintOn] = &[HintOn::Detail];
const PALETTE: &[HintOn] = &[HintOn::Palette];

/// Every binding. The order is the order of the overlay's rows and of the bottom bar's chips.
pub const BINDINGS: &[Binding] = &[
    // Anywhere.
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        Modifiers::COMMAND,
        Key::K,
        Action::OpenPalette,
        "Ctrl+K",
        "Go to",
    )
    .hint(HOME, "Go to")
    .in_text(),
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Questionmark,
        Action::OpenKeymap,
        "?",
        "This list",
    )
    .hint(HOME, "Keys"),
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        CTRL_SHIFT,
        Key::L,
        Action::ToggleTheme,
        "Ctrl+Shift+L",
        "Theme",
    )
    .in_text(),
    Binding::context(Key::Num1, 0, true),
    Binding::context(Key::Num2, 1, false),
    Binding::context(Key::Num3, 2, false),
    Binding::context(Key::Num4, 3, false),
    Binding::context(Key::Num5, 4, false),
    Binding::context(Key::Num6, 5, false),
    Binding::context(Key::Num7, 6, false),
    Binding::context(Key::Num8, 7, false),
    Binding::context(Key::Num9, 8, false),
    Binding::new(
        Scope::PodDetail,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::Back,
        "Esc",
        "Close, one thing per press",
    )
    .hint(DETAIL, "Back")
    .also_hint(POD_LIST, "Close")
    .in_text(),
    // Go, outside text fields.
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::P,
        Action::Go(NavItem::Pods),
        "P",
        "Pods",
    )
    .hint(HOME, "Pods"),
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::D,
        Action::Go(NavItem::Deployments),
        "D",
        "Deployments",
    ),
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::E,
        Action::Go(NavItem::Events),
        "E",
        "Events",
    )
    .hint(HOME, "Events"),
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::X,
        Action::Go(NavItem::Problems),
        "X",
        "Problems",
    ),
    // Lists and detail.
    Binding::new(
        Scope::Pods,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowUp,
        Action::Up,
        "↑ ↓",
        "Rows",
    )
    .hint(POD_LIST, "Rows")
    .repeats(),
    Binding::new(
        Scope::Pods,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowDown,
        Action::Down,
        "↑ ↓",
        "Rows",
    )
    .merged()
    .repeats(),
    Binding::new(
        Scope::Pods,
        Group::Lists,
        Modifiers::NONE,
        Key::Enter,
        Action::Open,
        "Enter",
        "Open",
    )
    .hint(POD_LIST, "Expand"),
    Binding::new(
        Scope::Pods,
        Group::Lists,
        Modifiers::NONE,
        Key::Slash,
        Action::FocusFilter,
        "/",
        "Filter",
    )
    .hint(POD_LIST, "Filter")
    .bar_last(),
    Binding::new(
        Scope::Pods,
        Group::Lists,
        Modifiers::NONE,
        Key::L,
        Action::OpenLogs,
        "L",
        "Logs",
    )
    .hint(POD_LIST, "Logs"),
    Binding::new(
        Scope::PodDetail,
        Group::Lists,
        Modifiers::NONE,
        Key::L,
        Action::OpenLogs,
        "L",
        "Logs",
    )
    .hint(DETAIL, "Logs")
    .merged(),
    Binding::new(
        Scope::PodDetail,
        Group::Lists,
        Modifiers::NONE,
        Key::Y,
        Action::ShowYaml,
        "Y",
        "YAML",
    )
    .hint(DETAIL, "YAML"),
    Binding::new(
        Scope::Pods,
        Group::Lists,
        Modifiers::NONE,
        Key::Delete,
        Action::DeleteSelected,
        "Del",
        "Delete (confirms)",
    )
    .hint(POD_LIST, "Delete"),
    // The keys of a list with a side panel. They share the Pods rows' words, which stand for all
    // three lists on the overlay, so these are `merged` (a test holds the words equal).
    Binding::new(
        Scope::Deployments,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowUp,
        Action::Up,
        "↑ ↓",
        "Rows",
    )
    .hint(DEPLOYMENT_LIST, "Rows")
    .merged()
    .repeats(),
    Binding::new(
        Scope::Deployments,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowDown,
        Action::Down,
        "↑ ↓",
        "Rows",
    )
    .merged()
    .repeats(),
    Binding::new(
        Scope::Deployments,
        Group::Lists,
        Modifiers::NONE,
        Key::Enter,
        Action::Open,
        "Enter",
        "Open",
    )
    .hint(DEPLOYMENT_LIST, "Expand")
    .merged(),
    Binding::new(
        Scope::Deployments,
        Group::Lists,
        Modifiers::NONE,
        Key::Slash,
        Action::FocusFilter,
        "/",
        "Filter",
    )
    .hint(DEPLOYMENT_LIST, "Filter")
    .merged()
    .bar_last(),
    Binding::new(
        Scope::Deployments,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::CloseDetail,
        "Esc",
        "Close, one thing per press",
    )
    .hint(DEPLOYMENT_LIST, "Close")
    .merged(),
    // The keys of a list with a side panel. They share the Pods rows' words, which stand for all
    // three lists on the overlay, so these are `merged` (a test holds the words equal).
    Binding::new(
        Scope::Nodes,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowUp,
        Action::Up,
        "↑ ↓",
        "Rows",
    )
    .hint(NODE_LIST, "Rows")
    .merged()
    .repeats(),
    Binding::new(
        Scope::Nodes,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowDown,
        Action::Down,
        "↑ ↓",
        "Rows",
    )
    .merged()
    .repeats(),
    Binding::new(
        Scope::Nodes,
        Group::Lists,
        Modifiers::NONE,
        Key::Enter,
        Action::Open,
        "Enter",
        "Open",
    )
    .hint(NODE_LIST, "Expand")
    .merged(),
    Binding::new(
        Scope::Nodes,
        Group::Lists,
        Modifiers::NONE,
        Key::Slash,
        Action::FocusFilter,
        "/",
        "Filter",
    )
    .hint(NODE_LIST, "Filter")
    .merged()
    .bar_last(),
    Binding::new(
        Scope::Nodes,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::CloseDetail,
        "Esc",
        "Close, one thing per press",
    )
    .hint(NODE_LIST, "Close")
    .merged(),
    // The keys of the generic lists (`StatefulSets` to Roles): the same five, with the same words.
    Binding::new(
        Scope::Kinds,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowUp,
        Action::Up,
        "↑ ↓",
        "Rows",
    )
    .hint(KIND_LIST, "Rows")
    .also_hint(NAMESPACE_LIST, "Rows")
    .merged()
    .repeats(),
    Binding::new(
        Scope::Kinds,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowDown,
        Action::Down,
        "↑ ↓",
        "Rows",
    )
    .merged()
    .repeats(),
    Binding::new(
        Scope::Kinds,
        Group::Lists,
        Modifiers::NONE,
        Key::Enter,
        Action::Open,
        "Enter",
        "Open",
    )
    .hint(KIND_LIST, "Open")
    .also_hint(NAMESPACE_LIST, "Scope to it")
    .merged(),
    Binding::new(
        Scope::Kinds,
        Group::Lists,
        Modifiers::NONE,
        Key::Slash,
        Action::FocusFilter,
        "/",
        "Filter",
    )
    .hint(KIND_LIST, "Search")
    .also_hint(NAMESPACE_LIST, "Filter")
    .merged()
    .bar_last(),
    Binding::new(
        Scope::Kinds,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::CloseDetail,
        "Esc",
        "Close, one thing per press",
    )
    .hint(KIND_LIST, "Close")
    .merged(),
    // The palette, while it is open.
    Binding::new(
        Scope::Palette,
        Group::Anywhere,
        Modifiers::NONE,
        Key::ArrowUp,
        Action::Up,
        "↑↓",
        "Move",
    )
    .hint(PALETTE, "move")
    .merged()
    .in_text()
    .repeats(),
    Binding::new(
        Scope::Palette,
        Group::Anywhere,
        Modifiers::NONE,
        Key::ArrowDown,
        Action::Down,
        "↑↓",
        "Move",
    )
    .merged()
    .in_text()
    .repeats(),
    Binding::new(
        Scope::Palette,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Enter,
        Action::Open,
        "Enter",
        "Open",
    )
    .hint(PALETTE, "open")
    .merged()
    .in_text(),
    Binding::new(
        Scope::Palette,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::Close,
        "Esc",
        "Close",
    )
    .hint(PALETTE, "close")
    .merged()
    .in_text(),
    // The keyboard map, while it is open.
    Binding::new(
        Scope::Overlay,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::Close,
        "Esc",
        "Close",
    )
    .merged()
    .in_text(),
    Binding::new(
        Scope::Overlay,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Questionmark,
        Action::Close,
        "?",
        "Close",
    )
    .merged(),
];

/// Every binding: [`BINDINGS`], then the Wave 5 and 6 ones (they sit after the others in the overlay's
/// columns and the bottom bar).
pub fn all() -> impl Iterator<Item = &'static Binding> {
    BINDINGS
        .iter()
        .chain(wave5::BINDINGS)
        .chain(wave6::BINDINGS)
        .chain(wave7::BINDINGS)
        .chain(ux::BINDINGS)
}

/// Whether `event` is a press of `binding`'s key with exactly its modifiers.
fn matches(event: &Event, binding: &Binding) -> bool {
    pressed(event, binding.key, binding.modifiers, binding.repeats)
}

/// Whether `event` is a press of `want` with exactly `modifiers` (a held key only if `repeats`).
fn pressed(event: &Event, want: Key, modifiers: Modifiers, repeats: bool) -> bool {
    let Event::Key {
        key,
        pressed: true,
        repeat,
        modifiers: down,
        ..
    } = event
    else {
        return false;
    };
    if *key != want || (*repeat && !repeats) {
        return false;
    }
    // `?` is Shift+/ on most layouts: the key already says it.
    let mut down = *down;
    if want == Key::Questionmark {
        down.shift = false;
    }
    down.matches_exact(modifiers)
}

/// Where [`set_modal`] keeps its flag.
const MODAL: &str = "keymap-modal";

/// Tells the keymap whether a modal is open, from now until the next call. The app sets it at
/// the start of every frame.
pub fn set_modal(ctx: &Context, open: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(MODAL), open));
}

/// Whether a modal is open, as the app last said ([`set_modal`]).
pub fn modal_open(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::new(MODAL)))
        .unwrap_or(false)
}

/// Consumes this frame's presses of the bindings in `scopes` and returns their actions, in the
/// table's order, one per press. Bindings that do not fire while typing are skipped when a text
/// field has the keyboard (and then their keys are left for the field).
pub fn take(ctx: &Context, scopes: &[Scope]) -> Vec<Action> {
    let typing = ctx.text_edit_focused();
    let modal = ctx
        .data(|data| data.get_temp::<bool>(egui::Id::new(MODAL)))
        .unwrap_or(false);
    ctx.input_mut(|input| {
        let mut actions = Vec::new();
        for binding in all() {
            let blocked =
                (typing && !binding.in_text) || (modal && !binding.scope.works_under_modal());
            if !scopes.contains(&binding.scope) || blocked {
                continue;
            }
            input.events.retain(|event| {
                let hit = matches(event, binding);
                if hit {
                    actions.push(binding.action);
                }
                !hit
            });
        }
        actions
    })
}

/// The bindings the overlay lists, in the given group, in table order.
pub fn listed(group: Group) -> impl Iterator<Item = &'static Binding> {
    all().filter(move |b| b.listed && b.group == group)
}

/// The bindings the bottom bar shows on `on`, in table order.
pub fn hints(on: HintOn) -> impl Iterator<Item = &'static Binding> {
    let mut all: Vec<&'static Binding> = all()
        .filter(|b| b.hints.contains(&on) || b.also.0.contains(&on))
        .collect();
    all.sort_by_key(|b| b.bar_order);
    all.into_iter()
}

#[cfg(test)]
mod tests;
