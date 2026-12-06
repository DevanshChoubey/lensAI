//! Copy files (F1 to F4 of Wave 24; the `cp-` states of `W24_DLG` in `design/mock/index.html`).
//! Copying out of a pod only reads it, so it runs here; copying into one changes it, so this
//! dialog only says what, and the operator confirmation asks (rule A4).

use super::ContextChip;
use super::form::{self, Containers, Do, Look};
use super::view::{Target, Tone, Words, notice, target_grid_of};
use crate::screens::settings::widgets::{Item, seg_items};
use crate::theme::Theme;
use crate::tick::tick;
use egui::{Context, RichText, Ui};
use kubecortex_api::{
    Api, Clash, ClashAnswer, CopyEnd, CopyRequest, CopyView, Transfer, UploadRequest, size_words,
};
use kubecortex_core::{ObjectRef, age_since};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What the dialog asks of the app.
#[derive(Debug)]
pub(crate) enum CopyAsk {
    /// It is over.
    Close,
    /// Confirm this copy into the pod.
    Upload(UploadRequest),
}

/// A button of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Close,
    Start,
    Stop,
    Again,
    Answer(ClashAnswer),
}

/// The copy dialog of one pod.
pub(crate) struct CopyDialog {
    pod: ObjectRef,
    chip: ContextChip,
    containers: Containers,
    /// Whether it copies into the pod.
    into_pod: bool,
    remote: String,
    folder: String,
    local: String,
    target: String,
    all: bool,
    running: Option<Transfer>,
}

impl std::fmt::Debug for CopyDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CopyDialog")
            .field("pod", &self.pod)
            .finish_non_exhaustive()
    }
}

impl CopyDialog {
    /// Opens it for `pod` and reads the pod's containers.
    pub(crate) fn open(api: &Api, pod: ObjectRef, chip: ContextChip) -> Self {
        Self {
            containers: Containers::read(api, &pod),
            pod,
            chip,
            into_pod: false,
            remote: String::new(),
            folder: "~/Downloads".to_owned(),
            local: String::new(),
            target: "/tmp".to_owned(),
            all: false,
            running: None,
        }
    }

