//! The release feed against a loopback server (rule E4: no real endpoint). Each case says where
//! its expected value comes from.

use super::HttpClient;
use super::updates::{RELEASES_PAGE, UpdateFailure, UpdateOutcome, check};
use crate::external::OfflineGate;
use crate::external::test_server::{answer, serve};

fn client(gate: &OfflineGate) -> HttpClient {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    HttpClient::new(gate.clone(), false)
}

fn release(tag: &str, url: &str) -> String {
    answer(
        "200 OK",
        "Content-Type: application/json\r\n",
        &format!(r#"{{"tag_name":"{tag}","html_url":"{url}","draft":false,"prerelease":false}}"#),
    )
}

const LATEST: &str = "/repos/DevanshChoubey/lensAI/releases/latest";

#[tokio::test]
async fn a_newer_release_is_reported_with_its_page_and_nothing_identifying_is_sent() {
    // provenance: derived from semver 2.0.0 (0.9.0 < 0.10.0, numbers compare as numbers) and
    // from the mock's words ("shows a newer version with a link, nothing is downloaded").
    let page = format!("{RELEASES_PAGE}/tag/v0.10.0");
    let (base, seen) = serve(vec![release("v0.10.0", &page)]).await;
    let got = check(
        &client(&OfflineGate::new()),
        &format!("{base}{LATEST}"),
        "0.9.0",
    )
    .await;
    assert_eq!(
        got,
        UpdateOutcome::Newer {
            version: "v0.10.0".to_owned(),
            url: page
        }
    );
    let request = seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(
        request.starts_with(&format!("get {} http/1.1", LATEST.to_ascii_lowercase())),
        "{request}"
    );
    assert!(!request.contains("authorization"), "{request}");
    assert!(
        !request.contains("0.9.0"),
        "the running version is not sent: {request}"
    );
}

#[tokio::test]
async fn the_same_or_an_older_release_is_up_to_date() {
    // provenance: derived from semver 2.0.0 precedence.
    for (running, tag) in [("0.9.0", "v0.9.0"), ("1.0.0", "v0.9.9"), ("1.0.0", "1.0.0")] {
        let (base, _) = serve(vec![release(tag, "x")]).await;
        let got = check(
            &client(&OfflineGate::new()),
            &format!("{base}{LATEST}"),
            running,
        )
        .await;
        assert_eq!(
            got,
            UpdateOutcome::UpToDate {
                latest: tag.to_owned()
            },
            "{running} vs {tag}"
        );
    }
}

#[tokio::test]
async fn a_pre_release_is_older_than_its_release() {
    // provenance: derived from semver 2.0.0, section 11: 1.0.0-rc.1 < 1.0.0.
    let (base, _) = serve(vec![release("v1.0.0", "x")]).await;
    let got = check(
        &client(&OfflineGate::new()),
        &format!("{base}{LATEST}"),
        "1.0.0-rc.1",
    )
    .await;
    assert_eq!(
        got,
        UpdateOutcome::Newer {
            version: "v1.0.0".to_owned(),
            url: RELEASES_PAGE.to_owned()
        },
        "a link that is not this repository's releases page becomes the releases page"
    );
}

#[tokio::test]
async fn a_failed_check_is_never_called_up_to_date() {
    // provenance: derived from rule A1 (a value or a typed error): each of these is Failed.
    let cases = [
        answer("404 Not Found", "", "{}"),
        answer("200 OK", "", "not json"),
        answer("200 OK", "", r#"{"name":"x"}"#),
        answer("200 OK", "", r#"{"tag_name":"nightly"}"#),
        answer("200 OK", "", r#"{"tag_name":"v2.0.0","draft":true}"#),
    ];
    for reply in cases {
        let (base, _) = serve(vec![reply.clone()]).await;
        let got = check(
            &client(&OfflineGate::new()),
            &format!("{base}{LATEST}"),
            "1.0.0",
        )
        .await;
        assert!(matches!(got, UpdateOutcome::Failed(_)), "{reply}: {got:?}");
    }
}

#[tokio::test]
async fn a_404_names_its_status_and_offline_sends_nothing() {
    // provenance: derived from rule D6 (Offline sends nothing) and E4.
    let (base, seen) = serve(vec![answer("404 Not Found", "", "{}")]).await;
    let got = check(
        &client(&OfflineGate::new()),
        &format!("{base}{LATEST}"),
        "1.0.0",
    )
    .await;
    assert_eq!(
        got,
        UpdateOutcome::Failed(UpdateFailure::Status { status: 404 })
    );
    let gate = OfflineGate::new();
    gate.set(true);
    let (base, seen_offline) = serve(vec![release("v9.0.0", "x")]).await;
    let got = check(&client(&gate), &format!("{base}{LATEST}"), "1.0.0").await;
    assert_eq!(got, UpdateOutcome::Failed(UpdateFailure::Offline));
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(seen_offline.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nothing_listening_is_a_failure_that_says_so() {
    // provenance: derived from rule A1: an unreachable feed is an error, not "up to date".
    let got = check(
        &client(&OfflineGate::new()),
        "http://127.0.0.1:1/x",
        "1.0.0",
    )
    .await;
    assert!(
        matches!(
            got,
            UpdateOutcome::Failed(UpdateFailure::CannotConnect { .. })
        ),
        "{got:?}"
    );
}

#[tokio::test]
async fn a_redirect_is_not_followed_so_only_the_feed_is_asked() {
    // provenance: derived from rule D6 (only the host the user's choice names is contacted) and
    // RFC 9110 section 15.4 (a 3xx answer names another place; following it is the client's
    // choice): the second server must see nothing, and a 302 is not a release.
    let (other, other_seen) = serve(vec![release("v9.0.0", "x")]).await;
    let redirect = answer("302 Found", &format!("Location: {other}{LATEST}\r\n"), "");
    let (base, _) = serve(vec![redirect]).await;
    let got = check(
        &client(&OfflineGate::new()),
        &format!("{base}{LATEST}"),
        "1.0.0",
    )
    .await;
    assert_eq!(
        got,
        UpdateOutcome::Failed(UpdateFailure::Status { status: 302 })
    );
    assert!(other_seen.lock().unwrap().is_empty());
}
