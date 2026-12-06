//! Helpers for driving the Secrets screen through the whole app over the fixture backend.
//!
//! provenance: the secrets, their types, key names and sizes are the mock's (`SECRETS` in
//! `design/mock/index.html`; a key's size is `k.length*9` bytes there). The values are fictional
//! strings the tests choose, so a leak is recognisable (rule E7).

use crate::app::App;
use crate::app::tests::{TestClock, has_label, wait_until};
use crate::shell::ClockZone;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{FixtureBackend, RevealBehavior, Scenario, Step, fixture_epoch};
use kubecortex_core::{ContextId, ContextInfo, ResultScope, SecretKey, SecretRow};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

pub(super) type H = Harness<'static, App>;

/// A wide window, so the list and its panel sit side by side.
pub(super) const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The value the fixture returns for a key when the scenario names none (its documented default
/// for `password`). Fictional.
pub(super) const DEFAULT_PASSWORD: &str = "FICTIONAL-password-NOT-A-REAL-SECRET";

/// The sentinel the scripted scenarios reveal for `payments-gateway-db` / `password`.
pub(super) const SENTINEL: &str = "SENTINEL-7Qx-NOT-A-REAL-SECRET";

/// A test app and the clock that drives it.
pub(super) struct Rig {
    pub(super) h: H,
    pub(super) clock: Arc<TestClock>,
}

fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/config".into(),
        is_current: false,
    }
}

fn key(name: &str) -> SecretKey {
    SecretKey {
        name: name.to_owned(),
        bytes: u64::try_from(name.len() * 9).unwrap_or(u64::MAX),
    }
}

/// The mock's three secrets (names, namespaces, types, keys, ages in days).
pub(super) fn mock_rows() -> Vec<SecretRow> {
    let row = |name: &str, ns: &str, type_: &str, keys: &[&str], days: u64| SecretRow {
        name: name.to_owned(),
        namespace: ns.to_owned(),
        type_: type_.to_owned(),
        keys: keys.iter().map(|k| key(k)).collect(),
        created: fixture_epoch().checked_sub(Duration::from_hours(24 * days)),
    };
    vec![
        row(
            "payments-gateway-db",
            "payments",
            "Opaque",
            &["host", "user", "password"],
            240,
        ),
        row(
            "checkout-api-tls",
            "checkout",
            "kubernetes.io/tls",
            &["tls.crt", "tls.key"],
            60,
        ),
        row(
            "registry-pull",
            "checkout",
            "kubernetes.io/dockerconfigjson",
            &[".dockerconfigjson"],
            300,
        ),
    ]
}

/// What a scripted context's secrets and reveal do.
pub(super) struct Script {
    pub(super) secrets: Vec<Step<SecretRow>>,
    pub(super) reveal: RevealBehavior,
    pub(super) values: BTreeMap<(String, String, String), Vec<u8>>,
}

impl Script {
    /// The mock's secrets, complete, with `SENTINEL` as the password's value.
    pub(super) fn mock(reveal: RevealBehavior) -> Self {
        Self {
            secrets: vec![Step::Rows(mock_rows(), ResultScope::Complete)],
            reveal,
            values: BTreeMap::from([(
                (
                    "payments".to_owned(),
                    "payments-gateway-db".to_owned(),
                    "password".to_owned(),
                ),
                SENTINEL.as_bytes().to_vec(),
            )]),
        }
    }

    pub(super) fn with(mut self, step: Step<SecretRow>) -> Self {
        self.secrets = vec![step];
        self
    }

    pub(super) fn value(mut self, key: &str, bytes: &[u8]) -> Self {
        self.values.insert(
            (
                "payments".to_owned(),
                "payments-gateway-db".to_owned(),
                key.to_owned(),
            ),
            bytes.to_vec(),
        );
        self
    }
}

/// Two scripted contexts: `lab` (Alt+1) and `vault` (Alt+2), both with `script`'s secrets.
pub(super) fn backend(script: &Script) -> FixtureBackend {
    let scenario = || Scenario {
        secrets: script.secrets.clone(),
        reveal: script.reveal.clone(),
        secret_values: script.values.clone(),
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info("lab"), scenario()), (info("vault"), scenario())])
}

/// An app over `backend` with `protected` contexts marked, on a clock the test moves.
pub(super) fn app(backend: FixtureBackend, protected: &[&str]) -> Rig {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(backend), clock.clone(), Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_protected(protected.iter().map(|n| ContextId((*n).to_owned())));
    let h = Harness::builder().with_size(WIDE).build_ui_state(
        |ui, app: &mut App| {
            if crate::test_support::ready(ui.ctx()) {
                app.show(ui);
            }
        },
        app,
    );
    Rig { h, clock }
}

/// Opens the context on Alt+`key`, then Secrets from the sidebar.
pub(super) fn open_secrets(h: &mut H, key: egui::Key) {
    wait_until(h, "the context list", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(h, "the context to open", |h| has_label(h, "Secrets"));
    go(h, "Secrets");
}

/// Clicks the sidebar entry `title` (the sidebar scrolls, so it is brought into view first).
pub(super) fn go(h: &mut H, title: &str) {
    h.get_all_by_label(title)
        .next()
        .expect("a sidebar entry")
        .scroll_to_me();
    h.run_steps(3);
    h.get_all_by_label(title)
        .next()
        .expect("a sidebar entry")
        .click();
    h.run_steps(2);
}

/// Waits for text some node contains.
pub(super) fn see(h: &mut H, text: &str) {
    wait_until(h, text, |h| shown(h, text));
}

/// Whether some node's label contains `text`.
pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Selects `row` and opens its panel (click, then Enter).
pub(super) fn open_detail(h: &mut H, row: &str) {
    h.get_by_label(row).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    see(h, "Close details");
}

/// Presses the dialog's confirm button once it is enabled. The dialog takes a few frames to reach
/// its final size and place, so it settles first: a click on a stale rectangle hits the backdrop,
/// which closes the dialog.
pub(super) fn press_confirm(h: &mut H) {
    wait_until(h, "the confirm button to enable", |h| {
        h.query_by_label("Reveal secret value")
            .is_some_and(|n| !n.accesskit_node().is_disabled())
    });
    h.run_steps(5);
    h.get_by_label("Reveal secret value").click();
}
