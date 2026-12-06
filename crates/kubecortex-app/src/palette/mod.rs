//! The command palette (`openPalette` in `design/mock/index.html`): `Ctrl+K` opens a centred
//! overlay with one input and a list. It searches the screens that exist, the pods and
//! deployments the open context's watches hold (as `namespace/name`), and the contexts. A `>`
//! first switches to commands.
//!
//! The palette decides nothing about the cluster. It returns a [`Choice`]; the app carries it
//! out, and a command that changes something (deleting a pod) goes through the same
//! confirmation as the key does (rule A4). Everything listed comes from the watches' latest
//! results as given (rule C5), and results are ordered by score, then kind, then name (rule
//! A7). The list is virtualised: ten thousand pods cost the visible rows, not the whole list.

mod matcher;
mod view;

use crate::keymap::Action;
use crate::shell::{ContextView, NAV_GROUPS, NavItem};
use crate::theme::Theme;
use egui::Context;
use kubecortex_core::{ContextId, DeploymentRow, PodRow};

pub use view::PLACEHOLDER;

/// What the palette is searching, as of this frame.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// Every listed context, in kubeconfig order (Alt+1 is the first).
    pub contexts: &'a [ContextView],
    /// The open context.
    pub current: Option<&'a ContextId>,
    /// The pods of the open context in the current scope (empty before the first answer).
    pub pods: &'a [PodRow],
    /// The deployments of the open context in the current scope (empty before the first answer).
    pub deployments: &'a [DeploymentRow],
    /// The pod the commands "open logs" and "delete" act on: the selected one, or the one whose
    /// detail is open, as (namespace, name).
    pub subject: Option<(&'a str, &'a str)>,
    /// Whether the command "Edit YAML" has an object to act on: the selected row of the list on
    /// show, or the open pod.
    pub can_edit: bool,
    /// Goes up whenever `pods` or `deployments` changed, so the palette knows to search again
    /// while it is open (`Watch::generation` summed).
    pub stamp: u64,
    /// Why Lock cannot run now (the system offers no sign-in), or `None` when it can.
    pub lock_blocked: Option<&'static str>,
    /// Whether the MCP server is listening (for "Stop the MCP server").
    pub mcp_on: bool,
}

/// What the user picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Open a screen.
    Screen(NavItem),
    /// Open a pod's detail.
    Pod {
        /// The pod's namespace.
        namespace: String,
        /// The pod's name.
        name: String,
    },
    /// Open the Deployments screen (the mock does the same for a deployment).
    Deployment {
        /// The deployment's namespace.
        namespace: String,
        /// The deployment's name.
        name: String,
    },
    /// Open a context.
    Context(ContextId),
    /// Run a command.
    Command(Command),
}

/// The commands behind `>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Switch between the light and the dark theme.
    ToggleTheme,
    /// Show the keyboard map.
    ShowKeymap,
    /// Open a context (the same as Alt plus its number).
    SwitchContext(ContextId),
    /// Show the logs of the pod the commands act on.
    OpenLogs,
    /// Ask to delete the pod the commands act on. The confirmation opens; nothing is deleted.
    DeletePod,
    /// Open Edit YAML for the selected object. Nothing is read or sent until the screen asks.
    EditYaml,
    /// Show or hide the terminal dock.
    ToggleDock,
    /// Show the assistant panel. Nothing is sent to a model by opening it (rule D6).
    AskAssistant,
    /// Lock the window until system sign-in.
    Lock,
    /// Open the "Ask in your AI CLI" dialog about the current object, or the context.
    AskAiCli,
    /// Stop the MCP server now.
    StopMcp,
    /// Open Settings > AI tools > MCP server.
    McpSettings,
}

/// What kind of thing an entry is. The order is the order of equal scores (rule A7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Screen,
    Context,
    Pod,
    Deployment,
    Command,
}

