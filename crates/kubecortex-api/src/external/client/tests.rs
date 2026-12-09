//! The client against a local test server (rule E4: no real endpoint). Each case says where its
//! expected value comes from.

use super::*;
use crate::external::secrets::Credentials;
use crate::external::sigv4::Keys;
use crate::external::test_server::{answer, serve};
use kubecortex_core::SystemClock;

fn sender(gate: &OfflineGate) -> Sender {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    Sender::new(gate.clone(), Arc::new(SystemClock), false)
}

const BUILDINFO: &str = "/api/v1/status/buildinfo";
const OK_BODY: &str = r#"{"status":"success","data":{"version":"2.53.1"}}"#;

#[tokio::test]
async fn a_prometheus_answer_is_returned_and_no_credentials_are_sent_for_none() {
    // provenance: derived from the Prometheus HTTP API docs: a success envelope is
    // `{"status":"success","data":...}`.
    let (base, seen) = serve(vec![answer("200 OK", "", OK_BODY)]).await;
    let got = sender(&OfflineGate::new())
        .get(&base, BUILDINFO, &Credentials::None)
        .await
        .unwrap();
    assert_eq!(got["data"]["version"], "2.53.1");
    let request = seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(
        request.starts_with("get /api/v1/status/buildinfo http/1.1"),
        "{request}"
    );
    assert!(!request.contains("authorization"), "{request}");
}

#[tokio::test]
async fn the_base_path_is_kept_and_the_slash_is_not_doubled() {
    // provenance: derived from the mock: "The Prometheus HTTP API base. KubeCortex AI adds
    // /api/v1/... to it", so `<base>/prometheus/` + `/api/v1/query` is one slash.
    let (base, seen) = serve(vec![answer("200 OK", "", OK_BODY)]).await;
    sender(&OfflineGate::new())
        .get(
            &format!("{base}/prometheus/"),
            "/api/v1/query?query=up",
            &Credentials::None,
        )
        .await
        .unwrap();
    assert!(seen.lock().unwrap()[0].starts_with("GET /prometheus/api/v1/query?query=up HTTP/1.1"));
}

#[tokio::test]
async fn bearer_basic_and_sigv4_each_send_their_header() {
    // provenance: derived from RFC 6750 (`Authorization: Bearer <token>`) and RFC 7617 (basic is
    // base64 of `user:password`: "reader:pw" is cmVhZGVyOnB3), and the AWS SigV4 docs (the
    // header is `AWS4-HMAC-SHA256 Credential=<id>/<date>/<region>/aps/aws4_request, ...` with
    // an `x-amz-date` header).
    let (base, seen) = serve(vec![
        answer("200 OK", "", OK_BODY),
        answer("200 OK", "", OK_BODY),
        answer("200 OK", "", OK_BODY),
    ])
    .await;
    let s = sender(&OfflineGate::new());
    s.get(
        &base,
        BUILDINFO,
        &Credentials::Bearer(Secret::new("example-token-value")),
    )
    .await
    .unwrap();
    s.get(
        &base,
        BUILDINFO,
        &Credentials::Basic {
            user: "reader".to_owned(),
            password: Secret::new("pw"),
        },
    )
    .await
    .unwrap();
    s.get(
        &base,
        BUILDINFO,
        &Credentials::SigV4 {
            region: "eu-west-1".to_owned(),
            keys: Keys {
                access_key_id: "EXAMPLEKEYID000000".to_owned(),
                secret_access_key: Secret::new("example-secret"),
                session_token: Some(Secret::new("example-session")),
            },
        },
    )
    .await
    .unwrap();
    let seen = seen.lock().unwrap();
    let lower: Vec<String> = seen.iter().map(|r| r.to_ascii_lowercase()).collect();
    assert!(
        lower[0].contains("authorization: bearer example-token-value"),
        "{}",
        seen[0]
    );
    assert!(
        lower[1].contains("authorization: basic cmvhzgvyonb3"),
        "{}",
        seen[1]
    );
    assert!(
        lower[2].contains("authorization: aws4-hmac-sha256 credential=examplekeyid000000/"),
        "{}",
        seen[2]
    );
    assert!(
        lower[2].contains("/eu-west-1/aps/aws4_request"),
        "{}",
        seen[2]
    );
    assert!(
        lower[2].contains("signedheaders=host;x-amz-date;x-amz-security-token"),
        "{}",
        seen[2]
    );
    assert!(lower[2].contains("x-amz-date: "), "{}", seen[2]);
    assert!(
        lower[2].contains("x-amz-security-token: example-session"),
        "{}",
        seen[2]
    );
}

#[tokio::test]
async fn a_refusal_that_carries_a_prometheus_error_body_is_still_refused() {
    // provenance: derived from the mock's Refused card: the status decides, whatever the body
    // looks like (a gateway in front of Prometheus may answer in Prometheus's own envelope).
    let envelope = r#"{"status":"error","errorType":"unauthorized","error":"no"}"#;
    let (base, _) = serve(vec![
        answer("401 Unauthorized", "", envelope),
        answer("403 Forbidden", "", envelope),
    ])
    .await;
    let s = sender(&OfflineGate::new());
    for status in [401, 403] {
        assert_eq!(
            s.get(&base, BUILDINFO, &Credentials::None)
                .await
                .unwrap_err(),
            ExternalFailure::Refused { status }
        );
    }
}

