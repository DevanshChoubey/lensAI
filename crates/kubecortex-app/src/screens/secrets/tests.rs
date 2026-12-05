//! The Secrets screen and the reveal, through the whole app over the fixture backend.
//!
//! provenance: rows, names, types, key names and the permission/confirmation words are the mock's
//! (`SECRETS`, `secretDetail`, the reveal dialog in `design/mock/index.html`); a key's size there
//! is `k.length*9` bytes: host and user 36, password 72. The 60 s lifetime is the mock's and the
//! plan's (A4, D7). Values are fictional strings chosen here.

use super::rig::{
    DEFAULT_PASSWORD, H, Rig, SENTINEL, Script, app, backend, mock_rows, open_detail, open_secrets,
    press_confirm, see, shown,
};
use crate::app::tests::wait_until;
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::{RevealBehavior, Step};
use kubecortex_core::{QueryErrorKind, ResultScope, SecretKey, SecretRow};

const ROW: &str = "payments-gateway-db";

fn plain() -> Rig {
    app(backend(&Script::mock(RevealBehavior::Allow)), &[])
}

fn protected() -> Rig {
    app(backend(&Script::mock(RevealBehavior::Allow)), &["lab"])
}

/// Opens the panel of the payments secret and presses Reveal on `password`.
fn press_reveal(h: &mut H) {
    open_detail(h, ROW);
    h.get_by_label("Reveal key password").click();
    see(h, "Reveal secret value?");
}

fn confirm(h: &mut H) {
    press_confirm(h);
    see(h, SENTINEL);
}

#[test]
fn list_rows_come_from_the_fixture() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "Live, watching 3 secrets");
    for text in [
        "payments-gateway-db",
        "checkout-api-tls",
        "registry-pull",
        "kubernetes.io/tls",
        "kubernetes.io/dockerconfigjson",
        "240d",
        "60d",
        "300d",
    ] {
        assert!(shown(&r.h, text), "missing {text}");
    }
}

#[test]
fn detail_lists_keys_with_sizes_and_hides_values() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    open_detail(&mut r.h, ROW);
    for text in [
        "host",
        "user",
        "password",
        "hidden, 36 bytes",
        "hidden, 72 bytes",
    ] {
        assert!(shown(&r.h, text), "missing {text}");
    }
    assert!(!shown(&r.h, SENTINEL));
}

#[test]
fn protected_context_needs_the_typed_name() {
    let mut r = protected();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    wait_until(&mut r.h, "the plan", |h| shown(h, "is protected. Type"));
    let button = r.h.get_by_label("Reveal secret value");
    assert!(button.accesskit_node().is_disabled());
    r.h.get_all_by_role(egui::accesskit::Role::TextInput)
        .last()
        .expect("typed-name field")
        .type_text(ROW);
    r.h.run_steps(3);
    confirm(&mut r.h);
}

#[test]
fn confirm_shows_the_value_with_a_countdown_then_hides_it_again() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    confirm(&mut r.h);
    assert!(shown(&r.h, "hidden in 60 s"));
    r.clock.advance(5);
    see(&mut r.h, "hidden in 55 s");
    r.clock.advance(55);
    see(&mut r.h, "Hidden again.");
    assert!(!shown(&r.h, SENTINEL));
    assert!(!shown(&r.h, "hidden in"));
}

#[test]
fn hide_removes_the_value() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    confirm(&mut r.h);
    r.h.get_by_label("Hide key password").click();
    see(&mut r.h, "Hidden again.");
    assert!(!shown(&r.h, SENTINEL));
}

#[test]
fn a_context_switch_removes_the_value() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    confirm(&mut r.h);
    r.h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    r.h.run_steps(5);
    r.h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    r.h.run_steps(5);
    assert!(!shown(&r.h, SENTINEL));
    assert!(!shown(&r.h, "hidden in"));
}

#[test]
fn leaving_the_screen_removes_the_value() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    confirm(&mut r.h);
    super::rig::go(&mut r.h, "Pods");
    r.h.run_steps(3);
    super::rig::go(&mut r.h, "Secrets");
    see(&mut r.h, ROW);
    assert!(!shown(&r.h, SENTINEL));
    assert!(!shown(&r.h, "Hidden again."));
}

#[test]
fn closing_the_panel_hides_the_value() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    confirm(&mut r.h);
    r.h.get_by_label("Close details").click();
    r.h.run_steps(4);
    assert!(!shown(&r.h, SENTINEL));
}

#[test]
fn a_conflict_shows_no_value() {
    let mut r = app(backend(&Script::mock(RevealBehavior::Changed)), &[]);
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    press_confirm(&mut r.h);
    see(&mut r.h, "The secret changed");
    assert!(!shown(&r.h, SENTINEL));
}

#[test]
fn a_denied_permission_disables_the_button() {
    let mut r = app(
        backend(&Script::mock(RevealBehavior::Deny(
            "no get on secrets".into(),
        ))),
        &[],
    );
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    see(&mut r.h, "Nothing was read, and the button is disabled.");
    assert!(
        r.h.get_by_label("Reveal secret value")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn forbidden_says_so_in_words() {
    let step = Step::Failed(QueryErrorKind::Forbidden, "secrets is forbidden".into());
    let mut r = app(
        backend(&Script::mock(RevealBehavior::Allow).with(step)),
        &[],
    );
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "You cannot list secrets here");
}

#[test]
fn partial_says_so_in_words() {
    let step = Step::Rows(
        mock_rows(),
        ResultScope::Partial {
            missing: vec!["checkout".to_owned()],
        },
    );
    let mut r = app(
        backend(&Script::mock(RevealBehavior::Allow).with(step)),
        &[],
    );
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "Partial list");
}

#[test]
fn sorting_by_keys_uses_the_number() {
    let mut r = plain();
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    r.h.get_by_label("Keys").click();
    r.h.run_steps(3);
    let names = row_order(&r.h);
    assert_eq!(
        names,
        ["registry-pull", "checkout-api-tls", "payments-gateway-db"]
    );
}

fn row_order(h: &H) -> Vec<String> {
    let mut found: Vec<(f32, String)> = Vec::new();
    for name in ["payments-gateway-db", "checkout-api-tls", "registry-pull"] {
        if let Some(n) = h.query_all_by_label(name).next() {
            found.push((n.rect().min.y, name.to_owned()));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, n)| n).collect()
}

#[test]
fn a_big_list_is_virtualised() {
    let rows: Vec<SecretRow> = (0..10_000)
        .map(|i| SecretRow {
            name: format!("secret-{i:05}"),
            namespace: "payments".to_owned(),
            type_: "Opaque".to_owned(),
            keys: vec![SecretKey {
                name: "k".to_owned(),
                bytes: 9,
            }],
            created: None,
        })
        .collect();
    let step = Step::Rows(rows, ResultScope::Complete);
    let mut r = app(
        backend(&Script::mock(RevealBehavior::Allow).with(step)),
        &[],
    );
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "secret-00000");
    assert!(!shown(&r.h, "secret-09999"));
    assert!(r.h.query_all_by_label_contains("secret-").count() < 100);
}

#[test]
fn a_binary_value_shows_its_size() {
    let script = Script::mock(RevealBehavior::Allow).value("password", &[0xff, 0xfe, 0x00, 0x80]);
    let mut r = app(backend(&script), &[]);
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, ROW);
    press_reveal(&mut r.h);
    press_confirm(&mut r.h);
    see(&mut r.h, "binary, 4 bytes");
}

#[test]
fn the_default_value_is_not_the_sentinel() {
    assert_ne!(DEFAULT_PASSWORD, SENTINEL);
}
