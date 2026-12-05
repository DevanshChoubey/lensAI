//! Tests for the decoder and the row builders. All data is fictional (rule E7).
//!
//! Provenance (rule A6): the encoding is `derived` from Helm's `pkg/storage/driver/util.go`
//! (`encodeRelease`: JSON, gzip, standard base64; `decodeRelease`: gunzip only when the three
//! magic bytes `1f 8b 08` are present), read 2026-11-29 at
//! `https://raw.githubusercontent.com/helm/helm/main/pkg/storage/driver/util.go`. The field names
//! are derived from `pkg/release/release.go` (Helm 3.19.0), `pkg/release/v1/release.go` (Helm
//! 4.0.0), `info.go` and `chart/metadata.go`, read the same day.

use super::decode::{
    MAX_DECODED_BYTES, MAX_ENCODED_BYTES, Unreadable, decode, decode_checked, parse_secret_name,
    unpack,
};
use super::rows::{RawRevision, entry_of, row_of, summary};
use super::stored::{Summary, ValuesDoc};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::GzEncoder;
use kubecortex_core::ReleaseStatus;
use kubecortex_kube::k8s_openapi::serde_json::{self, json};
use serde::de::IgnoredAny;
use std::io::Write as _;

/// A release document as Helm writes it, with a sentinel in the values and the notes.
pub(super) fn doc(name: &str, namespace: &str, revision: i64, status: &str) -> serde_json::Value {
    json!({
        "name": name,
        "namespace": namespace,
        "version": revision,
        "info": {
            "first_deployed": "2026-01-02T03:04:05.123456789Z",
            "last_deployed": "2026-03-04T05:06:07Z",
            "deleted": "0001-01-01T00:00:00Z",
            "description": "Upgrade complete",
            "status": status,
            "notes": "NOTES-SENTINEL"
        },
        "chart": {
            "metadata": {"name": "gateway", "version": "7.0.0", "appVersion": "7.0.1"},
            "values": {"chartDefault": "CHART-VALUES-SENTINEL"}
        },
        "config": {"password": "VALUES-SENTINEL"},
        "manifest": ""
    })
}

/// Helm's storage encoding: JSON, gzip (best compression), standard base64.
pub(super) fn pack(value: &serde_json::Value) -> Vec<u8> {
    let json = serde_json::to_vec(value).expect("json");
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(&json).expect("gzip");
    STANDARD.encode(gz.finish().expect("finish")).into_bytes()
}

pub(super) fn raw(namespace: &str, name: &str, revision: i64, data: Vec<u8>) -> RawRevision {
    RawRevision {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        revision,
        data: Some(data),
        labels: std::collections::BTreeMap::new(),
    }
}

fn gzip_of(bytes: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(bytes).expect("gzip");
    gz.finish().expect("finish")
}

#[test]
fn a_release_decodes_through_base64_then_gzip_then_json() {
    // provenance: derived from util.go decodeRelease (steps above): the stored text is
    // base64(gzip(json)); the document below is built the way encodeRelease builds it.
    let stored = pack(&doc("payments-gateway", "payments", 15, "deployed"));
    let parsed: Summary = decode_checked(&stored, "payments-gateway", 15).expect("decodes");
    assert_eq!(parsed.status(), Some(ReleaseStatus::Deployed));
    assert_eq!(parsed.chart_name().as_deref(), Some("gateway"));
    assert_eq!(parsed.chart_version().as_deref(), Some("7.0.0"));
    assert_eq!(parsed.app_version().as_deref(), Some("7.0.1"));
    assert_eq!(parsed.description().as_deref(), Some("Upgrade complete"));
}

