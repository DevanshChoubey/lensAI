use super::*;
use crate::insights::Cents;

fn known(cpu: u64, memory: u64, storage: u64) -> CostRowValue {
    CostRowValue::Known {
        amounts: CostAmounts {
            cpu: Cents::new(cpu),
            memory: Cents::new(memory),
            storage: Cents::new(storage),
        },
        usage: CostUsage {
            cpu_requested_millis: 1000,
            cpu_used_millis: 500,
            memory_requested_bytes: 2,
            memory_used_bytes: 1,
        },
    }
}

fn row(name: &str, value: CostRowValue) -> CostRow {
    CostRow {
        name: name.to_owned(),
        namespace: None,
        kind: None,
        value,
    }
}

fn reply(rows: Vec<CostRow>) -> CostReply {
    CostReply {
        source: CostSourceStatus::NotInstalled,
        window: CostWindow::Week,
        group: CostGroup::Namespace,
        rows,
    }
}

#[test]
fn an_unsupported_row_is_left_out_of_the_total_and_counted() {
    // derived: the task: "A non-finite or negative value makes that row Unsupported and leaves
    // it out of the total". 710+540+210 = 1460 cents; 260+230+330 = 820; sum 2280 = $22.80.
    let r = reply(vec![
        row("payments", known(710, 540, 210)),
        row(
            "checkout",
            CostRowValue::Unsupported {
                reason: "ramCost: it is not a finite number".to_owned(),
            },
        ),
        row("ledger-sync", known(260, 230, 330)),
    ]);
    let t = r.totals();
    assert_eq!(t.total, Some(Cents::new(2280)));
    assert_eq!((t.counted, t.unsupported), (2, 1));
    assert_eq!(t.total.map(|c| c.to_string()).as_deref(), Some("$22.80"));
}

#[test]
fn a_total_that_overflows_is_none_not_a_wrong_number() {
    // derived: rule A1: u64::MAX cents plus one more does not fit; the total is unknown.
    let r = reply(vec![
        row("a", known(u64::MAX, 0, 0)),
        row("b", known(1, 0, 0)),
    ]);
    assert_eq!(r.totals().total, None);
}

#[test]
fn rows_sort_by_cost_then_name_with_unsupported_last() {
    // derived: the mock sorts the workload table by total cost descending; ties by name (rule
    // A7); Unsupported rows have no cost and go last.
    let mut rows = vec![
        row("b", known(100, 0, 0)),
        row(
            "u",
            CostRowValue::Unsupported {
                reason: "x".to_owned(),
            },
        ),
        row("a", known(100, 0, 0)),
        row("c", known(300, 0, 0)),
    ];
    CostReply::sort_rows(&mut rows);
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["c", "a", "b", "u"]);
}

#[test]
fn window_and_group_parameters_are_the_documented_spellings() {
    // derived: opencost.io/docs/integrations/api (read 2026-12-12): window accepts durations
    // such as 7d; aggregate takes names and comma-separated lists.
    assert_eq!(CostWindow::ALL.map(CostWindow::param), ["24h", "7d", "30d"]);
    assert_eq!(CostGroup::Namespace.aggregate(), "namespace");
    assert_eq!(
        CostGroup::Workload.aggregate(),
        "namespace,controllerKind,controller"
    );
}

#[test]
fn requests_and_use_are_worded_with_integer_arithmetic() {
    // derived: the mock's toFixed(2) cores, toFixed(1) GiB and floor percent: 4500 m = 4.50,
    // 1380 m = 1.38, 1 m = 0.00 (0.001 rounds down), 5 m = 0.01 (half up); 12 GiB = 12.0,
    // 5140 MiB = 5.0195.. GiB = 5.0; 6020 MiB = 5.879.. = 5.9; 1380 of 4500 = 30.67% -> 30;
    // nothing requested has no share.
    assert_eq!(cores_text(4500), "4.50");
    assert_eq!(cores_text(1380), "1.38");
    assert_eq!(cores_text(1), "0.00");
    assert_eq!(cores_text(5), "0.01");
    assert_eq!(gib_text(12 * 1024 * 1024 * 1024), "12.0");
    assert_eq!(gib_text(5140 * 1024 * 1024), "5.0");
    assert_eq!(gib_text(6020 * 1024 * 1024), "5.9");
    assert_eq!(used_percent(1380, 4500), Some(30));
    assert_eq!(used_percent(1, 0), None);
}