    /// Whether a copy is under way.
    pub(crate) fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|t| t.view().end.is_none())
    }

    /// Draws it and carries out what was pressed.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        theme: &Theme,
        api: &Api,
        now: SystemTime,
    ) -> Option<CopyAsk> {
        self.containers.poll();
        // The read and the copy answer on their own: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let view = self.running.as_ref().map(Transfer::view);
        let pressed = match &view {
            None => self.form(ctx, theme),
            Some(CopyView { end: Some(end), .. }) => self.ended(ctx, theme, view.as_ref(), end),
            Some(CopyView {
                asking: Some(clash),
                ..
            }) => self.asking(ctx, theme, clash, now),
            Some(view) => self.progress(ctx, theme, view),
        };
        match pressed? {
            Press::Close => return Some(CopyAsk::Close),
            Press::Start => return self.start(api),
            Press::Stop => {
                if let Some(running) = &self.running {
                    running.stop();
                }
            }
            Press::Again => self.running = None,
            Press::Answer(answer) => {
                if let Some(running) = &self.running {
                    running.answer(answer, self.all);
                }
                self.all = false;
            }
        }
        None
    }

    fn start(&mut self, api: &Api) -> Option<CopyAsk> {
        let container = self.containers.chosen.clone()?;
        let pod = self.pod.clone();
        if self.into_pod {
            return Some(CopyAsk::Upload(UploadRequest {
                pod,
                container,
                from: full_path(self.local.trim()),
                into: self.target.trim().to_owned(),
            }));
        }
        self.running = Some(api.copy_from(CopyRequest {
            pod,
            container,
            path: self.remote.trim().to_owned(),
            into: full_path(self.folder.trim()),
        }));
        None
    }

    /// The box that names the pod.
    fn target(&self, ui: &mut Ui, theme: &Theme) {
        let target = Target {
            namespace: self.pod.namespace.as_deref(),
            kind: self.pod.kind.as_str(),
            name: &self.pod.name,
        };
        target_grid_of(ui, theme, &self.chip, &target, false);
    }

    fn form(&mut self, ctx: &Context, theme: &Theme) -> Option<Press> {
        let (first, second) = if self.into_pod {
            (&self.local, &self.target)
        } else {
            (&self.remote, &self.folder)
        };
        let filled = !first.trim().is_empty() && !second.trim().is_empty();
        let buttons = [
            Do {
                words: if self.into_pod { "Next" } else { "Copy" },
                look: Look::Go,
                on: filled && self.containers.chosen.is_some(),
                does: Press::Start,
            },
            cancel(),
        ];
        let words = words("Copy files", Tone::Info);
        let bar = (&buttons[..], Some(Press::Close));
        form::show(ctx, theme, ("copy-dialog", &words), bar, |ui| {
            let items = [("From the pod", false), ("To the pod", true)].map(|(label, way)| Item {
                label,
                pressed: self.into_pod == way,
                off: None,
            });
            if let Some(way) = seg_items(ui, theme, &items, None) {
                self.into_pod = way == 1;
            }
            self.target(ui, theme);
            self.containers.show(ui, theme, ("Container", None));
            let (one, two, hint) = if self.into_pod {
                (
                    ("File or folder on this computer", &mut self.local),
                    ("Folder in the container", &mut self.target),
                    "Changes the container, so Next asks you to confirm.",
                )
            } else {
                (
                    ("File or folder in the container", &mut self.remote),
                    ("Save in this folder", &mut self.folder),
                    "Reads only. Nothing in the pod changes, and a file you already have is never \
                     replaced without asking.",
                )
            };
            let enter = form::text(ui, theme, one.0, one.1);
            let enter = form::text(ui, theme, two.0, two.1) || enter;
            form::hint(ui, theme, hint);
            enter
        })
    }

    fn progress(&self, ctx: &Context, theme: &Theme, view: &CopyView) -> Option<Press> {
        let buttons = [Do {
            words: "Stop",
            look: Look::Plain,
            on: true,
            does: Press::Stop,
        }];
        let words = words("Copying from the pod", Tone::Info);
        // Esc would end a long copy by accident: only Stop does.
        let bar = (&buttons[..], None);
        form::show(ctx, theme, ("copy-dialog", &words), bar, |ui| {
            self.target(ui, theme);
            let so_far = format!("{}, {} so far", files(view.files), size_words(view.bytes));
            ui.label(RichText::new(so_far).color(theme.palette.ink));
            let current = view
                .current
                .as_deref()
                .unwrap_or("Waiting for the first file");
            let hint = "The total is not known until the container has sent everything.".to_owned();
            form::hint(ui, theme, &format!("{current}. {hint}"));
            false
        })
    }

    fn asking(
        &mut self,
        ctx: &Context,
        theme: &Theme,
        clash: &Clash,
        now: SystemTime,
    ) -> Option<Press> {
        let button = |words, look, answer| Do {
            words,
            look,
            on: true,
            does: Press::Answer(answer),
        };
        let buttons = [
            button("Keep both", Look::Go, ClashAnswer::KeepBoth),
            button("Replace", Look::Danger, ClashAnswer::Replace),
            button("Skip", Look::Plain, ClashAnswer::Skip),
            Do {
                words: "Stop",
                look: Look::Plain,
                on: true,
                does: Press::Stop,
            },
        ];
        let name = clash.path.file_name().unwrap_or_default();
        let words = words(&format!("Replace {}?", name.to_string_lossy()), Tone::Warn);
        let bar = (&buttons[..], None);
        form::show(ctx, theme, ("copy-dialog", &words), bar, |ui| {
            let changed = clash.changed.map_or_else(String::new, |at| {
                format!(", changed {} ago", age_since(at, now))
            });
            let line = format!(
                "{} is already on this computer ({}{changed}). The pod's file is {}.",
                short_path(&clash.path),
                size_words(clash.here),
                size_words(clash.there)
            );
            notice(ui, theme, Tone::Info, &[line]);
            let words = "Do the same for every file that exists";
            self.all ^= tick(ui, &theme.palette, self.all, words);
            false
        })
    }

    fn ended(
        &self,
        ctx: &Context,
        theme: &Theme,
        view: Option<&CopyView>,
        end: &CopyEnd,
    ) -> Option<Press> {
        let view = view?;
        let (title, tone, again) = match end {
            CopyEnd::Complete { unread, .. } => {
                let copied = files(view.files);
                let title = match view.skipped_count {
                    0 => format!("Copied {copied}"),
                    skipped => format!("Copied {copied}, {skipped} skipped"),
                };
                let whole = unread.is_empty() && view.skipped_count == 0;
                (title, if whole { Tone::Info } else { Tone::Warn }, None)
            }
            CopyEnd::NoTar => (
                "Nothing was copied".to_owned(),
                Tone::Bad,
                Some("Pick another"),
            ),
            CopyEnd::Stopped { .. } => ("Copy stopped".to_owned(), Tone::Warn, Some("Try again")),
            CopyEnd::Failed(_) => (
                "Nothing was copied".to_owned(),
                Tone::Bad,
                Some("Try again"),
            ),
        };
        let mut buttons = vec![Do {
            words: "Close",
            look: Look::Plain,
            on: true,
            does: Press::Close,
        }];
        if let Some(words) = again {
            let does = Press::Again;
            buttons.insert(
                0,
                Do {
                    words,
                    look: Look::Go,
                    on: true,
                    does,
                },
            );
        }
        let words = words(&title, tone);
        let bar = (&buttons[..], Some(Press::Close));
        form::show(ctx, theme, ("copy-dialog", &words), bar, |ui| {
            self.target(ui, theme);
            let saved = outcome(ui, theme, view, end);
            if let Some(saved) = saved {
                let text = format!("Saved in {}", short_path(saved));
                let text = RichText::new(text).color(theme.palette.ink);
                ui.add(egui::Label::new(text).wrap());
            }
            skipped(ui, theme, view);
            false
        })
    }
}

