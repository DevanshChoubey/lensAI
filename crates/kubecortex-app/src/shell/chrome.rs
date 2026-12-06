//! What the window's chrome needs from the app each frame, kept in the egui context so the hint
//! bar (drawn first, from a shared borrow of the app) can tell the shell without a new field on
//! [`super::ShellView`] (Wave 19: U9, U11, U18).
//!
//! The app publishes a [`Frame`] before the shell draws; the shell publishes back whether the
//! screen's header row already says how fresh the list is, for the frame after.

use super::NavItem;
use egui::{Context, Id};

/// A sidebar entry's count: a neutral total and a red count of what is bad, worked out by the
/// engine, never by the shell (rule C5). One data source feeds both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavCount {
    /// How many there are. `None` draws no total (Problems has no total).
    pub total: Option<usize>,
    /// How many are bad. 0 draws no red count.
    pub bad: usize,
    /// What the total counts, for the tooltip ("pods in the namespaces shown").
    pub total_of: String,
    /// What the red count counts, for the tooltip ("not ready").
    pub bad_of: String,
}

impl NavCount {
    /// The tooltip and accessible name: what is counted, in words ("15 pods in the namespaces
    /// shown, 4 not ready").
    pub fn words(&self) -> String {
        let total = self.total.map(|n| format!("{n} {}", self.total_of));
        let bad = (self.bad > 0).then(|| format!("{} {}", self.bad, self.bad_of));
        match (total, bad) {
            (Some(total), Some(bad)) => format!("{total}, {bad}"),
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => String::new(),
        }
    }
}

/// How wide the sidebar is drawn (Wave 19 U21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarLayout {
    /// Icons and labels, 232 px.
    #[default]
    Full,
    /// Icons only, 52 px (Ctrl+B).
    Icons,
}

impl SidebarLayout {
    /// The other layout.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Full => Self::Icons,
            Self::Icons => Self::Full,
        }
    }
}

/// What the app tells the shell before it draws a frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frame {
    /// Settings is open in the main sheet: the sidebar stays (PR 56 review, which replaced U11's
    /// dropped sidebar), but the bar draws no namespace field of its own.
    pub settings_open: bool,
    /// The counts the sidebar shows, by entry. Problems is the shell's own badge.
    pub counts: Vec<(NavItem, NavCount)>,
}

/// The SRE twin link's count, as `Api::twin_status` gave it (rule C5: the shell counts nothing).
/// The link itself waits for the twin screen (PR 56 review); the count's rules are kept for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TwinCount {
    /// Open incidents and how many of them are high severity.
    pub open: kubecortex_core::OpenCount,
    /// The twin is not running (not started this session, or paused): the stored incidents are
    /// still counted, but never drawn red (the mock's `idleTw()`).
    pub idle: bool,
}

impl TwinCount {
    /// The count `Api::twin_status` reports: its open incidents, idle unless the twin runs.
    pub fn of(view: &kubecortex_core::TwinView) -> Self {
        let idle = match view.run {
            kubecortex_core::TwinRun::Running => false,
            kubecortex_core::TwinRun::NotStarted | kubecortex_core::TwinRun::Paused => true,
        };
        Self {
            open: view.open,
            idle,
        }
    }

    /// Whether the figure is drawn red: an open incident is high severity and the twin runs
    /// (Wave 28: "red when an incident is high severity").
    pub const fn is_bad(&self) -> bool {
        self.open.high > 0 && !self.idle
    }

    /// The tooltip and accessible name: "6 open incidents, 1 high severity".
    pub fn words(&self) -> String {
        let total = self.open.total;
        let noun = if total == 1 { "incident" } else { "incidents" };
        let idle = if self.idle { ", twin not running" } else { "" };
        match self.open.high {
            0 => format!("{total} open {noun}{idle}"),
            high => format!("{total} open {noun}, {high} high severity{idle}"),
        }
    }
}

fn frame_id() -> Id {
    Id::new("shell-chrome-frame")
}

fn header_id() -> Id {
    Id::new("shell-chrome-header-state")
}

/// Hands the shell this frame's [`Frame`]. Call before [`super::Shell::show`].
pub fn publish(ctx: &Context, frame: Frame) {
    ctx.data_mut(|data| data.insert_temp(frame_id(), frame));
}

/// The last published [`Frame`], or the default (sidebar shown, no counts).
pub(super) fn current(ctx: &Context) -> Frame {
    ctx.data(|data| data.get_temp::<Frame>(frame_id()))
        .unwrap_or_default()
}

/// Records whether the screen drawn this frame shows its freshness in the header row.
pub(super) fn set_header_state(ctx: &Context, shown: bool) {
    ctx.data_mut(|data| data.insert_temp(header_id(), shown));
}

/// Whether the header row of the screen drawn last frame shows the freshness state; if so the
/// status bar does not repeat it (U18, owner decision 4).
pub fn header_has_state(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(header_id()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from the mock's W19_BAD copy: the tooltip is "<bad> <what>"; with a
    // total the words give both figures in one line.
    #[test]
    fn the_words_say_what_each_figure_counts() {
        let both = NavCount {
            total: Some(15),
            bad: 4,
            total_of: "pods in the namespaces shown".to_owned(),
            bad_of: "not ready".to_owned(),
        };
        assert_eq!(both.words(), "15 pods in the namespaces shown, 4 not ready");
        let only_bad = NavCount {
            total: None,
            bad: 5,
            total_of: String::new(),
            bad_of: "problems".to_owned(),
        };
        assert_eq!(only_bad.words(), "5 problems");
        let empty = NavCount {
            total: Some(0),
            bad: 0,
            total_of: "pods in the namespaces shown".to_owned(),
            bad_of: "not ready".to_owned(),
        };
        assert_eq!(empty.words(), "0 pods in the namespaces shown");
    }
}