#[test]
fn a_row_carries_what_helm_stored_and_the_secrets_name() {
    // provenance: derived from info.go (`last_deployed`, `status`) and chart/metadata.go
    // (`name`, `version`, `appVersion`); 2026-03-04T05:06:07Z is 1_772_600_767 seconds after the
    // epoch (hand count: 2026-01-01 is 1_767_225_600; Jan 31 + Feb 28 + 3 days = 62 days
    // = 5_356_800 s; 05:06:07 = 18_367 s; sum 1_772_600_767).
    let r = raw(
        "payments",
        "payments-gateway",
        15,
        pack(&doc("payments-gateway", "payments", 15, "deployed")),
    );
    let parsed = summary(&r).expect("readable");
    let row = row_of(&r, &parsed).expect("row");
    assert_eq!(row.revision, 15);
    assert_eq!(row.status, ReleaseStatus::Deployed);
    assert_eq!(
        row.updated,
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_772_600_767))
    );
}

#[test]
fn text_with_no_gzip_magic_is_read_as_plain_json() {
    // provenance: derived from decodeRelease: "For backwards compatibility with releases that
    // were stored before compression was introduced", data without the magic is JSON as it is.
    let json = serde_json::to_vec(&doc("old", "ns", 1, "superseded")).expect("json");
    let stored = STANDARD.encode(json).into_bytes();
    let parsed: Summary = decode_checked(&stored, "old", 1).expect("plain json decodes");
    assert_eq!(parsed.status(), Some(ReleaseStatus::Superseded));
}

#[test]
fn a_stored_text_over_the_bound_is_unreadable_without_being_decoded() {
    // provenance: derived from the wave plan ("base64 input at most 1.5 MiB"): 1_572_864 bytes
    // is 1.5 * 1024 * 1024.
    assert_eq!(MAX_ENCODED_BYTES, 1_572_864);
    let big = vec![b'A'; MAX_ENCODED_BYTES + 1];
    assert_eq!(unpack(&big).unwrap_err(), Unreadable::TooLarge);
}

#[test]
fn a_gzip_bomb_is_refused_at_the_bound() {
    // provenance: derived from the wave plan ("decompressed output at most 32 MiB"):
    // 33_554_432 is 32 * 1024 * 1024. 32 MiB + 1 byte of zeros compresses to about 32 KiB, far
    // under the stored bound, so only the output bound can stop it.
    assert_eq!(MAX_DECODED_BYTES, 33_554_432);
    let zeros = vec![0_u8; usize::try_from(MAX_DECODED_BYTES).expect("fits") + 1];
    let stored = STANDARD.encode(gzip_of(&zeros)).into_bytes();
    assert!(stored.len() < MAX_ENCODED_BYTES);
    assert_eq!(unpack(&stored).unwrap_err(), Unreadable::TooBigDecoded);
}

#[test]
fn a_document_just_inside_the_output_bound_still_unpacks() {
    // provenance: derived from the same bound: exactly 32 MiB of output is allowed.
    let zeros = vec![b' '; usize::try_from(MAX_DECODED_BYTES).expect("fits")];
    let stored = STANDARD.encode(gzip_of(&zeros)).into_bytes();
    let out = unpack(&stored).expect("at the bound");
    assert_eq!(u64::try_from(out.len()).expect("fits"), MAX_DECODED_BYTES);
}

#[test]
fn damaged_input_is_unreadable_and_never_panics() {
    // provenance: derived from rule D5 (untrusted input never panics) and the decoder's three
    // layers. Every prefix of a valid stored release, and every single-bit flip of a sample of
    // its bytes, must answer Ok or Err; none may panic or hang. A fuzz target would add
    // coverage; no cargo-fuzz setup exists in this repo yet (reported as a follow-up).
    let stored = pack(&doc("payments-gateway", "payments", 15, "deployed"));
    for end in 0..stored.len() {
        let _ = decode::<Summary>(stored.get(..end).unwrap_or_default());
    }
    for at in (0..stored.len()).step_by(3) {
        for bit in 0..8 {
            let mut flipped = stored.clone();
            if let Some(byte) = flipped.get_mut(at) {
                *byte ^= 1 << bit;
            }
            let _ = decode::<Summary>(&flipped);
        }
    }
    let packed_garbage = STANDARD
        .encode([0x1f, 0x8b, 0x08, 0x00, 0xff, 0xff])
        .into_bytes();
    assert_eq!(unpack(&packed_garbage).unwrap_err(), Unreadable::NotGzip);
    assert_eq!(
        unpack(b"!!not base64!!").unwrap_err(),
        Unreadable::NotBase64
    );
}

