//! The state a pod-exec tab shows when the container has none of the shells the engine tries
//! (`.noshell` in `design/mock/index.html`, `#term=noshell`): what was tried, and what the user
//! can do. The words and the `kubectl debug` command are the engine's (rule C5); this only draws
//! them. The app never starts a debug container: it would change the pod (rule A4).

use super::DockEvent;
use super::palette::TermPalette;
use crate::theme::Palette;
use egui::{Button, Frame, Margin, Rect, RichText, Ui, UiBuilder};
use kubecortex_core::NoShell;

/// The tried shells as a sentence part: `/bin/sh, /bin/bash and /bin/ash`.
fn tried_words(tried: &[String]) -> String {
    match tried.split_last() {
        None => "no shell".to_owned(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Draws the card in `area` and returns what the user asked for.
pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    found: &NoShell,
    pal: &TermPalette,
) -> Option<DockEvent> {
    let theme = Palette::dark();
    let mut event = None;
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        ui.set_max_width(area.width().min(620.0));
        ui.label(
            RichText::new("This container has no shell")
                .strong()
                .size(14.0)
                .color(theme.warn),
        );
        ui.label(
            RichText::new(format!(
                "Tried {} in container {}. None exists in this image (distroless and scratch \
                 images have no shell). Nothing was run.",
                tried_words(&found.tried),
                found.container
            ))
            .color(pal.fg),
        );
        ui.horizontal_wrapped(|ui| {
            Frame::new()
                .fill(theme.sheet_2)
                .inner_margin(Margin::symmetric(8, 3))
                .corner_radius(4)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(&found.debug_command)
                            .monospace()
                            .size(12.0)
                            .color(pal.fg),
                    );
                });
            if ui.add(Button::new("Copy command")).clicked() {
                ui.ctx().copy_text(found.debug_command.clone());
            }
            if ui.add(Button::new("Open logs")).clicked() {
                event = Some(DockEvent::OpenLogs {
                    namespace: found.target.namespace.clone(),
                    name: found.target.name.clone(),
                });
            }
        });
        ui.label(
            RichText::new(
                "It adds a debug container to the pod, so it changes the pod. KubeCortex AI does not \
                 start one for you.",
            )
            .size(11.0)
            .color(theme.ink_3),
        );
    });
    event
}

#[cfg(test)]
mod tests {
    use super::tried_words;

    #[test]
    fn the_tried_list_reads_like_the_mock() {
        // observed: design/mock/index.html `#term=noshell`: "Tried /bin/sh, /bin/bash,
        // /busybox/sh and /bin/ash in container api."
        let list: Vec<String> = ["/bin/sh", "/bin/bash", "/busybox/sh", "/bin/ash"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(
            tried_words(&list),
            "/bin/sh, /bin/bash, /busybox/sh and /bin/ash"
        );
        assert_eq!(tried_words(&list[..1]), "/bin/sh");
        assert_eq!(tried_words(&[]), "no shell");
    }
}
