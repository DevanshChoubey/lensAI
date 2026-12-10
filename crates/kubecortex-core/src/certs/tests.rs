//! Provenance: `derived`. The fixtures are in `testdata/certs/` (made locally 2026-12-10 with
//! OpenSSL 3.5.5, commands in `generate.sh`). Every expected value below is read from the output
//! of `openssl x509 -in <file> -noout -subject -issuer -dates -ext subjectAltName -text`, which
//! is saved next to the files in `expected.txt` and quoted per test. The RFC 4514 string order
//! (most specific RDN first) is RFC 4514 section 2.1. The window is the SRE detector's 30 days
//! (`Thresholds::certificate_window` in `kubecortex-api`); the boundary counts as inside, as in
//! the detector (`left > window` skips). The clock is fixed: 2027-01-15T08:00:00Z.

use super::*;
use jiff::Timestamp;
use proptest::prelude::*;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/certs");

fn pem(file: &str) -> Vec<u8> {
    std::fs::read(format!("{DIR}/{file}")).unwrap()
}

fn ts(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn now() -> Timestamp {
    ts("2027-01-15T08:00:00Z")
}

fn window() -> Duration {
    Duration::from_hours(30 * 24)
}

fn dns(name: &str) -> San {
    San::Dns(name.to_owned())
}

#[test]
fn an_rsa_leaf_with_an_intermediate_is_read() {
    // openssl: subject=CN=pay.example.com; issuer=O=Example Org, CN=Example Issuing CA R2;
    // notBefore=Oct 17 00:00:00 2026 GMT; notAfter=Jan 22 00:00:00 2027 GMT;
    // SAN DNS:pay.example.com; rsaEncryption, Public-Key: (2048 bit); 2 certificates in the file.
    let c = parse_pem(&pem("pay-chain.pem")).unwrap();
    assert_eq!(c.subject_cn.as_deref(), Some("pay.example.com"));
    assert_eq!(c.subject, "CN=pay.example.com");
    assert_eq!(c.issuer_cn.as_deref(), Some("Example Issuing CA R2"));
    assert_eq!(c.issuer, "CN=Example Issuing CA R2,O=Example Org");
    assert_eq!(c.sans, vec![dns("pay.example.com")]);
    assert_eq!(c.not_before, ts("2026-10-17T00:00:00Z"));
    assert_eq!(c.not_after, ts("2027-01-22T00:00:00Z"));
    assert_eq!(c.key, KeyKind::Rsa { bits: 2048 });
    assert_eq!(c.key.label(), "RSA 2048");
    assert_eq!(c.chain_len, 2);
    assert_eq!(
        (c.not_before_day().as_str(), c.not_after_day().as_str()),
        ("2026-10-17", "2027-01-22")
    );
}

#[test]
fn an_ecdsa_leaf_lists_dns_and_ip_names() {
    // openssl: subject=CN=shop.example.com; notBefore=Nov 17 00:00:00 2026 GMT;
    // notAfter=Feb 16 00:00:00 2027 GMT; SAN DNS:shop.example.com, DNS:api.example.com,
    // IP Address:10.0.0.7; id-ecPublicKey, prime256v1 (NIST P-256); 2 certificates.
    let c = parse_pem(&pem("shop-chain.pem")).unwrap();
    assert_eq!(
        c.sans,
        vec![
            dns("shop.example.com"),
            dns("api.example.com"),
            San::Ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7))),
        ]
    );
    assert_eq!(c.not_before, ts("2026-11-17T00:00:00Z"));
    assert_eq!(c.not_after, ts("2027-02-16T00:00:00Z"));
    assert_eq!(c.key, KeyKind::Ec(EcCurve::P256));
    assert_eq!(c.key.label(), "ECDSA P-256");
    assert_eq!(c.chain_len, 2);
}

#[test]
fn a_leaf_alone_has_a_chain_of_one() {
    // openssl: checkout-leaf.pem holds 1 certificate; issuer=O=Example Org, CN=Example Root CA.
    let c = parse_pem(&pem("checkout-leaf.pem")).unwrap();
    assert_eq!(c.chain_len, 1);
    assert_eq!(c.issuer_cn.as_deref(), Some("Example Root CA"));
    assert_eq!(
        c.sans,
        vec![dns("checkout-api.checkout.svc"), dns("checkout-api")]
    );
}

