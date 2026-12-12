use super::*;
use std::time::Duration;

fn at(text: &str) -> SystemTime {
    SystemTime::try_from(text.parse::<jiff::Timestamp>().expect("a timestamp")).expect("a time")
}

fn summary(name: &str, image: &str, critical: u64, scanned: Option<&str>) -> ReportSummary {
    ReportSummary {
        key: ReportKey {
            namespace: "checkout".to_owned(),
            name: name.to_owned(),
        },
        image: ImageRef::parse(image).expect("an image"),
        counts: VulnCounts {
            critical,
            high: 1,
            ..VulnCounts::default()
        },
        scanned: scanned.map(at),
        scanner: Some("Trivy 0.58.0".to_owned()),
    }
}

fn running(kind: &str, name: &str, image: &str, digest: Option<&str>) -> RunningContainer {
    RunningContainer {
        workload: WorkloadName {
            kind: kind.to_owned(),
            namespace: "checkout".to_owned(),
            name: name.to_owned(),
        },
        image: image.to_owned(),
        digest: digest.map(str::to_owned),
    }
}

#[test]
fn image_references_split_by_the_distribution_grammar() {
    // derived: the container image reference grammar (distribution/reference): the first path
    // part is a registry only when it has a '.' or ':' or is "localhost"; Docker Hub is docker.io
    // and a one-part name lives under library/; no tag and no digest means "latest".
    let r = ImageRef::parse("registry.example.com/checkout-api:4.12.0").expect("parses");
    assert_eq!(r.registry, "registry.example.com");
    assert_eq!(r.repository, "checkout-api");
    assert_eq!(r.tag.as_deref(), Some("4.12.0"));
    let hub = ImageRef::parse("nginx").expect("parses");
    assert_eq!(hub.full(), "docker.io/library/nginx:latest");
    let port = ImageRef::parse("localhost:5000/team/app:1").expect("parses");
    assert_eq!(
        (port.registry.as_str(), port.repository.as_str()),
        ("localhost:5000", "team/app")
    );
    let digest = ImageRef::parse("registry.example.com/a@sha256:abc").expect("parses");
    assert_eq!(digest.tag, None);
    assert_eq!(digest.digest.as_deref(), Some("sha256:abc"));
    assert_eq!(ImageRef::parse("has space"), None);
    assert_eq!(ImageRef::parse(""), None);
}

#[test]
fn only_running_images_are_rows_and_an_image_without_a_report_is_not_zero() {
    // derived: plan area 3 and mock `w40v=noreport`: rows are the images of running containers;
    // metrics-relay has no report, so its counts are absent (not 0) and it is counted as
    // "no report". The report for an image nothing runs (old-job:1) is not a row.
    let reports = [
        summary(
            "a",
            "registry.example.com/cart-worker:2.3.1",
            1,
            Some("2026-12-12T08:00:00Z"),
        ),
        summary(
            "b",
            "registry.example.com/old-job:1",
            9,
            Some("2026-12-12T08:00:00Z"),
        ),
    ];
    let containers = [
        running(
            "Deployment",
            "cart-worker",
            "registry.example.com/cart-worker:2.3.1",
            None,
        ),
        running(
            "Deployment",
            "metrics-relay",
            "registry.example.com/metrics-relay:0.8.4",
            None,
        ),
    ];
    let o = vulnerability_overview(&reports, &containers, &[], at("2026-12-12T12:00:00Z"));
    assert_eq!(o.rows.len(), 2);
    assert_eq!(o.no_report, 1);
    assert_eq!(o.with_report, 1);
    let relay = o
        .rows
        .iter()
        .find(|r| r.short == "metrics-relay:0.8.4")
        .expect("row");
    assert_eq!(relay.counts, None);
    assert_eq!(relay.age, None);
    assert!(!relay.stale);
    assert_eq!(o.critical, 1, "old-job's 9 are not counted");
}

#[test]
fn a_report_older_than_24_hours_is_stale_and_exactly_24_is_not() {
    // derived: plan Decisions: stale threshold fixed 24 h. 12 Dec 12:00 minus 11 Dec 12:00 is
    // exactly 86400 s (not stale); minus 10 Dec 10:00 is 50 h = 180000 s (stale).
    let now = at("2026-12-12T12:00:00Z");
    let reports = [
        summary("a", "r.example.com/a:1", 0, Some("2026-12-11T12:00:00Z")),
        summary("b", "r.example.com/b:1", 0, Some("2026-12-10T10:00:00Z")),
    ];
    let containers = [
        running("Deployment", "a", "r.example.com/a:1", None),
        running("Deployment", "b", "r.example.com/b:1", None),
    ];
    let o = vulnerability_overview(&reports, &containers, &[], now);
    let a = &o.rows[0];
    let b = &o.rows[1];
    assert_eq!(a.age, Some(Duration::from_hours(24)));
    assert!(!a.stale);
    assert_eq!(b.age, Some(Duration::from_hours(50)));
    assert!(b.stale);
    assert_eq!(o.stale, 1);
}

#[test]
fn the_newest_report_wins_and_a_moved_tag_does_not_borrow_an_old_digest() {
    // derived: two reports for one tag are two scans; the newer describes the current database.
    // A report that names a digest only covers a container the runtime resolved to that digest.
    let mut old = summary("old", "r.example.com/a:1", 5, Some("2026-12-01T00:00:00Z"));
    old.image.digest = Some("sha256:old".to_owned());
    let new = summary("new", "r.example.com/a:1", 2, Some("2026-12-11T00:00:00Z"));
    let now = at("2026-12-12T00:00:00Z");
    let same = [running("Deployment", "a", "r.example.com/a:1", None)];
    let o = vulnerability_overview(&[old.clone(), new], &same, &[], now);
    assert_eq!(o.rows[0].counts.map(|c| c.critical), Some(2));
    let moved = [running(
        "Deployment",
        "a",
        "r.example.com/a:1",
        Some("sha256:new"),
    )];
    let o = vulnerability_overview(&[old], &moved, &[], now);
    assert_eq!(
        o.rows[0].counts, None,
        "the old digest's report is not this image's"
    );
}

#[test]
fn a_report_without_a_scan_time_has_an_unknown_age_not_zero() {
    // derived: rule A1: unknown is not a value; an absent report.updateTimestamp gives no age
    // and so is not called stale or fresh.
    let reports = [summary("a", "r.example.com/a:1", 0, None)];
    let containers = [running("Deployment", "a", "r.example.com/a:1", None)];
    let o = vulnerability_overview(&reports, &containers, &[], at("2026-12-12T00:00:00Z"));
    assert_eq!(o.rows[0].age, None);
    assert!(!o.rows[0].stale);
}

#[test]
fn ages_are_worded_in_minutes_hours_and_days() {
    // derived: the mock's w40Age: under 60 min "N min"; under 48 h whole hours rounded; else days
    // floored. 190 min = 3 h 10 min -> "3 h"; 22 h; 49 h 30 min = 2 d 1 h 30 min -> "2 d"; 45 min.
    let m = |n: u64| Duration::from_secs(n * 60);
    assert_eq!(age_words(m(45)), "45 min");
    assert_eq!(age_words(m(190)), "3 h");
    assert_eq!(age_words(m(22 * 60)), "22 h");
    assert_eq!(age_words(m(49 * 60 + 30)), "2 d");
    assert_eq!(age_words(m(3 * 1440)), "3 d");
}