/// One searchable line.
#[derive(Debug, Clone)]
struct Entry {
    choice: Choice,
    rank: Rank,
    icon: &'static str,
    label: String,
    /// The grey words at the right ("Pod in checkout").
    kind: String,
    /// What the query is matched against.
    text: String,
    /// Why the entry cannot run now, shown in place of `kind`.
    unavailable: Option<&'static str>,
}

/// The stamp, the subject and the query the entries were built from.
type BuiltFor = (u64, Option<(String, String)>, String);

/// The open palette's state.
#[derive(Debug, Clone)]
struct OpenState {
    query: String,
    /// Index into `shown`.
    selected: usize,
    entries: Vec<Entry>,
    /// Indices into `entries`, best first.
    shown: Vec<usize>,
    /// What `entries` and `shown` were built from.
    built_for: Option<BuiltFor>,
    /// Set until the input has taken the keyboard.
    focus: bool,
    /// The selection moved by key: keep it in view.
    follow: bool,
    /// The list's scroll position and height last frame, to keep the selection in view.
    scroll: f32,
    viewport: f32,
}

/// The command palette: closed, or open with a query.
#[derive(Debug, Clone, Default)]
pub struct Palette {
    open: Option<OpenState>,
}

impl Palette {
    /// A closed palette.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether it is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens it with an empty query. Already open: nothing changes.
    pub fn open(&mut self) {
        if self.open.is_none() {
            self.open = Some(OpenState {
                query: String::new(),
                selected: 0,
                entries: Vec::new(),
                shown: Vec::new(),
                built_for: None,
                focus: true,
                follow: false,
                scroll: 0.0,
                viewport: 0.0,
            });
        }
    }

    /// Closes it and forgets the query.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// The text in the input, when open.
    pub fn query(&self) -> Option<&str> {
        self.open.as_ref().map(|state| state.query.as_str())
    }

    /// The labels of the listed entries, best first, when open. For tests.
    pub fn listed_labels(&self) -> Vec<&str> {
        self.open.as_ref().map_or_else(Vec::new, |state| {
            state
                .shown
                .iter()
                .filter_map(|i| state.entries.get(*i))
                .map(|e| e.label.as_str())
                .collect()
        })
    }

    /// Draws the palette if it is open. `keys` are the actions of [`crate::keymap::Scope::Palette`]
    /// taken this frame. Returns what was picked, and closes.
    pub fn show(
        &mut self,
        ctx: &Context,
        theme: &Theme,
        source: &Source<'_>,
        keys: &[Action],
    ) -> Option<Choice> {
        let state = self.open.as_mut()?;
        state.refresh(source);
        let mut picked = None;
        let mut close = false;
        for key in keys {
            match key {
                Action::Up => state.step(-1),
                Action::Down => state.step(1),
                Action::Open => picked = state.chosen().or(picked),
                Action::Close => close = true,
                Action::OpenPalette
                | Action::OpenKeymap
                | Action::ToggleTheme
                | Action::SwitchContext(_)
                | Action::Go(_)
                | Action::FocusFilter
                | Action::OpenLogs
                | Action::ShowYaml
                | Action::EditYaml
                | Action::ToggleDock
                | Action::CloseEditor
                | Action::OpenShell
                | Action::DryRun
                | Action::ApplyEdit
                | Action::ToggleAssistant
                | Action::Lock
                | Action::OpenSettings
                | Action::Ux(_)
                | Action::DeleteSelected
                | Action::Back
                | Action::CloseDetail => {}
            }
        }
        if picked.is_none() && !close {
            let outcome = view::draw(ctx, theme, state, source);
            picked = outcome.picked;
            close = outcome.close;
        }
        if picked.is_some() || close {
            self.open = None;
        }
        picked
    }
}

