use super::*;

const LIST: &str = r#"{"apiVersion":"aquasecurity.github.io/v1alpha1","kind":"VulnerabilityReportList","items":[
 {"metadata":{"name":"replicaset-cart-worker-6d8f-cart-worker","namespace":"checkout"},
  "report":{"artifact":{"repository":"cart-worker","tag":"2.3.1","digest":"sha256:aa"},
   "registry":{"server":"registry.example.com"},
   "scanner":{"name":"Trivy","vendor":"Aqua Security","version":"0.58.0"},
   "summary":{"criticalCount":1,"highCount":4,"mediumCount":11,"lowCount":2,"noneCount":0,"unknownCount":3},
   "updateTimestamp":"2026-12-12T08:00:00Z",
   "vulnerabilities":[{"vulnerabilityID":"CVE-2099-10137","severity":"CRITICAL","resource":"zlib","installedVersion":"1.2.13-r0","fixedVersion":"1.2.14-r0"},
                      {"vulnerabilityID":"CVE-2099-10548","severity":"HIGH","resource":"curl","installedVersion":"8.4.0-r0","fixedVersion":""},
                      {"vulnerabilityID":"CVE-2099-10959","severity":"LOW","resource":"musl","installedVersion":"1.2.4-r1","fixedVersion":"1.2.5-r1"}]}},
 {"metadata":{"name":"broken","namespace":"checkout"},"report":{"artifact":{"repository":"x"}}}
]}"#;

#[test]
fn summaries_read_the_crd_fields_and_name_a_report_they_cannot_read() {
    // derived: the CRD fields listed in this module's header (aquasecurity/trivy-operator
    // vulnerabilityreports CRD, read 2026-12-12): summary counts are integers, scanner has name
    // and version, updateTimestamp is a date-time. The second item has no `summary`, which is
    // required by our types: it is reported, not dropped and not counted as clean.
    let (reports, unreadable) = parse_summaries(LIST).expect("a list");
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert_eq!(r.key.namespace, "checkout");
    assert_eq!(
        r.image.full(),
        "registry.example.com/cart-worker:2.3.1@sha256:aa"
    );
    assert_eq!(
        (
            r.counts.critical,
            r.counts.high,
            r.counts.medium,
            r.counts.low,
            r.counts.unknown
        ),
        (1, 4, 11, 2, 3)
    );
    assert_eq!(r.scanner.as_deref(), Some("Trivy 0.58.0"));
    assert!(r.scanned.is_some());
    assert_eq!(unreadable.len(), 1);
    assert!(
        unreadable[0].contains("checkout/broken") || unreadable[0].contains("report"),
        "{unreadable:?}"
    );
}

#[test]
fn a_body_that_is_not_a_list_is_an_error_not_an_empty_list() {
    // derived: rule A1: an answer the types do not describe is a typed error.
    assert!(matches!(parse_summaries("[1,2]"), Err(WireError::Shape(_))));
    assert!(matches!(
        parse_summaries("not json"),
        Err(WireError::Shape(_))
    ));
    let (none, bad) = parse_summaries(r#"{"items":[]}"#).expect("empty list");
    assert!(none.is_empty() && bad.is_empty());
}

#[test]
fn a_full_report_lists_critical_then_high_with_the_fix_or_none() {
    // derived: the plan: "the pane lists CVEs with the installed and fixed versions"; the mock
    // lists Critical and High only, Critical first, "No fix available" when fixedVersion is
    // empty. The LOW finding is counted in the summary, not listed.
    let item = {
        let v: serde_json::Value = serde_json::from_str(LIST).expect("json");
        v["items"][0].to_string()
    };
    let d = parse_report(&item).expect("a report");
    let ids: Vec<&str> = d.findings.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["CVE-2099-10137", "CVE-2099-10548"]);
    assert_eq!(d.findings[0].severity, VulnSeverity::Critical);
    assert_eq!(d.findings[0].fixed.as_deref(), Some("1.2.14-r0"));
    assert_eq!(d.findings[1].fixed, None);
    assert_eq!(d.findings[1].package, "curl");
    assert_eq!(d.findings[1].installed, "8.4.0-r0");
}

#[test]
fn a_severity_the_crd_does_not_list_makes_the_report_unreadable() {
    // derived: the CRD's severity enum is CRITICAL, HIGH, MEDIUM, LOW, UNKNOWN; anything else
    // is not guessed into one of them.
    let body = r#"{"metadata":{"name":"r","namespace":"n"},"report":{"artifact":{"repository":"a","tag":"1"},
      "summary":{"criticalCount":0,"highCount":0,"mediumCount":0,"lowCount":0},
      "vulnerabilities":[{"vulnerabilityID":"CVE-2099-1","severity":"SEVERE"}]}}"#;
    assert_eq!(
        parse_report(body),
        Err(WireError::VulnSeverity("SEVERE".to_owned()))
    );
}