#[tokio::test]
async fn a_401_or_403_is_refused_with_its_status() {
    // provenance: derived from the mock's Refused card (401 for a token, 403 for a signature).
    let (base, _) = serve(vec![
        answer("401 Unauthorized", "", "nope"),
        answer(
            "403 Forbidden",
            "",
            r#"{"message":"signature does not match"}"#,
        ),
    ])
    .await;
    let s = sender(&OfflineGate::new());
    assert_eq!(
        s.get(&base, BUILDINFO, &Credentials::None)
            .await
            .unwrap_err(),
        ExternalFailure::Refused { status: 401 }
    );
    assert_eq!(
        s.get(&base, BUILDINFO, &Credentials::None)
            .await
            .unwrap_err(),
        ExternalFailure::Refused { status: 403 }
    );
}

#[tokio::test]
async fn a_404_html_page_and_a_non_json_200_are_not_prometheus() {
    // provenance: derived from the mock's Not Prometheus card: "answered 404 with an HTML page".
    let (base, _) = serve(vec![
        answer(
            "404 Not Found",
            "Content-Type: text/html\r\n",
            "<html>nope</html>",
        ),
        answer("200 OK", "", "<html>welcome</html>"),
        answer("200 OK", "", r#"{"hello":"world"}"#),
    ])
    .await;
    let s = sender(&OfflineGate::new());
    let first = s
        .get(&base, BUILDINFO, &Credentials::None)
        .await
        .unwrap_err();
    assert!(
        matches!(&first, ExternalFailure::NotPrometheus { path, detail }
            if path == BUILDINFO && detail.contains("404")),
        "{first:?}"
    );
    let second = s
        .get(&base, BUILDINFO, &Credentials::None)
        .await
        .unwrap_err();
    assert!(
        matches!(second, ExternalFailure::NotPrometheus { .. }),
        "{second:?}"
    );
    // Valid JSON that is not an envelope is returned for the parser to refuse (as in-cluster).
    let third = s.get(&base, BUILDINFO, &Credentials::None).await.unwrap();
    assert!(kubecortex_kube::prometheus::parse_buildinfo(&third).is_err());
}

#[tokio::test]
async fn nothing_listening_is_cannot_connect() {
    // provenance: derived from the mock's Can't connect card. Port 1 on loopback refuses.
    let got = sender(&OfflineGate::new())
        .get("http://127.0.0.1:1", BUILDINFO, &Credentials::None)
        .await
        .unwrap_err();
    assert!(
        matches!(got, ExternalFailure::CannotConnect { .. }),
        "{got:?}"
    );
}

#[tokio::test]
async fn a_redirect_is_not_followed_so_credentials_stay_on_the_typed_address() {
    // provenance: derived from the mock: credentials are "never sent anywhere but this URL". The
    // second server must see no request.
    let (elsewhere, other_seen) = serve(vec![answer("200 OK", "", OK_BODY)]).await;
    let redirect = answer(
        "302 Found",
        &format!("Location: {elsewhere}/api/v1/status/buildinfo\r\n"),
        "",
    );
    let (base, _) = serve(vec![redirect]).await;
    let got = sender(&OfflineGate::new())
        .get(
            &base,
            BUILDINFO,
            &Credentials::Bearer(Secret::new("example-token-value")),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(got, ExternalFailure::NotPrometheus { .. }),
        "{got:?}"
    );
    assert!(other_seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn offline_sends_nothing() {
    // provenance: derived from design section 8 and rule D6: while Offline is on nothing is sent.
    let (base, seen) = serve(vec![answer("200 OK", "", OK_BODY)]).await;
    let gate = OfflineGate::new();
    gate.set(true);
    let s = sender(&gate);
    assert_eq!(
        s.get(&base, BUILDINFO, &Credentials::None)
            .await
            .unwrap_err(),
        ExternalFailure::Offline
    );
    assert!(seen.lock().unwrap().is_empty());
    // Off again: the same sender, the same gate, sends.
    gate.set(false);
    s.get(&base, BUILDINFO, &Credentials::None).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_server_that_echoes_the_secret_back_does_not_put_it_in_the_error() {
    // provenance: derived from rule D7: errors never carry a secret, even one the server echoes.
    let (base, _) = serve(vec![answer(
        "500 Internal Server Error",
        "",
        "bad token example-token-value",
    )])
    .await;
    let got = sender(&OfflineGate::new())
        .get(
            &base,
            BUILDINFO,
            &Credentials::Bearer(Secret::new("example-token-value")),
        )
        .await
        .unwrap_err();
    assert!(
        !format!("{got:?}").contains("example-token-value"),
        "{got:?}"
    );
}

#[tokio::test]
async fn a_body_over_the_limit_is_an_error_not_a_cut_off_value() {
    // provenance: derived from the in-cluster rule (`BODY_LIMIT`, A1): never a partial answer.
    let big = "x".repeat(BODY_LIMIT + 1);
    let (base, _) = serve(vec![answer("200 OK", "", &big)]).await;
    let got = sender(&OfflineGate::new())
        .get(&base, BUILDINFO, &Credentials::None)
        .await
        .unwrap_err();
    assert!(
        matches!(got, ExternalFailure::NotPrometheus { .. }),
        "{got:?}"
    );
}