#[test]
fn a_p384_key_names_its_curve() {
    // openssl: old-chain.pem: id-ecPublicKey, Public-Key: (384 bit), NIST CURVE: P-384.
    let c = parse_pem(&pem("old-chain.pem")).unwrap();
    assert_eq!(c.key, KeyKind::Ec(EcCurve::P384));
}

#[test]
fn a_certificate_with_only_san_names_is_a_value_with_no_common_name() {
    // openssl: wild-chain.pem: subject= (empty); SAN DNS:*.staging.example.com. RFC 5280
    // 4.1.2.6 allows an empty subject when the names are in the SAN extension.
    let c = parse_pem(&pem("wild-chain.pem")).unwrap();
    assert_eq!(c.subject_cn, None);
    assert_eq!(c.subject, "");
    assert_eq!(c.sans, vec![dns("*.staging.example.com")]);
}

fn expect_err(bytes: &[u8]) -> CertError {
    parse_pem(bytes).unwrap_err()
}

#[test]
fn input_that_is_not_a_pem_certificate_is_an_error_naming_why_and_never_a_date() {
    assert_eq!(expect_err(b""), CertError::NoCertificate);
    assert_eq!(expect_err(b" \n\t\n"), CertError::NoCertificate);
    assert!(matches!(
        expect_err(b"hello, this is not a certificate"),
        CertError::Unreadable(_)
    ));
    // Valid PEM framing and base64, but the DER inside is not a certificate.
    let bad_der = b"-----BEGIN CERTIFICATE-----\nAAECAwQFBgc=\n-----END CERTIFICATE-----\n";
    assert!(matches!(expect_err(bad_der), CertError::Unreadable(_)));
    // Raw DER (a PEM body decoded) is not PEM: the screen says Unsupported.
    assert!(matches!(
        expect_err(&[0x30, 0x82, 0x01, 0x00, 0x30]),
        CertError::Unreadable(_)
    ));
}

#[test]
fn a_private_key_in_tls_crt_is_refused_and_its_text_is_not_echoed() {
    let marker = "SENTINEL-NOT-A-REAL-KEY";
    let body = {
        let mut s = String::from("-----BEGIN PRIVATE KEY-----\n");
        // base64 of the marker bytes, so the block is well framed.
        s.push_str("U0VOVElORUwtTk9ULUEtUkVBTC1LRVk=\n-----END PRIVATE KEY-----\n");
        s
    };
    let err = expect_err(body.as_bytes());
    assert!(matches!(err, CertError::Unreadable(_)));
    let text = err.to_string();
    assert!(
        !text.contains(marker) && !text.contains("U0VOVElORUwt"),
        "{text}"
    );
}

#[test]
fn more_than_a_secret_can_hold_is_refused() {
    assert_eq!(
        expect_err(&vec![b'a'; 1024 * 1024 + 1]),
        CertError::TooLarge
    );
}

fn secrets() -> TlsSecrets {
    let s = |name: &str, crt: Option<Vec<u8>>| TlsSecretCrt {
        namespace: "shop".to_owned(),
        name: name.to_owned(),
        crt,
    };
    TlsSecrets {
        secrets: vec![
            s("checkout-api-tls", Some(pem("checkout-leaf.pem"))),
            s("zz-broken-tls", Some(b"not pem".to_vec())),
            s("wild-tls", Some(pem("wild-chain.pem"))),
            s("pay-tls", Some(pem("pay-chain.pem"))),
            s("aa-empty-tls", None),
            s("old-tls", Some(pem("old-chain.pem"))),
            s("shop-tls", Some(pem("shop-chain.pem"))),
        ],
    }
}

fn nobody() -> IngressUses {
    IngressUses::Known(std::collections::BTreeMap::new())
}

