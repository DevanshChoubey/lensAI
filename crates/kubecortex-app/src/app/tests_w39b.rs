//! Wave 39b through the whole app over the demo fixtures: the Certificates view of the Secrets
//! screen and the Certificate section of a TLS Secret's pane.
//!
//! provenance: derived. The expected words are worked out by hand from the PEM fixtures in
//! `testdata/certs/` (openssl output saved in `expected.txt` there) against the fixture clock
//! 2027-01-15T08:00:00Z. notAfter: `payments-gateway-tls` 2027-01-22 00:00 (6 d 16 h left, inside
//! the SRE detector's 30 days), `edge-proxy-tls` 2027-02-16 (31 d 16 h), `checkout-api-tls`
//! 2027-04-09 (83 d 16 h). One demo Ingress (`payments/payments`) names `payments-gateway-tls`.
//! The extra scripted bundles: `legacy-batch-tls` expired 2027-01-12 (3 d 8 h ago), a SAN-only
//! certificate, and `dash-tls` holding text that is not a certificate.
//!
//! Names are fictional (rule E7); no network, no cluster.

use super::tests::{harness_over, has_label, wait_until};
use super::tests_w26::H;
use super::*;
use egui_kittest::kittest::{NodeT as _, Queryable};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::Settings;

struct Fixed;

impl kubecortex_core::Clock for Fixed {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

fn open_certificates(backend: FixtureBackend) -> H {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(Fixed),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1600.0, 1000.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Secrets");
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    wait_until(&mut h, "the toggle", |h| has_label(h, "Show Certificates"));
    h.get_by_label("Show Certificates").click();
    h.run_steps(3);
    h
}

fn extras(backend: &FixtureBackend) {
    backend.script_tls_secrets(kubecortex_core::QueryResult::Value(
        kubecortex_core::Snapshot {
            value: FixtureBackend::demo_tls_secrets(),
            freshness: kubecortex_core::Freshness::Snapshot {
                at: kubecortex_api::fixture_epoch(),
            },
            scope: kubecortex_core::ResultScope::Complete,
        },
    ));
}

/// Whether any widget's label contains `text` (the list and the pane may both say it).
fn any(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// The vertical position of a labelled widget.
fn top(h: &H, label: &str) -> f64 {
    h.get_by_label(label)
        .accesskit_node()
        .raw_bounds()
        .map_or(f64::NAN, |b| b.y0)
}

#[test]
fn the_list_counts_the_window_and_sorts_by_expiry() {
    let mut h = open_certificates(FixtureBackend::demo());
    wait_until(&mut h, "the summary", |h| {
        has_label(h, "3 TLS Secrets. 1 expires within 30 days.")
    });
    for words in ["in 6 days", "in 31 days", "in 83 days"] {
        assert!(has_label(&h, words), "{words}");
    }
    // Soonest first.
    let (a, b, c) = (
        top(&h, "Open payments-gateway-tls"),
        top(&h, "Open edge-proxy-tls"),
        top(&h, "Open checkout-api-tls"),
    );
    assert!(a < b && b < c, "{a} {b} {c}");
}

#[test]
fn an_expired_and_an_unreadable_certificate_say_so_and_never_show_a_date() {
    let backend = FixtureBackend::demo();
    extras(&backend);
    let mut h = open_certificates(backend);
    wait_until(&mut h, "the summary", |h| {
        has_label(
            h,
            "6 TLS Secrets. 1 expired. 1 expires within 30 days. 1 not read.",
        )
    });
    assert!(has_label(&h, "expired 3 days ago"));
    assert!(has_label(
        &h,
        "dash-tls: tls.crt is not a readable PEM certificate"
    ));
    assert!(has_label(&h, "Unsupported"));
    // Expired first, the unreadable one last.
    assert!(top(&h, "Open legacy-batch-tls") < top(&h, "Open payments-gateway-tls"));
    assert!(top(&h, "Open checkout-api-tls") < top(&h, "Open dash-tls"));
}

#[test]
fn a_refused_list_is_one_line_saying_the_expiry_is_unknown() {
    let backend = FixtureBackend::demo();
    backend.script_tls_secrets(kubecortex_core::QueryResult::Error(
        kubecortex_core::QueryError {
            kind: kubecortex_core::QueryErrorKind::Forbidden,
            target: kubecortex_core::Target {
                context: kubecortex_core::ContextId("staging-eu".to_owned()),
                namespace: None,
                kind: "Secret".to_owned(),
                name: None,
            },
            message: "secrets is forbidden".to_owned(),
        },
    ));
    let mut h = open_certificates(backend);
    wait_until(&mut h, "the line", |h| {
        has_label(h, "Certificates: no access, so their expiry is unknown.")
    });
    assert!(!has_label(&h, "TLS Secrets."));
}

/// Clicks once the widget has stopped moving: a pane that is still sliding in would take the
/// click somewhere else.
fn click_settled(h: &mut H, label: &str) {
    let last = std::cell::Cell::new(None);
    wait_until(h, label, |h| {
        let at = h
            .query_all_by_label(label)
            .next()
            .and_then(|n| n.accesskit_node().raw_bounds());
        let settled = at.is_some() && at == last.get();
        last.set(at);
        settled
    });
    h.get_by_label(label).click();
    h.run_steps(3);
}

#[test]
fn a_row_opens_the_certificate_section_with_the_names_issuer_dates_key_and_ingress() {
    let mut h = open_certificates(FixtureBackend::demo());
    click_settled(&mut h, "Open payments-gateway-tls");
    // openssl: subject CN pay.example.com; issuer CN Example Issuing CA R2; notBefore Oct 17
    // 2026; notAfter Jan 22 2027; rsaEncryption 2048 bit; 2 certificates in the file.
    wait_until(&mut h, "the certificate section", |h| {
        any(h, "expires in 6 days") && any(h, "2027-01-22")
    });
    for words in [
        "pay.example.com",
        "Example Issuing CA R2",
        "2026-10-17",
        "RSA 2048",
        "leaf and 1 more in the bundle",
        "Ingress payments",
    ] {
        assert!(any(&h, words), "{words}");
    }
    assert!(any(&h, "It drops tls.key unparsed"));
}