/// Says how the copy ended. Where it is saved, when it was.
fn outcome<'a>(
    ui: &mut Ui,
    theme: &Theme,
    view: &CopyView,
    end: &'a CopyEnd,
) -> Option<&'a std::path::PathBuf> {
    match end {
        CopyEnd::Complete { saved, unread } => {
            if !unread.is_empty() {
                let mut lines = vec!["The container could not read everything:".to_owned()];
                lines.extend(unread.iter().cloned());
                notice(ui, theme, Tone::Warn, &lines);
            }
            Some(saved)
        }
        CopyEnd::NoTar => {
            let line = "This container has no tar, which copying needs. Pick another \
                        container of this pod.";
            notice(ui, theme, Tone::Bad, &[line.to_owned()]);
            None
        }
        CopyEnd::Stopped { reason, removed } => {
            let mut lines = vec![reason.clone()];
            lines.push(format!(
                "{} copied before that are complete.",
                files(view.files)
            ));
            if let Some(file) = removed {
                lines.push(format!("{file} was half copied and has been removed."));
            }
            lines.push("The rest was not copied.".to_owned());
            notice(ui, theme, Tone::Bad, &lines);
            None
        }
        CopyEnd::Failed(error) => {
            notice(ui, theme, Tone::Bad, std::slice::from_ref(&error.message));
            None
        }
    }
}

/// The entries that were not written, each with its reason.
fn skipped(ui: &mut Ui, theme: &Theme, view: &CopyView) {
    if view.skipped.is_empty() {
        return;
    }
    let line = |s: &kubecortex_api::Skipped| format!("{}: {}", s.path, s.why);
    let mut lines: Vec<String> = view.skipped.iter().map(line).collect();
    let shown = u64::try_from(lines.len()).unwrap_or(u64::MAX);
    if view.skipped_count > shown {
        lines.push(format!(
            "{} more are not listed.",
            view.skipped_count.saturating_sub(shown)
        ));
    }
    notice(ui, theme, Tone::Warn, &lines);
}

fn words(title: &str, tone: Tone) -> Words {
    Words {
        title: title.to_owned(),
        subtitle: String::new(),
        tone,
        banner: None,
    }
}

fn cancel() -> Do<'static, Press> {
    Do {
        words: "Cancel",
        look: Look::Plain,
        on: true,
        does: Press::Close,
    }
}

fn files(count: u64) -> String {
    if count == 1 {
        "1 file".to_owned()
    } else {
        format!("{count} files")
    }
}

/// `~/x` as a full path.
fn full_path(typed: &str) -> PathBuf {
    let under_home = typed
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    match (under_home, std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        (Some(_) | None, Some(_) | None) => PathBuf::from(typed),
    }
}

/// A full path with the home folder as `~`.
fn short_path(path: &Path) -> String {
    let under_home = std::env::home_dir().and_then(|home| path.strip_prefix(home).ok());
    match under_home {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: a shell's `~` is the home folder only alone or before a `/`.
    #[test]
    fn a_tilde_is_the_home_folder_and_nothing_else_is_changed() {
        let home = std::env::home_dir().expect("a home folder");
        assert_eq!(full_path("~/Downloads"), home.join("Downloads"));
        assert_eq!(full_path("~"), home);
        assert_eq!(full_path("~x/y"), PathBuf::from("~x/y"));
        assert_eq!(full_path("/tmp/~"), PathBuf::from("/tmp/~"));
        assert_eq!(short_path(&home.join("Downloads/a")), "~/Downloads/a");
        assert_eq!(short_path(Path::new("/tmp/a")), "/tmp/a");
    }
}
