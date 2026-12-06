//! A debug container for a pod (E1 of Wave 24; the `dbg` states of `W24_DLG` in
//! `design/mock/index.html`): the form, and the wait for the container the operator confirmation
//! added. The app opens the shell once it runs.

use super::ContextChip;
use super::form::{self, Containers, Do, Look};
use super::view::{Target, Tone, Words, notice, target_grid_of};
use crate::theme::Theme;
use egui::{Context, RichText, Ui};
use kubecortex_api::{Api, DEFAULT_DEBUG_IMAGE, DebugRequest, DebugStart, Ticket, TicketPoll};
use kubecortex_core::ObjectRef;
use std::time::Duration;

/// What the dialog asks of the app.
#[derive(Debug)]
pub(crate) enum DebugAsk {
    /// It is over.
    Close,
    /// Confirm adding this container.
    Add(DebugRequest),
    /// The container runs: open a shell in it.
    Shell(ObjectRef, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Close,
    Next,
    Again,
}

enum Stage {
    Form(Containers),
    Starting(String, Ticket<DebugStart>),
    Stopped(String),
}

/// The debug container dialog of one pod.
pub(crate) struct DebugDialog {
    pod: ObjectRef,
    chip: ContextChip,
    image: String,
    stage: Stage,
}

impl DebugDialog {
    /// Opens the form for `pod`.
    pub(crate) fn open(api: &Api, pod: ObjectRef, chip: ContextChip) -> Self {
        Self {
            stage: Stage::Form(Containers::read(api, &pod)),
            image: DEFAULT_DEBUG_IMAGE.to_owned(),
            pod,
            chip,
        }
    }

    /// Waits for the container `name` that was added to `pod`.
    pub(crate) fn starting(api: &Api, pod: ObjectRef, name: String, chip: ContextChip) -> Self {
        let ticket = api.debug_started(&pod, &name);
        Self {
            stage: Stage::Starting(name, ticket),
            image: DEFAULT_DEBUG_IMAGE.to_owned(),
            pod,
            chip,
        }
    }

    /// Whether it waits for a container that was added.
    pub(crate) fn is_starting(&self) -> bool {
        matches!(self.stage, Stage::Starting(..))
    }

    /// Draws it and says what the app has to do.
    pub(crate) fn show(&mut self, ctx: &Context, theme: &Theme, api: &Api) -> Option<DebugAsk> {
        // Tickets answer on their own: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        if let Stage::Starting(name, ticket) = &mut self.stage {
            let why = match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(DebugStart::Running) => {
                    return Some(DebugAsk::Shell(self.pod.clone(), name.clone()));
                }
                TicketPoll::Ready(DebugStart::CannotPull(why)) => {
                    Some(format!("The node cannot pull the image: {why}."))
                }
                TicketPoll::Ready(DebugStart::Failed(why)) => Some(why),
                TicketPoll::Lost => Some("The wait for it ended without an answer.".to_owned()),
            };
            if let Some(why) = why {
                self.stage = Stage::Stopped(why);
            }
        }
        match self.draw(ctx, theme)? {
            Press::Close => Some(DebugAsk::Close),
            Press::Again => {
                self.stage = Stage::Form(Containers::read(api, &self.pod));
                None
            }
            Press::Next => {
                let Stage::Form(containers) = &self.stage else {
                    return None;
                };
                Some(DebugAsk::Add(DebugRequest {
                    pod: self.pod.clone(),
                    image: self.image.trim().to_owned(),
                    sees: containers.chosen.clone(),
                }))
            }
        }
    }

    fn draw(&mut self, ctx: &Context, theme: &Theme) -> Option<Press> {
        let (title, tone, go) = match &self.stage {
            Stage::Form(_) => ("Debug container", Tone::Info, Some(("Next", Press::Next))),
            Stage::Starting(..) => ("Starting the debug container", Tone::Info, None),
            Stage::Stopped(_) => (
                "The debug container did not start",
                Tone::Bad,
                Some(("Try another image", Press::Again)),
            ),
        };
        let mut buttons = Vec::new();
        if let Some((words, does)) = go {
            buttons.push(Do {
                words,
                look: Look::Go,
                on: !self.image.trim().is_empty(),
                does,
            });
        }
        let form = matches!(self.stage, Stage::Form(_));
        buttons.push(Do {
            words: if form { "Cancel" } else { "Close" },
            look: Look::Plain,
            on: true,
            does: Press::Close,
        });
        let words = Words {
            title: title.to_owned(),
            subtitle: String::new(),
            tone,
            banner: None,
        };
        let bar = (&buttons[..], Some(Press::Close));
        form::show(ctx, theme, ("debug-dialog", &words), bar, |ui| {
            self.body(ui, theme)
        })
    }

    fn body(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        let target = Target {
            namespace: self.pod.namespace.as_deref(),
            kind: self.pod.kind.as_str(),
            name: &self.pod.name,
        };
        target_grid_of(ui, theme, &self.chip, &target, false);
        match &mut self.stage {
            Stage::Form(containers) => {
                containers.poll();
                let enter = form::text(ui, theme, "Image", &mut self.image);
                let own = Some("Its own only");
                containers.show(ui, theme, ("See the processes of", own));
                form::hint(
                    ui,
                    theme,
                    "Adds a container with a shell to the running pod. The pod is not restarted. \
                     Next asks you to confirm.",
                );
                enter
            }
            Stage::Starting(name, _) => {
                let text = format!(
                    "The container {name} was added. Waiting for the node to start it. The shell \
                     opens by itself."
                );
                let text = RichText::new(text).color(theme.palette.ink);
                ui.add(egui::Label::new(text).wrap());
                false
            }
            Stage::Stopped(why) => {
                let rest = "The container stays in the pod's list until the pod is deleted; the \
                            pod's own containers are not affected.";
                notice(ui, theme, Tone::Bad, &[why.clone(), rest.to_owned()]);
                false
            }
        }
    }
}
