//! Wave 36 on `Api`: saving an External URL puts the secret in the keychain only, a password in
//! the address is refused, and leaving External forgets what it kept. Over the fixture backend
//! and a map keychain (rule E4); the reads over a URL are tested in
//! `kube_backend/tests_prometheus_external.rs`.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket, wait_until};
use super::{Api, ExternalSaveError};
use crate::FixtureBackend;
use crate::external::ExternalSecret;
use crate::external::secrets::{Items, MemoryItems};
use kubecortex_core::{AwsCredentials, ContextId, ExternalAuth, ExternalPrometheus, MetricsSource};
use std::sync::Arc;

fn context() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn rig() -> (Api, Arc<MemoryItems>) {
    let items = Arc::new(MemoryItems::default());
    let shared: Arc<dyn Items> = items.clone();
    let api = api_over(Arc::new(FixtureBackend::demo())).with_secret_items(shared);
    (api, items)
}

fn external(auth: ExternalAuth) -> ExternalPrometheus {
    ExternalPrometheus {
        url: "https://metrics.example.com/prometheus".to_owned(),
        auth,
    }
}

#[test]
fn saving_with_a_token_keeps_it_in_the_keychain_and_out_of_the_settings() {
    // provenance: derived from design section 8 and rule D7: the token is kept in the OS keychain
    // only; the setting holds the address and the kind of sign-in.
    let (api, items) = rig();
    let auth = ExternalAuth::Bearer;
    wait_ticket(api.metrics_store_external_secret(
        &context(),
        &external(auth.clone()),
        ExternalSecret::new("example-token-value"),
    ))
    .unwrap();
    api.metrics_use_external(&context(), external(auth.clone()))
        .unwrap();
    assert_eq!(items.accounts(), vec!["staging-eu|bearer-token".to_owned()]);
    let settings = api.settings_store().settings();
    assert_eq!(
        settings.metrics_source("staging-eu"),
        MetricsSource::External(external(auth.clone()))
    );
    assert!(!format!("{settings:?}").contains("example-token-value"));
    assert_eq!(
        wait_ticket(api.metrics_external_secret_saved(&context(), &auth)),
        Ok(true)
    );
    assert_eq!(
        wait_ticket(api.metrics_external_secret_saved(&context(), &ExternalAuth::None)),
        Ok(true)
    );
}

#[test]
fn an_address_with_a_password_is_refused_and_nothing_changes() {
    // provenance: derived from rule D7: a password in the address would reach settings.toml.
    let (api, _items) = rig();
    let mut bad = external(ExternalAuth::None);
    bad.url = "https://reader:hunter2@metrics.example.com".to_owned();
    let error = api.metrics_use_external(&context(), bad).unwrap_err();
    assert!(matches!(error, ExternalSaveError::Invalid(_)), "{error}");
    assert!(!error.to_string().contains("hunter2"), "{error}");
    assert_eq!(
        api.settings_store().settings().metrics_source("staging-eu"),
        MetricsSource::Auto
    );
}

#[test]
fn a_sign_in_with_a_missing_field_is_refused() {
    // provenance: derived from the mock: Basic needs a user, SigV4 a region and a profile or key.
    let (api, _items) = rig();
    for auth in [
        ExternalAuth::Basic {
            user: String::new(),
        },
        ExternalAuth::SigV4 {
            region: String::new(),
            credentials: AwsCredentials::Profile {
                name: "p".to_owned(),
            },
        },
        ExternalAuth::SigV4 {
            region: "eu-west-1".to_owned(),
            credentials: AwsCredentials::Keys {
                access_key_id: String::new(),
            },
        },
    ] {
        assert!(matches!(
            api.metrics_use_external(&context(), external(auth)),
            Err(ExternalSaveError::Invalid(_))
        ),);
    }
}

#[test]
fn going_back_to_auto_or_changing_the_sign_in_forgets_the_old_secret() {
    // provenance: derived from rule D7 and the design: a secret kept for an External URL does not
    // outlive the choice that needed it.
    let (api, items) = rig();
    wait_ticket(api.metrics_store_external_secret(
        &context(),
        &external(ExternalAuth::Bearer),
        ExternalSecret::new("token"),
    ))
    .unwrap();
    api.metrics_use_external(&context(), external(ExternalAuth::Bearer))
        .unwrap();
    // Same address, now with no sign-in: the token goes.
    api.metrics_use_external(&context(), external(ExternalAuth::None))
        .unwrap();
    wait_until(|| items.accounts().is_empty());
    // A secret saved again, then back to Auto: it goes too.
    wait_ticket(api.metrics_store_external_secret(
        &context(),
        &external(ExternalAuth::Bearer),
        ExternalSecret::new("token"),
    ))
    .unwrap();
    api.metrics_use_external(&context(), external(ExternalAuth::Bearer))
        .unwrap();
    api.set_metrics_source(&context(), MetricsSource::Auto)
        .unwrap();
    wait_until(|| items.accounts().is_empty());
}

#[test]
fn the_test_button_over_a_backend_that_cannot_test_says_unsupported_not_a_result() {
    // provenance: derived from rule A1: a backend that cannot run the test says so; no result is
    // invented.
    let (api, _items) = rig();
    let got =
        wait_ticket(api.metrics_test_external(&context(), external(ExternalAuth::None), None));
    assert!(
        matches!(got, kubecortex_core::QueryResult::Unsupported { .. }),
        "{got:?}"
    );
}

#[test]
fn a_refused_address_keeps_no_secret_in_the_keychain() {
    // provenance: derived from rule D7 and the save order: the form is checked before any secret
    // is kept, so a refused Save leaves nothing behind.
    let (api, items) = rig();
    let mut bad = external(ExternalAuth::Bearer);
    bad.url = "https://reader:hunter2@metrics.example.com".to_owned();
    let got = wait_ticket(api.metrics_store_external_secret(
        &context(),
        &bad,
        ExternalSecret::new("example-token-value"),
    ));
    assert!(got.is_err());
    assert_eq!(items.accounts(), Vec::<String>::new());
}
