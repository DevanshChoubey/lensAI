//! A confirmation never runs past the window: its buttons stay on screen and the body scrolls.
//!
//! provenance: derived from `design/mock/index.html` (UXW12-1 in `docs/plans/ux-review-w12.md`:
//! `.dialog` is limited to `88vh - 16px` below the scrim's `12vh` top padding, header and footer
//! fixed, `.dialog-b` scrolls) and rule A4 (the confirm button is the one control the dialog
//! exists for). The heights are layout only; no figure in the dialog is checked here.

use super::tests::{Host, Spy, has, wait};
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{ActionBehavior, Api, ClusterBackend, fixture_epoch};
use kubecortex_core::{Action, Clock, ContextId, ObjectRef, ResourceKind};
use std::sync::Arc;
use std::time::SystemTime;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

/// A window shorter than the plain delete dialog (about 330 points). The app sets no minimum
/// window size, and the ops, Helm and apply dialogs grow past this with warnings, a typed name or
/// a pull request slot even at 700 points, so the bound has to hold for any height.
const SCREEN: egui::Vec2 = egui::vec2(1024.0, 320.0);

fn short_host(spy: &Arc<Spy>) -> Harness<'static, Host> {
    let backend: Arc<dyn ClusterBackend> = Arc::clone(spy) as Arc<dyn ClusterBackend>;
    let api = Api::new(backend, Arc::new(FixedClock), Arc::new(|| {})).expect("a runtime");
    let host = Host {
        api,
        confirm: super::Confirmations::new(),
    };
    Harness::builder().with_size(SCREEN).build_ui_state(
        |ui, host: &mut Host| {
            if crate::test_support::ready(ui.ctx()) {
                host.confirm
                    .show(ui.ctx(), &Theme::light(), &host.api, fixture_epoch());
            }
        },
        host,
    )
}

#[test]
fn a_tall_confirmation_keeps_its_buttons_inside_a_short_window() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = short_host(&spy);
    h.step();
    let target = ObjectRef {
        context: ContextId("lab".to_owned()),
        namespace: Some("web".to_owned()),
        kind: ResourceKind::Pod,
        name: "api-1".to_owned(),
    };
    let Host { api, confirm } = h.state_mut();
    assert!(confirm.request(api, Action::DeletePod, target));
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    h.run_steps(4);
    for label in ["Delete pod", "Cancel"] {
        let rect = h
            .get_by(|node| {
                node.role() == egui::accesskit::Role::Button
                    && node.label().is_some_and(|l| l.starts_with(label))
            })
            .rect();
        assert!(
            rect.bottom() <= SCREEN.y && rect.top() >= 0.0,
            "{label} is drawn at {rect:?}, outside the {SCREEN:?} window"
        );
    }
}