fn names(report: &CertificateReport) -> Vec<&str> {
    report.rows.iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn rows_run_soonest_expiry_first_then_the_unreadable_by_name() {
    // notAfter: old 2027-01-12, pay 2027-01-22, shop 2027-02-16, wild 2027-03-01,
    // checkout 2027-04-09 (each from openssl). Unsupported rows follow, by name.
    let r = certificate_report(&secrets(), &nobody(), now(), window());
    assert_eq!(
        names(&r),
        [
            "old-tls",
            "pay-tls",
            "shop-tls",
            "wild-tls",
            "checkout-api-tls",
            "aa-empty-tls",
            "zz-broken-tls"
        ]
    );
    assert_eq!(
        (r.expired, r.expiring, r.unsupported, r.window_days),
        (1, 1, 2, 30)
    );
}

#[test]
fn the_summary_states_the_counts() {
    // 7 secrets: 1 expired (old), 1 inside the window (pay), 2 not read.
    let r = certificate_report(&secrets(), &nobody(), now(), window());
    assert_eq!(
        r.summary(),
        "7 TLS Secrets. 1 expired. 1 expires within 30 days. 2 not read."
    );
    let one = TlsSecrets {
        secrets: vec![secrets().secrets.remove(0)],
    };
    let r = certificate_report(&one, &nobody(), now(), window());
    assert_eq!(r.summary(), "1 TLS Secret. 0 expire within 30 days.");
}

fn expiry_of(r: &CertificateReport, name: &str) -> Expiry {
    match &r.row("shop", name).unwrap().status {
        CertStatus::Read { expiry, .. } => *expiry,
        CertStatus::Unsupported(why) => panic!("{name}: {why}"),
    }
}

#[test]
fn days_are_whole_days_worked_from_the_clock() {
    // now = 2027-01-15 08:00. pay: to 2027-01-22 00:00 is 6 days 16 h, so 6 whole days left.
    // shop: to 2027-02-16 00:00 is 31 d 16 h (16 h to Jan 16, +31 d to Feb 16). wild: to
    // 2027-03-01 is 16 h + 31 + 13 = 44 d 16 h. checkout: to 2027-04-09 is 16 h + 31 + 28 + 24 =
    // 83 d 16 h. old: 2027-01-12 00:00 to 2027-01-15 08:00 is 3 d 8 h ago.
    let r = certificate_report(&secrets(), &nobody(), now(), window());
    assert_eq!(expiry_of(&r, "pay-tls"), Expiry::Soon { days_left: 6 });
    assert_eq!(expiry_of(&r, "shop-tls"), Expiry::Later { days_left: 31 });
    assert_eq!(expiry_of(&r, "wild-tls"), Expiry::Later { days_left: 44 });
    assert_eq!(
        expiry_of(&r, "checkout-api-tls"),
        Expiry::Later { days_left: 83 }
    );
    assert_eq!(expiry_of(&r, "old-tls"), Expiry::Expired { days_ago: 3 });
    assert_eq!(expiry_of(&r, "pay-tls").label(), "in 6 days");
    assert_eq!(expiry_of(&r, "old-tls").label(), "expired 3 days ago");
}

#[test]
fn exactly_the_window_is_inside_and_one_second_more_is_outside() {
    // shop-tls notAfter = 2027-02-16T00:00:00Z. The SRE detector skips only `left > window`.
    let report_at = |clock: &str| certificate_report(&secrets(), &nobody(), ts(clock), window());
    let at = report_at("2027-01-17T00:00:00Z");
    assert_eq!(expiry_of(&at, "shop-tls"), Expiry::Soon { days_left: 30 });
    let after = report_at("2027-01-16T23:59:59Z");
    assert_eq!(
        expiry_of(&after, "shop-tls"),
        Expiry::Later { days_left: 30 }
    );
    let inside = report_at("2027-01-17T00:00:01Z");
    assert_eq!(
        expiry_of(&inside, "shop-tls"),
        Expiry::Soon { days_left: 29 }
    );
}

#[test]
fn the_last_second_is_valid_and_the_next_is_expired() {
    // RFC 5280 4.1.2.5: the validity period runs from notBefore to notAfter inclusive.
    let end = |clock: &str| certificate_report(&secrets(), &nobody(), ts(clock), window());
    assert_eq!(
        expiry_of(&end("2027-01-22T00:00:00Z"), "pay-tls"),
        Expiry::Soon { days_left: 0 }
    );
    assert_eq!(
        expiry_of(&end("2027-01-22T00:00:01Z"), "pay-tls"),
        Expiry::Expired { days_ago: 0 }
    );
    assert_eq!(
        expiry_of(&end("2027-01-22T00:00:01Z"), "pay-tls").label(),
        "expired less than a day ago"
    );
}

#[test]
fn the_tint_follows_the_state() {
    use crate::Tone;
    assert_eq!(Expiry::Expired { days_ago: 0 }.tone(), Tone::Bad);
    assert_eq!(Expiry::Soon { days_left: 30 }.tone(), Tone::Warn);
    assert_eq!(Expiry::NotYetValid.tone(), Tone::Warn);
    assert_eq!(Expiry::Later { days_left: 31 }.tone(), Tone::Ok);
}

#[test]
fn a_certificate_before_its_not_before_is_not_valid_yet() {
    // pay-tls notBefore = 2026-10-17T00:00:00Z.
    let r = certificate_report(&secrets(), &nobody(), ts("2026-10-16T00:00:00Z"), window());
    assert_eq!(expiry_of(&r, "pay-tls"), Expiry::NotYetValid);
}

#[test]
fn unreadable_rows_carry_the_reason_and_no_expiry() {
    let r = certificate_report(&secrets(), &nobody(), now(), window());
    let why = |n: &str| match &r.row("shop", n).unwrap().status {
        CertStatus::Unsupported(w) => w.clone(),
        CertStatus::Read { .. } => panic!("{n} was read"),
    };
    assert_eq!(why("aa-empty-tls"), "the Secret has no tls.crt key");
    assert!(why("zz-broken-tls").starts_with("tls.crt is not a readable PEM certificate ("));
}

#[test]
fn ingresses_are_joined_by_secret_and_unknown_is_never_none() {
    let mut map = std::collections::BTreeMap::new();
    let ing = |n: &str| IngressUse {
        namespace: "shop".to_owned(),
        name: n.to_owned(),
    };
    map.insert(
        ("shop".to_owned(), "pay-tls".to_owned()),
        vec![ing("pay"), ing("pay-admin")],
    );
    let r = certificate_report(&secrets(), &IngressUses::Known(map), now(), window());
    assert_eq!(
        r.row("shop", "pay-tls").unwrap().used_by,
        UsedBy::Ingresses(vec![ing("pay"), ing("pay-admin")])
    );
    assert_eq!(
        r.row("shop", "shop-tls").unwrap().used_by,
        UsedBy::Ingresses(vec![])
    );
    let denied = IngressUses::Unknown {
        reason: "Ingresses cannot be listed (403)".to_owned(),
    };
    let r = certificate_report(&secrets(), &denied, now(), window());
    assert_eq!(
        r.row("shop", "pay-tls").unwrap().used_by,
        UsedBy::Unknown("Ingresses cannot be listed (403)".to_owned())
    );
}

#[test]
fn a_secret_read_has_no_field_for_tls_key() {
    // Destructuring without `..` stops compiling the day a field is added, so a key cannot be
    // carried here without this test being looked at (rule D7).
    let s = TlsSecretCrt {
        namespace: "shop".into(),
        name: "pay-tls".into(),
        crt: Some(vec![1, 2, 3]),
    };
    let TlsSecretCrt {
        namespace: _,
        name: _,
        crt: _,
    } = s.clone();
    // Debug shows a length, not bytes.
    let text = format!("{s:?}");
    assert!(
        text.contains("crt_bytes: Some(3)") && !text.contains("[1, 2, 3]"),
        "{text}"
    );
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        drop(parse_pem(&bytes));
    }

    #[test]
    fn a_damaged_certificate_never_panics(at in 0usize..4000, byte in any::<u8>()) {
        let mut good = pem("pay-chain.pem");
        let len = good.len();
        good[at % len] = byte;
        drop(parse_pem(&good));
    }
}
