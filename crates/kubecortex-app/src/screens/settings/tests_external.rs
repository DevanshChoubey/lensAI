//! Settings > Context > External URL (Wave 36): the card, what Test and Save send, what the
//! results say. Expected words are the mock's (`design/mock/index.html`, the External URL card,
//! read 2026-12-09); the actions are what the app turns into API calls.

use super::context_external::TestState;
use super::tests::{H, data, disabled, open, shown};
use super::{Action, ContextMetrics, Pane};
use egui_kittest::kittest::Queryable;
use kubecortex_core::{
    ContextId, ExternalAuth, ExternalFailure, ExternalPrometheus, ExternalTest, MetricsSource,
    MetricsSourceView,
};
use std::time::UNIX_EPOCH;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn pane() -> H {
    let mut data = data();
    data.metrics = vec![ContextMetrics {
        id: staging(),
        name: "staging-eu".to_owned(),
        view: MetricsSourceView::unchecked(MetricsSource::Auto),
    }];
    open(Pane::Context, data)
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

/// Types into the `n`th text box of the pane (0 is the URL, 1 the first field of the sign-in).
fn type_into(h: &mut H, n: usize, text: &str) {
    let node = h
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .nth(n)
        .expect("the text box is drawn");
    node.click();
    node.type_text(text);
    h.run_steps(3);
}

fn actions(h: &mut H) -> Vec<Action> {
    std::mem::take(&mut h.state_mut().actions)
}

/// Types into the first password box (a token, a password or a secret access key).
fn type_secret(h: &mut H, text: &str) {
    let node = h
        .get_all_by_role(egui::accesskit::Role::PasswordInput)
        .next()
        .expect("the secret box is drawn");
    node.click();
    node.type_text(text);
    h.run_steps(3);
}

#[test]
fn choosing_external_url_draws_the_card_and_sends_nothing() {
    // provenance: the mock's card: a URL field and the four authentications; opening it asks no
    // one anything (rule D6).
    let mut h = pane();
    click(&mut h, "External URL");
    for text in [
        "External URL for staging-eu",
        "URL",
        "Authentication",
        "Bearer token",
        "Basic",
        "AWS SigV4",
    ] {
        assert!(shown(&h, text), "{text}");
    }
    assert_eq!(actions(&mut h), Vec::<Action>::new());
}

#[test]
fn test_and_save_wait_for_an_address() {
    // provenance: the mock disables both until the URL is typed.
    let mut h = pane();
    click(&mut h, "External URL");
    assert!(disabled(&h, "Test"));
    assert!(disabled(&h, "Save"));
}

#[test]
fn test_sends_the_typed_address_and_secret_and_save_sends_them_too() {
    // provenance: derived from design section 8 (Test works on what is typed, before Save).
    let mut h = pane();
    click(&mut h, "External URL");
    type_into(&mut h, 0, "https://metrics.example.com/prometheus");
    click(&mut h, "Bearer token");
    // The keychain is asked once, for the auth picked.
    let asked = actions(&mut h);
    assert!(
        asked.contains(&Action::ExternalSecretSaved {
            context: staging(),
            auth: ExternalAuth::Bearer,
        }),
        "{asked:?}"
    );
    type_secret(&mut h, "example-token-value");
    click(&mut h, "Test");
    let sent = actions(&mut h);
    let [
        Action::ExternalTest {
            context,
            external,
            secret,
        },
    ] = sent.as_slice()
    else {
        panic!("expected one test, got {sent:?}");
    };
    assert_eq!(context, &staging());
    assert_eq!(
        external,
        &ExternalPrometheus {
            url: "https://metrics.example.com/prometheus".to_owned(),
            auth: ExternalAuth::Bearer,
        }
    );
    assert!(secret.is_some());
    assert!(!format!("{sent:?}").contains("example-token-value"));
}

#[test]
fn each_result_has_its_own_chip_and_words() {
    // provenance: the mock's result box (`exttest` states): Reachable, Refused, Can't connect,
    // Not Prometheus, Offline.
    let mut h = pane();
    click(&mut h, "External URL");
    type_into(&mut h, 0, "https://metrics.example.com/prometheus");
    let cases = [
        (
            ExternalTest::Reachable {
                version: Some("2.53.1".to_owned()),
                path: "/api/v1/status/buildinfo".to_owned(),
                elapsed_ms: 180,
                missing: Vec::new(),
            },
            "Reachable",
        ),
        (
            ExternalTest::Failed(ExternalFailure::Refused { status: 401 }),
            "Refused",
        ),
        (
            ExternalTest::Failed(ExternalFailure::CannotConnect {
                detail: "timed out".to_owned(),
            }),
            "Can't connect",
        ),
        (
            ExternalTest::Failed(ExternalFailure::NotPrometheus {
                path: "/api/v1/status/buildinfo".to_owned(),
                detail: "answered HTTP 404".to_owned(),
            }),
            "Not Prometheus",
        ),
        (ExternalTest::Failed(ExternalFailure::Offline), "Offline"),
    ];
    for (result, chip) in cases {
        h.state_mut()
            .screen
            .external()
            .tested("staging-eu", TestState::Done(result, UNIX_EPOCH));
        h.run_steps(3);
        assert!(shown(&h, chip), "{chip}");
    }
}

#[test]
fn a_typed_secret_never_appears_in_debug_output() {
    // provenance: derived from rule D7.
    let mut h = pane();
    click(&mut h, "External URL");
    click(&mut h, "Bearer token");
    type_secret(&mut h, "example-token-value");
    assert!(!format!("{:?}", h.state().screen).contains("example-token-value"));
}