impl OpenState {
    /// Searches again if the query, the watches or the subject changed since the last time.
    fn refresh(&mut self, source: &Source<'_>) {
        let subject = source
            .subject
            .map(|(namespace, name)| (namespace.to_owned(), name.to_owned()));
        let key = (source.stamp, subject, self.query.clone());
        if self.built_for.as_ref() == Some(&key) {
            return;
        }
        let before = self.chosen_entry().map(|e| e.choice.clone());
        let rebuild = self
            .built_for
            .as_ref()
            .is_none_or(|(stamp, subject, _)| *stamp != key.0 || *subject != key.1);
        if rebuild {
            self.entries = entries(source);
        }
        self.shown = search(&self.entries, &self.query);
        let query_changed = self.built_for.as_ref().is_none_or(|(_, _, q)| *q != key.2);
        self.built_for = Some(key);
        // Keep the same entry selected when only the lists moved under it; a new query starts at
        // the top.
        self.selected = if query_changed {
            0
        } else {
            before
                .and_then(|choice| {
                    self.shown
                        .iter()
                        .position(|i| self.entries.get(*i).is_some_and(|e| e.choice == choice))
                })
                .unwrap_or(0)
        };
        self.follow = true;
    }

    fn step(&mut self, by: i32) {
        let last = self.shown.len().saturating_sub(1);
        let moved = i64::try_from(self.selected)
            .unwrap_or(i64::MAX)
            .saturating_add(i64::from(by));
        self.selected = usize::try_from(moved.max(0)).unwrap_or(0).min(last);
        self.follow = true;
    }

    fn chosen_entry(&self) -> Option<&Entry> {
        self.shown
            .get(self.selected)
            .and_then(|i| self.entries.get(*i))
    }

    /// The selected entry's choice, unless it cannot run now.
    fn chosen(&self) -> Option<Choice> {
        self.chosen_entry()
            .filter(|e| e.unavailable.is_none())
            .map(|e| e.choice.clone())
    }
}

/// Whether the query asks for commands, and the text to match.
fn parse(query: &str) -> (bool, &str) {
    match query.trim_start().strip_prefix('>') {
        Some(rest) => (true, rest),
        None => (false, query),
    }
}

/// Indices of the entries that match `query`, best first: score, then kind, then name, then the
/// grey words (rule A7).
/// An entry's score: a match in its own name outranks one only in its path. The namespace is a
/// fallback at a quarter of the weight, so `pay` lists `payments-gateway` before `fraud-score-1`
/// (which matches only through the namespace `payments`).
fn rank_score(query: &str, entry: &Entry) -> Option<u32> {
    matcher::score(query, &entry.label)
        .or_else(|| matcher::score(query, &entry.text).map(|s| s / 4))
}

