//! Secret tests: sizes from base64 text, and the rule that a value never reaches a row, a
//! detail, an error or a `Debug` (D7). Fixtures are hand-written and fictional.

use super::meta::{SecretMeta, base64_decoded_len, convert, secret_row};
use super::reveal::version_matches;
use kubecortex_kube::k8s_openapi::serde_json;

/// The plaintext the sentinel tests look for. Its base64 is `SENTINEL_B64`.
const SENTINEL: &str = "SENTINEL-hunter2-xyzzy";
const SENTINEL_B64: &str = "U0VOVElORUwtaHVudGVyMi14eXp6eQ==";

fn secret_json(data: &str) -> String {
    format!(
        r#"{{"apiVersion":"v1","kind":"Secret","type":"Opaque",
        "metadata":{{"name":"db","namespace":"shop","resourceVersion":"41",
        "creationTimestamp":"2026-11-01T10:00:00Z"}},"data":{{{data}}}}}"#
    )
}

#[test]
fn the_decoded_size_follows_rfc_4648_section_10() {
    // provenance: derived from RFC 4648 section 10 (test vectors) and section 4: n groups of
    // four characters give 3n bytes, minus one per trailing "=".
    let vectors = [
        ("", 0),
        ("Zg==", 1),
        ("Zm8=", 2),
        ("Zm9v", 3),
        ("Zm9vYg==", 4),
        ("Zm9vYmE=", 5),
        ("Zm9vYmFy", 6),
    ];
    for (text, bytes) in vectors {
        assert_eq!(base64_decoded_len(text), Some(bytes), "{text:?}");
    }
}

#[test]
fn text_that_is_not_padded_base64_has_no_size() {
    // provenance: derived from RFC 4648 section 4: the length is a multiple of 4, "=" only at
    // the end (at most two), and every other character is in the alphabet.
    for bad in ["Zg=", "Zm9", "Z===", "Zg=a", "Zm 9", "Zm9v!", "Zg\n=="] {
        assert_eq!(base64_decoded_len(bad), None, "{bad:?}");
    }
}

#[test]
fn a_secret_row_has_key_names_and_sizes_sorted_by_name() {
    // provenance: derived: "Zm9v" is 3 bytes, the sentinel is 22 (see the constants).
    let body = secret_json(&format!(r#""b":"Zm9v","a":"{SENTINEL_B64}","c":"""#));
    let secret: SecretMeta = serde_json::from_str(&body).expect("fixture parses");
    let row = secret_row(&secret).expect("row");
    let keys: Vec<(&str, u64)> = row
        .keys
        .iter()
        .map(|k| (k.name.as_str(), k.bytes))
        .collect();
    assert_eq!(keys, [("a", 22), ("b", 3), ("c", 0)]);
    assert_eq!(row.type_, "Opaque");
    assert_eq!(row.namespace, "shop");
}

#[test]
fn an_absent_type_is_opaque() {
    // provenance: Secret v1 reference: `type` "Defaults to Opaque".
    let body = r#"{"metadata":{"name":"x","namespace":"n"}}"#;
    let secret: SecretMeta = serde_json::from_str(body).expect("parses");
    assert_eq!(secret_row(&secret).expect("row").type_, "Opaque");
}

#[test]
fn a_value_that_is_not_base64_fails_the_row_without_quoting_it() {
    let leak = "SENTINEL not base64 !!";
    let body = secret_json(&format!(r#""k":"{leak}""#));
    let secret: SecretMeta = serde_json::from_str(&body).expect("parses");
    let (_, row) = convert(&secret);
    let Err(error) = row else {
        panic!("a non-base64 value must fail the row, not become a size");
    };
    let text = format!("{error} {error:?}");
    assert!(text.contains("\"k\""), "names the key: {text}");
    assert!(!text.contains("SENTINEL"), "never quotes the value: {text}");
}

#[test]
fn a_value_never_appears_in_a_row_or_a_debug() {
    // provenance: rule D7. The sentinel is the plaintext of a value and its base64 is what the
    // API sends; neither may appear in anything printable.
    let body = secret_json(&format!(r#""token":"{SENTINEL_B64}""#));
    let secret: SecretMeta = serde_json::from_str(&body).expect("parses");
    let row = secret_row(&secret).expect("row");
    let printed = [
        format!("{secret:?}"),
        format!("{secret:#?}"),
        format!("{row:?}"),
        format!("{row:#?}"),
        format!("{:?}", convert(&secret).1),
    ];
    for text in printed {
        assert!(!text.contains(SENTINEL), "plaintext leaked: {text}");
        assert!(!text.contains(SENTINEL_B64), "base64 leaked: {text}");
        assert!(
            !text.contains("U0VOVElORUw"),
            "base64 prefix leaked: {text}"
        );
    }
}

#[test]
fn a_malformed_secret_body_does_not_quote_its_values() {
    // The metadata is invalid (a number for the name), so deserialising fails after the
    // values were read: the error text must still not contain them.
    let body = format!(r#"{{"metadata":{{"name":5}},"data":{{"token":"{SENTINEL_B64}"}}}}"#);
    let Err(error) = serde_json::from_str::<SecretMeta>(&body) else {
        panic!("a numeric name must not parse");
    };
    let text = format!("{error} {error:?}");
    assert!(!text.contains(SENTINEL_B64), "{text}");
    assert!(!text.contains("U0VOVElORUw"), "{text}");
}

#[test]
fn a_reveal_needs_the_planned_resource_version() {
    // provenance: derived from rule A4/A5: only an identical, present version proves the
    // object is the one the user confirmed.
    assert!(version_matches("41", Some("41")));
    assert!(!version_matches("41", Some("42")));
    assert!(!version_matches("41", None));
    assert!(!version_matches("", None));
}
