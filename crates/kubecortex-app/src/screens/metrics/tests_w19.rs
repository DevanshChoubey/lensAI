//! Wave 19, U13: the sample line is said once under History, and a chart from another source
//! keeps its own line.
//!
//! provenance: derived from `design/mock/NOTES.md` row U13 and the mock's `w19Charts`: the most
//! common line among charts, when at least two share it, moves out of the charts; a chart with a
//! different line keeps it.

use super::words::share_source_lines;

#[expect(
    clippy::unnecessary_wraps,
    reason = "reads as the chart line it stands for"
)]
fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn the_line_most_charts_share_is_said_once_and_a_chart_from_another_source_keeps_its_own() {
    let cadvisor = "from Prometheus (cAdvisor), sampled 08:00 \u{b7} step 15 s, 241 points";
    let ksm = "from Prometheus (kube-state-metrics), sampled 08:00 \u{b7} step 15 s, 241 points";
    // The pod tab's five charts: CPU, memory, restarts, network, filesystem I/O.
    let lines = [
        some(cadvisor),
        some(cadvisor),
        some(ksm),
        some(cadvisor),
        some(cadvisor),
    ];
    let (shared, own) = share_source_lines(&lines);
    assert_eq!(shared.as_deref(), Some(cadvisor));
    assert_eq!(own, ["", "", ksm, "", ""]);
}

#[test]
fn nothing_is_shared_when_no_two_charts_agree_or_there_is_one_chart() {
    let (shared, own) = share_source_lines(&[some("a"), some("b")]);
    assert_eq!(shared, None);
    assert_eq!(own, ["a", "b"]);
    let (shared, own) = share_source_lines(&[some("a")]);
    assert_eq!(shared, None);
    assert_eq!(own, ["a"]);
    let (shared, own) = share_source_lines(&[]);
    assert_eq!(shared, None);
    assert_eq!(own, Vec::<String>::new());
}

#[test]
fn a_chart_with_no_model_has_no_line_and_does_not_count_and_ties_go_to_the_first() {
    let (shared, own) = share_source_lines(&[None, some("a"), some("b"), some("b"), some("a")]);
    // "a" and "b" appear twice each: the first of equals wins.
    assert_eq!(shared.as_deref(), Some("a"));
    assert_eq!(own, ["", "", "b", "b", ""]);
}
