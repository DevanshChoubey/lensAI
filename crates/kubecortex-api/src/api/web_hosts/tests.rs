//! Wave 36 on `Api`: the update check and the Git host token, over a loopback server and a map
//! keychain (rule E4: no real endpoint, never the OS keychain).
#![cfg(feature = "fixtures")]

use super::{UPDATE_INTERVAL_SECS, update_due};
use crate::api::test_support_free::{api_over, wait_ticket};
use crate::external::OfflineGate;
use crate::external::secret::Secret;
use crate::external::test_server::{answer, serve};
use crate::web::HttpClient;
use crate::web::git_host::{GitHostError, MemoryTokenStore, TokenStore};
use crate::web::updates::UpdateOutcome;
use crate::{Api, FixtureBackend};
use kubecortex_core::UpdateCheck;
use std::sync::Arc;

struct Rig {
    api: Api,
    tokens: Arc<MemoryTokenStore>,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
    _runtime: tokio::runtime::Runtime,
}

fn rig(replies: Vec<String>) -> Rig {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (base, seen) = runtime.block_on(serve(replies));
    let tokens = Arc::new(MemoryTokenStore::default());
    let api = api_over(Arc::new(FixtureBackend::demo())).with_web(
        Arc::new(HttpClient::new(OfflineGate::new(), false)),
        tokens.clone(),
        format!("{base}/releases/latest"),
        base,
    );
    Rig {
        api,
        tokens,
        seen,
        _runtime: runtime,
    }
}

#[test]
fn weekly_is_due_when_never_checked_or_a_week_has_passed_and_off_never_is() {
    // provenance: derived from the mock ("once a week, and when you turn it on") and rule D6.
    let now = 1_800_000_000;
    assert!(!update_due(UpdateCheck::Off, None, now));
    assert!(!update_due(UpdateCheck::Off, Some(0), now));
    assert!(update_due(UpdateCheck::Weekly, None, now));
    assert!(!update_due(
        UpdateCheck::Weekly,
        Some(now - UPDATE_INTERVAL_SECS + 1),
        now
    ));
    assert!(update_due(
        UpdateCheck::Weekly,
        Some(now - UPDATE_INTERVAL_SECS),
        now
    ));
    assert!(
        update_due(UpdateCheck::Weekly, Some(now + 5), now),
        "a clock moved back is due"
    );
    assert_eq!(UPDATE_INTERVAL_SECS, 604_800, "7 * 24 * 3600");
}

#[test]
fn a_check_answers_and_records_when_it_ran() {
    // provenance: derived from the mock ("a newer version is shown with a link") and from the
    // setting's meaning: last_checked is when the feed was asked.
    let rig = rig(vec![answer(
        "200 OK",
        "",
        r#"{"tag_name":"v9.9.9","html_url":"https://github.com/DevanshChoubey/lensAI/releases/tag/v9.9.9"}"#,
    )]);
    assert_eq!(
        rig.api.settings_store().settings().update_last_checked,
        None
    );
    let got = wait_ticket(rig.api.update_check("0.1.0"));
    assert!(matches!(got, UpdateOutcome::Newer { .. }), "{got:?}");
    assert!(
        rig.api
            .settings_store()
            .settings()
            .update_last_checked
            .is_some()
    );
    assert_eq!(rig.seen.lock().unwrap().len(), 1);
}

#[test]
fn connect_checks_the_token_then_keeps_it_in_the_keychain_and_the_login_in_the_settings() {
    // provenance: derived from design/mock/NOTES.md F7 (token in the OS keychain, a connected
    // state) and rule D7 (the token is in no setting).
    let rig = rig(vec![answer("200 OK", "", r#"{"login":"example-user"}"#)]);
    let link = wait_ticket(rig.api.git_host_connect(Secret::new("ghp_exampletoken"))).unwrap();
    assert_eq!(link.login, "example-user");
    assert_eq!(
        rig.tokens.get().unwrap().unwrap().expose(),
        "ghp_exampletoken"
    );
    let settings = rig.api.settings_store().settings();
    assert_eq!(settings.git_host, Some(link));
    assert!(!format!("{settings:?}").contains("ghp_"));
}

#[test]
fn a_refused_or_empty_token_keeps_nothing() {
    // provenance: derived from rule A1 and D7: nothing is kept for a token that was not accepted.
    let rig = rig(vec![answer("401 Unauthorized", "", "{}")]);
    let error = wait_ticket(rig.api.git_host_connect(Secret::new("ghp_bad"))).unwrap_err();
    assert_eq!(error, GitHostError::Refused { status: 401 });
    assert!(rig.tokens.get().unwrap().is_none());
    assert_eq!(rig.api.settings_store().settings().git_host, None);
    let error = wait_ticket(rig.api.git_host_connect(Secret::new("   "))).unwrap_err();
    assert_eq!(error, GitHostError::Empty);
    assert_eq!(
        rig.seen.lock().unwrap().len(),
        1,
        "an empty token is not sent"
    );
}

#[test]
fn remove_deletes_the_token_and_forgets_the_login() {
    // provenance: derived from design/mock/NOTES.md F7 (Connect, connected state, Remove).
    let rig = rig(vec![answer("200 OK", "", r#"{"login":"example-user"}"#)]);
    wait_ticket(rig.api.git_host_connect(Secret::new("ghp_exampletoken"))).unwrap();
    wait_ticket(rig.api.git_host_remove()).unwrap();
    assert!(rig.tokens.get().unwrap().is_none());
    assert_eq!(rig.api.settings_store().settings().git_host, None);
    wait_ticket(rig.api.git_host_remove()).unwrap();
}
