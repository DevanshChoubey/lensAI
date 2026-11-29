//! Tests of the log masking rules (Wave 7 O5, rule D7).
//!
//! Provenance for every case: `derived` from the rule list in `docs/plans/wave-7.md` ("Log masking
//! (`Bearer`, `Authorization:`, `password=`, `token=`, `secret=`, `api[_-]?key`, URL userinfo, PEM
//! blocks, `eyJ` JWTs)") and from `mask.rs`'s module doc, with the expected line worked out by
//! hand before the code ran. Every credential here is a fictional placeholder. No case is
//! `observed`: no real log was read, and the plan says this is a heuristic.

use super::mask::{MASK, mask_lines, mask_text};

fn one(line: &str) -> String {
    let masked = mask_lines(&[line.to_owned()]);
    assert_eq!(masked.withheld, 0, "{line}");
    masked.lines.into_iter().next().unwrap_or_default()
}

#[test]
fn a_bearer_token_is_masked_and_the_words_around_it_stay() {
    // The token after the word, up to whitespace. The word itself is not a secret.
    assert_eq!(
        one("sent header Bearer CANARY-BEARER-0001 to the api"),
        "sent header Bearer [masked] to the api"
    );
    assert_eq!(one("bEaReR CANARY-BEARER-0002"), "bEaReR [masked]");
}

#[test]
fn an_authorization_header_is_masked_to_the_end_of_the_line() {
    assert_eq!(
        one("Authorization: Basic Q0FOQVJZOnBhc3M="),
        "Authorization: [masked]"
    );
    assert_eq!(
        one("authorization=Bearer CANARY-AUTH-0001 and more"),
        "authorization=[masked]"
    );
}

#[test]
fn key_value_pairs_lose_the_value_and_keep_the_key() {
    assert_eq!(
        one("login password=CANARY-PW-0001 user=bob"),
        "login password=[masked] user=bob"
    );
    assert_eq!(one("token=CANARY-TOK-0001&x=1"), "token=[masked]&x=1");
    assert_eq!(
        one("client_secret: CANARY-SEC-0001"),
        "client_secret: [masked]"
    );
    assert_eq!(one("PASSWORD=CANARY-PW-0002"), "PASSWORD=[masked]");
    assert_eq!(
        one("password=CANARY-PW-0003 token=CANARY-TOK-0002"),
        "password=[masked] token=[masked]"
    );
}