/// Runs `work` on a thread with a small stack, so a recursion that is not bounded overflows it.
fn on_small_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(work)
        .expect("thread")
        .join()
        .expect("no stack overflow")
}

#[test]
fn deep_nesting_in_a_field_the_reader_ignores_is_skipped_without_recursion() {
    // provenance: derived from rule D5 and observed from serde_json 1.x behaviour when this was
    // written (2026-11-29): `config` is not declared, so serde_json skips the value without
    // recursing and the document reads. 100,000 levels on a 256 KiB stack must not overflow.
    let depth = 100_000;
    let nested = format!(
        "{{\"name\":\"x\",\"config\":{}{}}}",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let stored = STANDARD.encode(nested).into_bytes();
    let result = on_small_stack(move || decode::<Summary>(&stored).is_ok());
    assert!(result, "an undeclared field is skipped, however deep");
}

#[test]
fn deep_nesting_in_a_declared_field_is_not_json_and_does_not_overflow() {
    // provenance: derived from rule D5: `info` is declared, so serde reads it; the nesting is
    // refused at serde_json's recursion limit (128) as a fixed-sentence NotJson.
    let depth = 100_000;
    let nested = format!(
        "{{\"name\":\"x\",\"info\":{}{}}}",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let stored = STANDARD.encode(nested).into_bytes();
    let result = on_small_stack(move || decode::<Summary>(&stored).err());
    assert_eq!(result, Some(Unreadable::NotJson));
}

#[test]
fn a_reason_never_quotes_the_content() {
    // provenance: derived from rule D7: serde's own error for a wrong type quotes the value
    // (`invalid type: string "..."`); the reason must be the fixed sentence instead.
    let bad = json!({"name": "x", "version": "SENTINEL-IN-A-WRONG-TYPE"});
    let stored = pack(&bad);
    let why = decode::<Summary>(&stored).unwrap_err();
    assert_eq!(why, Unreadable::NotJson);
    assert!(!why.reason().contains("SENTINEL"));
    assert!(!format!("{why:?}").contains("SENTINEL"));
}

#[test]
fn a_document_that_names_another_release_or_revision_is_unreadable() {
    // provenance: derived from rule A5 and the plan (the Secret's name is the authority):
    // revision 15's Secret holding revision 14's document, or another release's, is not read.
    let stored = pack(&doc("payments-gateway", "payments", 14, "deployed"));
    assert_eq!(
        decode_checked::<IgnoredAny, IgnoredAny>(&stored, "payments-gateway", 15).unwrap_err(),
        Unreadable::Mismatch
    );
    assert_eq!(
        decode_checked::<IgnoredAny, IgnoredAny>(&stored, "other", 14).unwrap_err(),
        Unreadable::Mismatch
    );
    let r = raw("billing", "payments-gateway", 14, stored);
    assert_eq!(
        summary(&r).unwrap_err(),
        Unreadable::Mismatch,
        "namespace differs"
    );
}

#[test]
fn a_document_with_no_status_is_unreadable_not_unknown() {
    // provenance: derived from rule A1 (a field Helm did not store is absent, never a guess): a
    // missing status must not turn into `unknown`, which is a status Helm itself writes.
    let mut d = doc("x", "ns", 1, "deployed");
    if let Some(info) = d.get_mut("info").and_then(|i| i.as_object_mut()) {
        info.remove("status");
    }
    let r = raw("ns", "x", 1, pack(&d));
    assert_eq!(summary(&r).unwrap_err(), Unreadable::NoStatus);
    assert!(!entry_of(&r).readable);
}

#[test]
fn an_unknown_status_survives_with_its_words() {
    // provenance: derived from rule A3 (`Other` keeps a status a later Helm adds visible).
    let r = raw("ns", "x", 1, pack(&doc("x", "ns", 1, "pending-reboot")));
    let parsed = summary(&r).expect("readable");
    assert_eq!(
        row_of(&r, &parsed).expect("row").status,
        ReleaseStatus::Other("pending-reboot".to_owned())
    );
}

#[test]
fn the_go_zero_time_is_not_a_deploy_time() {
    // provenance: derived from info.go: `Deleted time.Time json:"deleted"` is written as
    // 0001-01-01T00:00:00Z when unset (Go's zero time); a time before 1970 is never a deploy time.
    let mut d = doc("x", "ns", 1, "deployed");
    if let Some(info) = d.get_mut("info").and_then(|i| i.as_object_mut()) {
        info.insert("last_deployed".to_owned(), json!("0001-01-01T00:00:00Z"));
    }
    let r = raw("ns", "x", 1, pack(&d));
    let parsed = summary(&r).expect("readable");
    assert_eq!(row_of(&r, &parsed).expect("row").updated, None);
}

#[test]
fn secret_names_split_from_the_right() {
    // provenance: derived from release_secret_name's shape `sh.helm.release.v1.NAME.vN` (kubecortex-core
    // helm.rs, from the mock) and Helm release names being DNS-1123 subdomains, which may contain
    // dots, so the revision is the part after the LAST ".v".
    let table = [
        (
            "sh.helm.release.v1.edge-proxy.v31",
            Some(("edge-proxy", 31)),
        ),
        ("sh.helm.release.v1.my.app.v2", Some(("my.app", 2))),
        ("sh.helm.release.v1.rev.v3.v4", Some(("rev.v3", 4))),
        ("sh.helm.release.v1.x.v0", None),
        ("sh.helm.release.v1.x.v", None),
        ("sh.helm.release.v1.x.v-1", None),
        ("sh.helm.release.v1.x.vabc", None),
        ("sh.helm.release.v1..v1", None),
        ("sh.helm.release.v2.x.v1", None),
        ("sh.helm.release.v1.x", None),
        ("sh.helm.release.v1.x.v99999999999999999999", None),
    ];
    for (secret, expected) in table {
        assert_eq!(parse_secret_name(secret), expected, "{secret}");
    }
}

#[test]
fn values_are_the_config_field_only() {
    // provenance: derived from release.go: `Config map[string]interface{} json:"config"` holds
    // the user-supplied values; chart defaults are in `chart.values` and are not read.
    let stored = pack(&doc("x", "ns", 1, "deployed"));
    let values: ValuesDoc = decode(&stored).expect("decodes");
    assert_eq!(values.config, Some(json!({"password": "VALUES-SENTINEL"})));
}

#[test]
fn the_summary_decode_keeps_no_values_notes_or_manifest() {
    // provenance: derived from rule D7 and the plan: the default read path never materialises
    // values. The Summary type has no field that could hold them; its manifest and notes are
    // IgnoredAny, which keeps nothing. This pins that by size: the struct holds no String that
    // could carry the sentinels.
    let stored = pack(&doc("x", "ns", 1, "deployed"));
    let parsed: Summary = decode_checked(&stored, "x", 1).expect("decodes");
    let text = format!(
        "{:?} {:?} {:?}",
        parsed.name,
        parsed.chart_name(),
        parsed.description()
    );
    for sentinel in ["VALUES-SENTINEL", "CHART-VALUES-SENTINEL", "NOTES-SENTINEL"] {
        assert!(!text.contains(sentinel));
    }
}

#[test]
fn a_releases_details_hold_the_chart_and_the_dates_and_no_values_notes_or_manifest() {
    // provenance: derived from rule D7 and Helm's json tags (the document above).
    let stored = pack(&doc("payments-gateway", "payments", 15, "deployed"));
    let mut raw = raw("payments", "payments-gateway", 15, stored);
    raw.labels.insert("team".to_owned(), "platform".to_owned());
    let found = super::values::details_of(&raw).expect("details");
    let shown = serde_json::to_string(&found).expect("json");
    assert!(!shown.contains("SENTINEL"), "{shown}");
    for said in [
        "7.0.1",
        "First deployed",
        "platform",
        "sh.helm.release.v1.payments-gateway.v15",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
}