fn search(entries: &[Entry], query: &str) -> Vec<usize> {
    let (commands, text) = parse(query);
    let mut scored: Vec<(u32, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| (e.rank == Rank::Command) == commands)
        .filter_map(|(i, e)| rank_score(text, e).map(|s| (s, i)))
        .collect();
    scored.sort_by(|(sa, a), (sb, b)| {
        let (Some(a), Some(b)) = (entries.get(*a), entries.get(*b)) else {
            return std::cmp::Ordering::Equal;
        };
        // What cannot run now goes last, so the first row is always one Enter can run.
        a.unavailable
            .is_some()
            .cmp(&b.unavailable.is_some())
            .then_with(|| sb.cmp(sa))
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    scored.into_iter().map(|(_, i)| i).collect()
}

/// Every entry the palette could list.
fn entries(source: &Source<'_>) -> Vec<Entry> {
    use egui_phosphor::regular::SWAP;
    let mut out = Vec::new();
    for item in NAV_GROUPS
        .iter()
        .flat_map(|(_, items)| items.iter().copied())
    {
        if item.is_built() {
            out.push(Entry {
                choice: Choice::Screen(item),
                rank: Rank::Screen,
                icon: item.icon(),
                label: item.title().to_owned(),
                kind: "Screen".to_owned(),
                text: item.title().to_owned(),
                unavailable: None,
            });
        }
    }
    for pod in source.pods {
        out.push(Entry {
            choice: Choice::Pod {
                namespace: pod.namespace.clone(),
                name: pod.name.clone(),
            },
            rank: Rank::Pod,
            icon: crate::theme::icons::CUBE,
            label: pod.name.clone(),
            kind: format!("Pod in {}", pod.namespace),
            text: format!("{}/{}", pod.namespace, pod.name),
            unavailable: None,
        });
    }
    for deployment in source.deployments {
        out.push(Entry {
            choice: Choice::Deployment {
                namespace: deployment.namespace.clone(),
                name: deployment.name.clone(),
            },
            rank: Rank::Deployment,
            icon: crate::theme::icons::STACK,
            label: deployment.name.clone(),
            kind: format!("Deployment in {}", deployment.namespace),
            text: format!("{}/{}", deployment.namespace, deployment.name),
            unavailable: None,
        });
    }
    for context in source.contexts {
        let label = format!("Switch to {}", context.name);
        // The kubeconfig name is searchable and shown when it differs from the short name.
        let (text, kind) = if context.full == context.name {
            (label.clone(), "Context".to_owned())
        } else {
            (
                format!("{label} {}", context.full),
                format!("Context, {}", context.full),
            )
        };
        out.push(Entry {
            choice: Choice::Context(context.id.clone()),
            rank: Rank::Context,
            icon: SWAP,
            text,
            label,
            kind,
            unavailable: None,
        });
    }
    out.extend(commands(source));
    out
}

/// The commands, with the reason one cannot run now.
fn commands(source: &Source<'_>) -> Vec<Entry> {
    use egui_phosphor::regular::{COMMAND, SWAP};
    let icon = COMMAND;
    let command = |command: Command, label: String, unavailable: Option<&'static str>| Entry {
        choice: Choice::Command(command),
        rank: Rank::Command,
        icon,
        text: label.clone(),
        label,
        kind: "Command".to_owned(),
        unavailable,
    };
    let no_pod = source
        .subject
        .is_none()
        .then_some("Select a pod in Pods first");
    let mut out = vec![
        command(Command::ToggleTheme, "Toggle theme".to_owned(), None),
        command(Command::ShowKeymap, "Show keyboard map".to_owned(), None),
        command(
            Command::OpenLogs,
            "Open logs of selected pod".to_owned(),
            no_pod,
        ),
        command(Command::DeletePod, "Delete selected pod".to_owned(), no_pod),
        command(
            Command::EditYaml,
            "Edit YAML of selected object".to_owned(),
            (!source.can_edit).then_some("Select a row first"),
        ),
        command(Command::ToggleDock, "Toggle terminal dock".to_owned(), None),
        command(Command::AskAssistant, "Ask the assistant".to_owned(), None),
        command(Command::Lock, "Lock".to_owned(), source.lock_blocked),
    ];
    for (index, context) in source.contexts.iter().enumerate() {
        let open = source.current == Some(&context.id);
        let mut entry = command(
            Command::SwitchContext(context.id.clone()),
            format!("Switch context {}: {}", index + 1, context.name),
            open.then_some("Already open"),
        );
        entry.icon = SWAP;
        out.push(entry);
    }
    // The AI tools' commands (the mock's Go to list), after the context switches.
    out.push(command(
        Command::AskAiCli,
        "Ask in your AI CLI (current object)".to_owned(),
        source.current.is_none().then_some("Open a context first"),
    ));
    // Listed only while the server runs: there is nothing to stop otherwise.
    if source.mcp_on {
        out.push(command(
            Command::StopMcp,
            "Stop the MCP server".to_owned(),
            None,
        ));
    }
    out.push(command(
        Command::McpSettings,
        "MCP server settings".to_owned(),
        None,
    ));
    out
}

#[cfg(test)]
mod tests;
