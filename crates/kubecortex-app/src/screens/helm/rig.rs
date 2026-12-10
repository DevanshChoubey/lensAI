//! A rig that drives the whole app over `FixtureBackend::demo_with_helm`, opens staging-eu and
//! the Helm releases screen, and offers the few moves a user makes. The fixture is the mock's
//! (`design/mock/index.html`, `HELM`), so the tests read what the engine answers.

use crate::app::App;
use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use crate::shell::ClockZone;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, HelmScenario};
use kubecortex_core::ContextId;
use std::sync::Arc;

pub(super) type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Whether some label contains `text` (`has_label` panics on two matches).
fn any(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// The app on the Helm releases screen of staging-eu, its list read.
pub(super) struct Rig {
    pub(super) h: H,
    pub(super) clock: Arc<TestClock>,
}

/// `scenario` on staging-eu; `protected` marks it protected (typed names).
pub(super) fn open(scenario: &HelmScenario, protected: bool) -> Rig {
    open_over(&FixtureBackend::demo_with_helm(scenario), protected)
}

/// Like [`open`], over a backend the test keeps a handle to (it shares its `helm` state).
pub(super) fn open_over(backend: &FixtureBackend, protected: bool) -> Rig {
    let clock = Arc::new(TestClock::default());
    let mut app = App::new(Arc::new(backend.clone()), clock.clone(), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([ContextId("staging-eu".to_owned())]);
    }
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.key_press(egui::Key::H);
    wait_until(&mut h, "the Helm screen", |h| {
        any(h, "Helm storage has no watch")
    });
    Rig { h, clock }
}

impl Rig {
    pub(super) fn shown(&self, text: &str) -> bool {
        any(&self.h, text)
    }

    /// Labels on screen that start with `prefix`, other than ones that start with `except` (the
    /// sidebar's "Upgrade check" is not a Helm control; "Upgrade release" would be).
    pub(super) fn labels_starting(&self, prefix: &str, except: &str) -> Vec<String> {
        use egui_kittest::kittest::NodeT as _;
        self.h
            .query_all_by_label_contains(prefix)
            .filter_map(|n| n.accesskit_node().label())
            .filter(|l| l.starts_with(prefix) && !l.starts_with(except))
            .collect()
    }

    /// Steps until `text` is on screen.
    pub(super) fn wait_for(&mut self, text: &str) {
        wait_until(&mut self.h, text, |h| any(h, text));
    }

    /// Steps until `text` is gone.
    pub(super) fn wait_gone(&mut self, text: &str) {
        wait_until(&mut self.h, text, |h| !any(h, text));
    }

    /// Every label on screen, for failure messages.
    pub(super) fn labels(&self) -> Vec<String> {
        use egui_kittest::kittest::NodeT;
        let mut all = Vec::new();
        for node in self.h.root().children_recursive() {
            let n = node.accesskit_node();
            if let Some(text) = n.label().or_else(|| n.value()) {
                all.push(format!("{:?}: {text}", n.role()));
            }
        }
        all
    }

    /// Clicks the control or row labelled exactly `label`.
    pub(super) fn click(&mut self, label: &str) {
        let Some(node) = self.h.get_all_by_label(label).next() else {
            panic!("no `{label}` on screen: {:?}", self.labels());
        };
        node.click();
        self.h.run_steps(3);
    }

    /// Waits until the button labelled exactly `label` is there and enabled, then clicks it. A
    /// dialog's button is disabled until the engine has checked what it would do.
    pub(super) fn press(&mut self, label: &str) {
        wait_until(&mut self.h, label, |h| {
            use egui_kittest::kittest::NodeT;
            h.query_all_by_label(label)
                .next()
                .is_some_and(|n| !n.accesskit_node().is_disabled())
        });
        self.click(label);
    }

    /// Clicks the first control whose label contains `text` (icons lead some labels).
    pub(super) fn click_like(&mut self, text: &str) {
        let Some(node) = self.h.query_all_by_label_contains(text).next() else {
            panic!("no `{text}` on screen: {:?}", self.labels());
        };
        node.click();
        self.h.run_steps(3);
    }

    /// Waits until the control containing `text` is enabled (the engine's block read has
    /// answered), then clicks it.
    pub(super) fn click_when_enabled(&mut self, text: &str) {
        wait_until(&mut self.h, text, |h| {
            use egui_kittest::kittest::NodeT;
            h.query_all_by_label_contains(text)
                .next()
                .is_some_and(|n| !n.accesskit_node().is_disabled())
        });
        self.click_like(text);
    }

    /// Whether the button labelled `label` (exact) is disabled.
    pub(super) fn disabled(&self, label: &str) -> bool {
        use egui_kittest::kittest::NodeT;
        let Some(node) = self.h.get_all_by_label(label).next() else {
            panic!("no `{label}` on screen: {:?}", self.labels());
        };
        node.accesskit_node().is_disabled()
    }

    /// Whether some control containing `text` is disabled.
    pub(super) fn disabled_like(&self, text: &str) -> bool {
        use egui_kittest::kittest::NodeT;
        let Some(node) = self.h.query_all_by_label_contains(text).next() else {
            panic!("no `{text}` on screen: {:?}", self.labels());
        };
        node.accesskit_node().is_disabled()
    }

    /// Selects the release `name` in the list and waits for its detail.
    pub(super) fn select(&mut self, name: &str) {
        self.wait_for(name);
        self.click(name);
        self.wait_for("Values");
    }
}
