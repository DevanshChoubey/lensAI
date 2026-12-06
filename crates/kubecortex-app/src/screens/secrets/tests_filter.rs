//! Wave 15: the list filter on the Secrets screen, through the whole app over the fixture backend.
//!
//! provenance: derived from the approved mock (`design/mock/index.html` at 15fb0ad:
//! `SCREENS.secrets`, `lfAny(s[0], s[2], s[1])`, `lfField`, `noMatch("secrets", ..., false)` and
//! the capture keydown handler's `ArrowDown`/`Enter` branch; `design/mock/NOTES.md`, "List filter
//! on Argo CD, Flux, Secrets and Helm (Wave 15)"; shots `after-secrets-filter.png`,
//! `after-secrets-type.png`, `after-secrets-nomatch.png`). The rows are the rig's three mock
//! secrets: payments-gateway-db (payments, Opaque; keys host, user, password), checkout-api-tls
//! (checkout, kubernetes.io/tls; keys tls.crt, tls.key) and registry-pull (checkout,
//! kubernetes.io/dockerconfigjson; key .dockerconfigjson). Counts are hand-derived from them.

use super::rig::{H, Rig, SENTINEL, Script, app, backend, open_secrets, see, shown};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::{RevealBehavior, Step};
use kubecortex_core::QueryErrorKind;

fn listed() -> Rig {
    let mut r = app(backend(&Script::mock(RevealBehavior::Allow)), &[]);
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "registry-pull");
    r
}

/// Presses `/` and types `text` into the list filter.
fn filter(h: &mut H, text: &str) {
    h.key_press(egui::Key::Slash);
    h.run_steps(2);
    h.get_by_label("Filter secrets").type_text(text);
    h.run_steps(3);
}

fn clear(h: &mut H) {
    h.get_all_by_label("Clear filter")
        .next()
        .expect("the field's clear button")
        .click();
    h.run_steps(3);
}

#[test]
fn the_field_is_in_the_header_and_names_what_it_matches() {
    let r = listed();
    assert_eq!(
        r.h.get_by_label("Filter secrets")
            .accesskit_node()
            .placeholder(),
        Some("Filter by name, type or namespace")
    );
}

#[test]
fn matches_the_name() {
    let mut r = listed();
    filter(&mut r.h, "registry");
    r.h.get_by_label("1 of 3");
    r.h.get_by_label("registry-pull");
    assert!(!shown(&r.h, "checkout-api-tls"));
}

#[test]
fn matches_the_type() {
    // Only registry-pull is a dockerconfigjson Secret; its name does not say so.
    let mut r = listed();
    filter(&mut r.h, "dockerconfigjson");
    r.h.get_by_label("1 of 3");
    r.h.get_by_label("registry-pull");
    assert!(!shown(&r.h, "payments-gateway-db"));
}

#[test]
fn matches_the_namespace_while_the_list_spans_namespaces() {
    // checkout-api-tls by its name, registry-pull by its namespace.
    let mut r = listed();
    filter(&mut r.h, "checkout");
    r.h.get_by_label("2 of 3");
    r.h.get_by_label("registry-pull");
    assert!(!shown(&r.h, "payments-gateway-db"));
}

#[test]
fn never_matches_key_names() {
    let mut r = listed();
    for key in ["password", "host", "tls.key", ".dockerconfigjson"] {
        filter(&mut r.h, key);
        assert!(
            shown(&r.h, &format!("No secrets match \u{201c}{key}\u{201d}")),
            "{key} matched a row"
        );
        clear(&mut r.h);
    }
}

#[test]
fn never_matches_values() {
    // The fixture's value for payments-gateway-db / password is SENTINEL; it is never read for
    // the list, so it cannot match.
    let mut r = listed();
    filter(&mut r.h, SENTINEL);
    assert!(shown(&r.h, "No secrets match"));
    assert!(!shown(&r.h, "payments-gateway-db"));
}

#[test]
fn the_line_under_the_list_says_what_is_never_matched() {
    let r = listed();
    assert!(shown(
        &r.h,
        "Values stay hidden until you reveal them, and they never go to logs or the assistant. \
         The filter matches name, type and namespace only, never key names or values."
    ));
}

#[test]
fn a_filter_that_hides_every_row_says_so_with_the_total() {
    let mut r = listed();
    filter(&mut r.h, "zz-nothing");
    r.h.get_by_label_contains("No secrets match \u{201c}zz-nothing\u{201d}");
    r.h.get_by_label_contains("The list has 3 secrets");
    r.h.get_all_by_label("Clear filter")
        .last()
        .expect("the card's button")
        .click();
    r.h.run_steps(3);
    r.h.get_by_label("payments-gateway-db");
}

#[test]
fn down_from_the_field_opens_the_first_secret_shown() {
    // Sorted by name, checkout-api-tls is the first of the two rows "checkout" shows.
    let mut r = listed();
    filter(&mut r.h, "checkout");
    r.h.key_press(egui::Key::ArrowDown);
    r.h.run_steps(4);
    assert!(!r.h.ctx.text_edit_focused(), "the field let go");
    see(&mut r.h, "Close details");
    see(&mut r.h, "tls.crt");
}

#[test]
fn enter_from_the_field_opens_the_secret_shown_not_the_first_of_the_list() {
    let mut r = listed();
    filter(&mut r.h, "registry");
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(4);
    see(&mut r.h, "Close details");
    see(&mut r.h, "Reveal key .dockerconfigjson");
    assert!(!shown(&r.h, "Reveal key password"));
}

#[test]
fn forbidden_has_no_filter() {
    let step = Step::Failed(QueryErrorKind::Forbidden, "secrets is forbidden".into());
    let mut r = app(
        backend(&Script::mock(RevealBehavior::Allow).with(step)),
        &[],
    );
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "You cannot list secrets here");
    assert!(r.h.query_by_label("Filter secrets").is_none());
}