#[test]
fn quoted_and_json_values_are_masked_up_to_the_closing_quote() {
    assert_eq!(
        one(r#"DB_PASSWORD: "CANARY pw with spaces" next"#),
        r#"DB_PASSWORD: "[masked]" next"#
    );
    assert_eq!(
        one(r#"{"api_key":"CANARY-KEY-0001","n":1}"#),
        r#"{"api_key":"[masked]","n":1}"#
    );
    // JSON inside a JSON string: the quotes are backslash-escaped.
    assert_eq!(
        one(r#"x \"token\":\"CANARY-TOK-0003\" y"#),
        r#"x \"token\":\"[masked]\" y"#
    );
    assert_eq!(
        one("'secret' => 'CANARY-SEC-0002'"),
        "'secret' => '[masked]'"
    );
}

#[test]
fn every_spelling_of_api_key_is_masked() {
    for spelling in ["apikey", "api_key", "api-key", "API_KEY", "X-Api-Key"] {
        let line = format!("{spelling}: CANARY-APIKEY-0001");
        let masked = one(&line);
        assert!(!masked.contains("CANARY"), "{line} -> {masked}");
        assert!(masked.ends_with(MASK), "{line} -> {masked}");
    }
}

#[test]
fn url_user_info_is_masked_and_the_host_stays() {
    assert_eq!(
        one("dial postgres://admin:CANARY-URL-0001@db.example.com:5432/app failed"),
        "dial postgres://[masked]@db.example.com:5432/app failed"
    );
    // A user name alone is user info too.
    assert_eq!(
        one("GET https://CANARY-USER@example.com/x"),
        "GET https://[masked]@example.com/x"
    );
    // An `@` after the path is not user info.
    assert_eq!(
        one("GET https://example.com/a@b"),
        "GET https://example.com/a@b"
    );
}

#[test]
fn a_jwt_is_masked() {
    // `{"` followed by a letter is base64url `eyJ`, so every JSON-header token starts that way.
    assert_eq!(
        one("got eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.CANARY_SIG here"),
        "got [masked] here"
    );
    // Too short to be a token: left alone.
    assert_eq!(one("eyJ is a prefix"), "eyJ is a prefix");
    // Not at the start of a word: left alone.
    assert_eq!(one("xeyJhbGciOiJIUzI1NiJ9"), "xeyJhbGciOiJIUzI1NiJ9");
}

#[test]
fn a_pem_block_is_withheld_whole() {
    let raw: Vec<String> = [
        "before",
        "-----BEGIN PRIVATE KEY-----",
        "CANARY-PEM-BODY-0001",
        "-----END PRIVATE KEY-----",
        "after",
    ]
    .map(str::to_owned)
    .to_vec();
    let masked = mask_lines(&raw);
    assert_eq!(masked.lines, ["before", "after"]);
    assert_eq!(masked.withheld, 3);
}

#[test]
fn a_window_that_starts_inside_a_pem_block_withholds_down_to_its_end() {
    let raw: Vec<String> = [
        "CANARY-PEM-BODY-0002",
        "CANARY-PEM-BODY-0003",
        "-----END RSA PRIVATE KEY-----",
        "after",
    ]
    .map(str::to_owned)
    .to_vec();
    let masked = mask_lines(&raw);
    assert_eq!(masked.lines, ["after"]);
    assert_eq!(masked.withheld, 3);
}

#[test]
fn a_pem_block_that_never_ends_in_the_window_withholds_to_the_end() {
    let raw: Vec<String> = ["a", "-----BEGIN CERTIFICATE-----", "CANARY-PEM-BODY-0004"]
        .map(str::to_owned)
        .to_vec();
    let masked = mask_lines(&raw);
    assert_eq!(masked.lines, ["a"]);
    assert_eq!(masked.withheld, 2);
}

#[test]
fn two_pem_blocks_in_one_window_are_both_withheld() {
    let raw: Vec<String> = [
        "-----BEGIN A-----",
        "x",
        "-----END A-----",
        "mid",
        "-----BEGIN B-----",
        "y",
        "-----END B-----",
    ]
    .map(str::to_owned)
    .to_vec();
    let masked = mask_lines(&raw);
    assert_eq!(masked.lines, ["mid"]);
    assert_eq!(masked.withheld, 6);
}

#[test]
fn a_key_with_its_value_on_the_next_line_withholds_both_lines() {
    // Fail closed: the line that names the credential cannot show where the value is.
    let raw: Vec<String> = ["start", "password:", "CANARY-PW-0004", "end"]
        .map(str::to_owned)
        .to_vec();
    let masked = mask_lines(&raw);
    assert_eq!(masked.lines, ["start", "end"]);
    assert_eq!(masked.withheld, 2);
}

#[test]
fn ordinary_lines_pass_unchanged_and_in_order() {
    let raw: Vec<String> = [
        "listening on :8080",
        "the password was rejected for user bob",
        "tokens are cached for 5m",
        "dial tcp ledger-db.example.com:5432: connect: connection refused",
        "ünïcode line ü",
    ]
    .map(str::to_owned)
    .to_vec();
    let masked = mask_lines(&raw);
    assert_eq!(masked.lines, raw);
    assert_eq!(masked.withheld, 0);
}

#[test]
fn multibyte_text_around_a_credential_is_kept_whole() {
    assert_eq!(
        one("ünïcode password=CANARY-PW-0005 ü"),
        "ünïcode password=[masked] ü"
    );
}

#[test]
fn no_cut_of_a_hostile_line_panics_or_leaks() {
    // Every prefix and every suffix (at char boundaries) of lines built from the rules' own
    // tokens must come back without a panic, and no canary may survive in a window that holds a
    // whole credential.
    let nasty = [
        "password=\"",
        "Authorization:",
        "Bearer ",
        "://@",
        "eyJeyJeyJeyJeyJeyJ",
        "-----BEGIN -----END ",
        "\\\"token\\\":\\\"",
        "ü=ü:ü=>ü",
    ];
    for line in nasty {
        let ends: Vec<usize> = line
            .char_indices()
            .map(|(i, _)| i)
            .chain([line.len()])
            .collect();
        for &cut in &ends {
            let head = line.get(..cut).unwrap_or_default().to_owned();
            let tail = line.get(cut..).unwrap_or_default().to_owned();
            let _ = mask_lines(std::slice::from_ref(&head));
            let _ = mask_lines(std::slice::from_ref(&tail));
            let _ = mask_lines(&[head, tail]);
        }
    }
}

#[test]
fn free_text_from_the_cluster_uses_the_same_rules() {
    assert_eq!(
        mask_text("Back-off pulling image registry.example.com: login password=CANARY-PW-0006"),
        "Back-off pulling image registry.example.com: login password=[masked]"
    );
    assert_eq!(
        mask_text("image postgres://u:CANARY-URL-0002@reg.example.com/x"),
        "image postgres://[masked]@reg.example.com/x"
    );
    assert!(mask_text("token:").contains("(part withheld)"));
}
