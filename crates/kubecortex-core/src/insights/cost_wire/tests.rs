use super::*;
use crate::insights::Cents;

fn amounts(row: &CostRow) -> (CostAmounts, CostUsage) {
    match &row.value {
        CostRowValue::Known { amounts, usage } => (*amounts, *usage),
        CostRowValue::Unsupported { reason } => panic!("unsupported: {reason}"),
    }
}

const BODY: &str = r#"{"code":200,"data":[{
 "checkout":{"name":"checkout","properties":{"namespace":"checkout"},
   "cpuCost":8.2,"ramCost":6.1,"pvCost":0.9,
   "cpuCoreRequestAverage":4.5,"cpuCoreUsageAverage":1.38,
   "ramByteRequestAverage":12884901888,"ramByteUsageAverage":5.5e9},
 "payments":{"name":"payments","properties":{"namespace":"payments"},
   "cpuCost":7.1,"ramCost":5.4,
   "cpuCoreRequestAverage":3.2,"cpuCoreUsageAverage":1.64,
   "ramByteRequestAverage":9663676416,"ramByteUsageAverage":6313000000},
 "__idle__":{"name":"__idle__","cpuCost":99.0,"ramCost":99.0}
}]}"#;

#[test]
fn allocations_become_integer_cents_millicores_and_bytes() {
    // derived: cents = dollars x 100: 8.2 -> 820, 6.1 -> 610, 0.9 -> 90, 7.1 -> 710, 5.4 -> 540.
    // cores x 1000: 4.5 -> 4500, 1.38 -> 1380, 3.2 -> 3200, 1.64 -> 1640. Bytes: 5.5e9 =
    // 5500000000. pvCost absent is no storage cost (pending). __idle__ is skipped. Sorted by
    // total: checkout 1520 > payments 1250.
    let rows = parse_allocations(BODY.as_bytes(), CostGroup::Namespace).expect("parses");
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["checkout", "payments"]
    );
    let (a, u) = amounts(&rows[0]);
    assert_eq!(
        (a.cpu.get(), a.memory.get(), a.storage.get()),
        (820, 610, 90)
    );
    assert_eq!(a.total(), Some(Cents::new(1520)));
    assert_eq!(
        (
            u.cpu_requested_millis,
            u.cpu_used_millis,
            u.memory_requested_bytes,
            u.memory_used_bytes
        ),
        (4500, 1380, 12_884_901_888, 5_500_000_000)
    );
    let (p, _) = amounts(&rows[1]);
    assert_eq!(p.storage.get(), 0);
}

#[test]
fn a_figure_that_is_not_finite_or_is_negative_makes_only_its_row_unsupported() {
    // derived: plan Decisions (2026-12-12) and the task: not finite or negative -> that row is
    // Unsupported with the field named, other rows are unaffected. 1e999 is out of range for any
    // float; "NaN" is how a writer spells it in JSON; a negative cost is refused.
    let body = r#"{"code":200,"data":[{
      "a":{"cpuCost":1,"ramCost":"NaN","cpuCoreRequestAverage":1,"cpuCoreUsageAverage":1,"ramByteRequestAverage":1,"ramByteUsageAverage":1},
      "b":{"cpuCost":1e999,"ramCost":1,"cpuCoreRequestAverage":1,"cpuCoreUsageAverage":1,"ramByteRequestAverage":1,"ramByteUsageAverage":1},
      "c":{"cpuCost":-2.5,"ramCost":1,"cpuCoreRequestAverage":1,"cpuCoreUsageAverage":1,"ramByteRequestAverage":1,"ramByteUsageAverage":1},
      "d":{"cpuCost":1,"ramCost":1,"cpuCoreRequestAverage":1,"cpuCoreUsageAverage":1,"ramByteRequestAverage":1,"ramByteUsageAverage":1}}]}"#;
    let rows = parse_allocations(body.as_bytes(), CostGroup::Namespace).expect("parses");
    let by = |n: &str| rows.iter().find(|r| r.name == n).expect("row");
    let reason = |n: &str| match &by(n).value {
        CostRowValue::Unsupported { reason } => reason.clone(),
        CostRowValue::Known { .. } => String::new(),
    };
    assert!(reason("a").starts_with("ramCost"), "{}", reason("a"));
    assert!(reason("b").starts_with("cpuCost"), "{}", reason("b"));
    assert!(reason("c").contains("negative"), "{}", reason("c"));
    assert!(matches!(by("d").value, CostRowValue::Known { .. }));
    assert_eq!(
        rows.last().map(|r| r.name.as_str()),
        Some("c"),
        "unsupported rows sort last"
    );
}

