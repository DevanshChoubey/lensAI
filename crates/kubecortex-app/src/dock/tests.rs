//! The dock's context chip, the mismatch notice and the tab cross, over the demo fixtures.
//!
//! provenance: derived from the Wave 19 mock (`design/mock/index.html`, "U3, U30: dock" and the
//! `.dmis19`, `.dmisb19`, `.dctx19` rules, and NOTES rows U3, U28, U30). The words are the mock's.

use super::context::{
    CHIP_MAX, TITLE_MAX, mid, notice_words, strip_words, switch_words, title_without_context,
};

#[test]
fn a_name_that_fits_is_kept_and_a_long_one_loses_its_middle() {
    // derived: `mid(text, max)` keeps both ends and puts one ellipsis between, at most `max`
    // characters in all. "payments-gateway-eu" is 19 characters; to 18 it keeps 17: the first 9
    // ("payments-") and the last 8 ("teway-eu").
    assert_eq!(mid("payments-gateway", CHIP_MAX), "payments-gateway");
    assert_eq!(mid("payments-gateway-eu", CHIP_MAX), "payments-…teway-eu");
    assert_eq!(mid("payments-gateway-eu", CHIP_MAX).chars().count(), 18);
    assert_eq!(mid("abcdefghij", 5), "ab…ij");
    assert_eq!(mid("abc", 5), "abc");
    assert_eq!(mid("", 5), "");
}

#[test]
fn a_shortened_title_keeps_its_first_and_last_characters() {
    // derived: a pod name of 28 characters shortened to TITLE_MAX = 24 keeps 23 characters of the
    // name, 12 at the start and 11 at the end, so its start and its random suffix both show.
    let name = "checkout-api-7d9f8c6b5-2xkqp";
    let short = mid(name, TITLE_MAX);
    assert_eq!(short.chars().count(), TITLE_MAX);
    assert!(short.starts_with("checkout-ap"));
    assert!(short.ends_with("6b5-2xkqp"));
    assert!(short.contains('…'));
}

#[test]
fn the_context_leaves_the_title_when_the_chip_says_it() {
    // derived: mock: "kubectl: staging-eu" is "kubectl" beside a staging-eu chip; a title that
    // does not end in the context is whole.
    assert_eq!(
        title_without_context("kubectl: staging-eu", "staging-eu"),
        "kubectl"
    );
    assert_eq!(
        title_without_context("sh: checkout-api-7d9f8c6b5-2xkqp", "staging-eu"),
        "sh: checkout-api-7d9f8c6b5-2xkqp"
    );
    assert_eq!(
        title_without_context("staging-eu", "staging-eu"),
        "staging-eu"
    );
}

#[test]
fn the_mismatch_words_are_the_mocks() {
    // derived: NOTES U3, word for word.
    assert_eq!(
        strip_words("staging-eu", "prod-payments"),
        "Terminal on staging-eu, not prod-payments"
    );
    assert_eq!(
        notice_words("staging-eu", "prod-payments"),
        "This terminal is on staging-eu. You are viewing prod-payments. Commands typed here run \
         against staging-eu."
    );
    assert_eq!(
        switch_words("prod-payments"),
        "Switch to a prod-payments terminal"
    );
}

#[cfg(unix)]
mod app {
    //! The whole app with one scripted local terminal on staging-eu.

    use crate::app::App;
    use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
    use crate::shell::ClockZone;
    use egui_kittest::{Harness, kittest::Queryable};
    use kubecortex_api::FixtureBackend;
    use std::sync::Arc;

    type H = Harness<'static, App>;

    /// A fixture kubeconfig holding only `staging-eu` and a fixture token, nothing real.
    const KUBECONFIG: &str = r"apiVersion: v1
kind: Config
current-context: staging-eu
clusters:
- name: staging-eu
  cluster:
    server: https://127.0.0.1:1
contexts:
- name: staging-eu
  context:
    cluster: staging-eu
    user: ops
users:
- name: ops
  user:
    token: fixture-token-not-real
";

    fn shown(h: &H, text: &str) -> bool {
        h.query_all_by_label_contains(text).next().is_some()
    }

    /// The demo with a terminal opened on staging-eu, the dock hidden, and prod-payments on show.
    fn terminal_on_staging_viewing_prod() -> H {
        let dir = std::env::temp_dir().join(format!("lens-tests-dock-w19-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        let kubeconfig = dir.join("kube-config");
        std::fs::write(&kubeconfig, KUBECONFIG).expect("a fixture kubeconfig");
        let config = kubecortex_api::LocalTerminalConfig {
            shell: Some("/bin/sh".into()),
            shell_args: vec![
                "-c".into(),
                "printf 'scripted-local-ready\\r\\n'; sleep 30".into(),
            ],
            runtime_dir: Some(dir.clone()),
            user_kubeconfigs: Some(vec![kubeconfig]),
            working_dir: Some(dir),
            environment: None,
        };
        let app = App::new(
            Arc::new(FixtureBackend::demo()),
            Arc::new(TestClock::default()),
            Arc::new(|| {}),
        )
        .with_zone(ClockZone::Utc)
        .with_local_terminal(config);
        let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
        wait_until(&mut h, "the context list", |h| {
            has_label(h, "Pick a context")
        });
        h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
        wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
        h.get_by_label("New terminal").click();
        h.run_steps(3);
        h.get_by_label_contains("Local terminal in staging-eu")
            .click();
        wait_until(&mut h, "the output", |h| shown(h, "scripted-local-ready"));
        h
    }

    #[test]
    fn on_its_own_context_a_terminal_raises_no_notice() {
        let h = terminal_on_staging_viewing_prod();
        assert!(!shown(&h, "This terminal is on"));
        assert!(!shown(&h, "Terminal on staging-eu, not"));
    }

    #[test]
    fn the_open_dock_says_which_context_its_commands_run_against() {
        // derived: NOTES U3: the open dock shows the notice and the button when the active terminal
        // is on another context than the screen. Alt+3 is prod-payments in the demo.
        let mut h = terminal_on_staging_viewing_prod();
        h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num3);
        wait_until(&mut h, "prod-payments on show", |h| {
            shown(h, "This terminal is on staging-eu")
        });
        assert!(shown(
            &h,
            "This terminal is on staging-eu. You are viewing prod-payments. Commands typed here \
             run against staging-eu."
        ));
        assert!(shown(&h, "Switch to a prod-payments terminal"));
    }

    #[test]
    fn the_collapsed_strip_says_it_and_offers_switch() {
        // derived: NOTES U3: in the collapsed strip "Terminal on staging-eu, not prod-payments"
        // with Switch.
        let mut h = terminal_on_staging_viewing_prod();
        h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num3);
        wait_until(&mut h, "prod-payments on show", |h| {
            shown(h, "This terminal is on staging-eu")
        });
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
        h.run_steps(4);
        assert!(!shown(&h, "This terminal is on staging-eu"));
        assert!(shown(&h, "Terminal on staging-eu, not prod-payments"));
        h.get_by_label("Switch");
    }

    #[test]
    fn the_tab_names_its_session_and_its_cross_has_a_24_point_hit_area() {
        // derived: NOTES U28: the tab cross is a 24 px hit area; the tab's name keeps the
        // whole title while the chip and the shortened text are what is drawn (U30).
        let h = terminal_on_staging_viewing_prod();
        let cross = h.get_by_label("Close kubectl: staging-eu").rect();
        assert!(
            cross.width() >= 24.0 && cross.height() >= 24.0,
            "the cross is {:?}",
            cross.size()
        );
    }
}