#[test]
fn a_missing_required_figure_is_unsupported_not_zero() {
    // derived: rule A1: an absent cpuCost is unknown. pvCost alone may be absent (pending).
    let body = r#"{"code":200,"data":[{"a":{"ramCost":1,"cpuCoreRequestAverage":1,"cpuCoreUsageAverage":1,"ramByteRequestAverage":1,"ramByteUsageAverage":1}}]}"#;
    let rows = parse_allocations(body.as_bytes(), CostGroup::Namespace).expect("parses");
    assert!(
        matches!(&rows[0].value, CostRowValue::Unsupported { reason } if reason.starts_with("cpuCost"))
    );
}

#[test]
fn workload_rows_take_controller_kind_and_namespace_from_properties() {
    // derived: with aggregate=namespace,controllerKind,controller each allocation carries those
    // properties (pending: from OpenCost's source, not the docs page); the name falls back to
    // the last segment of the allocation name.
    let body = r#"{"code":200,"data":[{
      "payments/StatefulSet/fraud-score":{"properties":{"namespace":"payments","controllerKind":"StatefulSet","controller":"fraud-score"},
        "cpuCost":3.6,"ramCost":3.3,"pvCost":2.1,"cpuCoreRequestAverage":2,"cpuCoreUsageAverage":1.18,"ramByteRequestAverage":1,"ramByteUsageAverage":1},
      "checkout/Deployment/cart-worker":{"cpuCost":1,"ramCost":1,"cpuCoreRequestAverage":1,"cpuCoreUsageAverage":1,"ramByteRequestAverage":1,"ramByteUsageAverage":1}}]}"#;
    let rows = parse_allocations(body.as_bytes(), CostGroup::Workload).expect("parses");
    assert_eq!(rows[0].name, "fraud-score");
    assert_eq!(rows[0].namespace.as_deref(), Some("payments"));
    assert_eq!(rows[0].kind.as_deref(), Some("StatefulSet"));
    assert_eq!(rows[1].name, "cart-worker");
}

#[test]
fn empty_data_is_no_rows_and_other_shapes_are_errors() {
    // derived: rule A1: "no data yet" is an empty set (no rows), an error code or a stepped answer
    // is not guessed into rows.
    assert_eq!(
        parse_allocations(br#"{"code":200,"data":[]}"#, CostGroup::Namespace)
            .expect("ok")
            .len(),
        0
    );
    assert_eq!(
        parse_allocations(br#"{"code":200,"data":[{}]}"#, CostGroup::Namespace)
            .expect("ok")
            .len(),
        0
    );
    assert_eq!(
        parse_allocations(br#"{"code":200,"data":null}"#, CostGroup::Namespace)
            .expect("ok")
            .len(),
        0
    );
    assert!(matches!(
        parse_allocations(br#"{"code":500,"message":"boom"}"#, CostGroup::Namespace),
        Err(CostParseError::Code { code: 500, .. })
    ));
    assert_eq!(
        parse_allocations(br#"{"code":200,"data":[{},{}]}"#, CostGroup::Namespace),
        Err(CostParseError::Sets(2))
    );
    assert!(matches!(
        parse_allocations(b"<html>", CostGroup::Namespace),
        Err(CostParseError::Shape(_))
    ));
}
