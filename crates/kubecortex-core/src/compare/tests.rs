//! Provenance: `derived` from the mock's Compare rules (`design/mock/NOTES.md`, "Compare", and
//! `w40Align`, `w40Yaml` in `design/mock/index.html`, read 2026-12-12): the pair is refused before
//! any read when the kinds differ; `status`, `metadata.managedFields`, `resourceVersion`, `uid`
//! and `creationTimestamp` are the managed and noisy fields; rows follow A's order and a line only
//! B has goes after the nearest earlier shared path; a key is Added, Removed, Changed or Same.
//! Names are fictional.

use super::*;
use crate::ContextId;

fn obj(kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("checkout".to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn l(path: &str, text: &str) -> CompareLine {
    CompareLine {
        path: path.to_owned(),
        text: text.to_owned(),
    }
}

#[test]
fn a_deployment_and_a_service_are_refused_and_two_of_one_kind_are_not() {
    let refused = check_pair(
        &obj(ResourceKind::Deployment, "checkout-api"),
        &obj(ResourceKind::Service, "checkout-api"),
    );
    assert_eq!(
        refused,
        Err(CompareRefusal::DifferentKinds {
            a: ResourceKind::Deployment,
            a_name: "checkout-api".to_owned(),
            b: ResourceKind::Service,
            b_name: "checkout-api".to_owned(),
        })
    );
    assert_eq!(
        check_pair(
            &obj(ResourceKind::Deployment, "checkout-api"),
            &obj(ResourceKind::Deployment, "cart-worker"),
        ),
        Ok(())
    );
}

#[test]
fn the_same_object_on_both_sides_and_a_kind_compare_does_not_handle_are_refused() {
    let d = obj(ResourceKind::Deployment, "checkout-api");
    assert_eq!(
        check_pair(&d, &d),
        Err(CompareRefusal::SameObject {
            kind: ResourceKind::Deployment,
            name: "checkout-api".to_owned()
        })
    );
    assert_eq!(
        check_pair(&obj(ResourceKind::Node, "a"), &obj(ResourceKind::Node, "b")),
        Err(CompareRefusal::KindNotComparable {
            kind: ResourceKind::Node
        })
    );
}

#[test]
fn the_five_named_fields_and_what_lies_under_them_are_noisy_and_nothing_else_is() {
    for noisy in [
        "status",
        "status.replicas",
        "status.conditions[Available].status",
        "metadata.managedFields[0].manager",
        "metadata.resourceVersion",
        "metadata.uid",
        "metadata.creationTimestamp",
    ] {
        assert!(is_noisy(noisy), "{noisy}");
    }
    for plain in [
        "spec.replicas",
        "metadata.name",
        "metadata.labels.status",
        "statusPage",
        "metadata.uidx",
        "spec.template.spec.containers[api].image",
    ] {
        assert!(!is_noisy(plain), "{plain}");
    }
}

#[test]
fn rows_follow_a_and_a_line_only_b_has_goes_after_the_nearest_earlier_shared_path() {
    // A: p1 p2 p3. B: p1 q p3 r. q follows p1, r follows p3 (the last shared path before it).
    let a = [l("p1", "p1: 1"), l("p2", "p2: 2"), l("p3", "p3: 3")];
    let b = [
        l("p1", "p1: 1"),
        l("q", "q: 9"),
        l("p3", "p3: 4"),
        l("r", "r: 5"),
    ];
    let rows = align(&a, &b);
    let shape: Vec<(&str, RowState)> = rows
        .iter()
        .map(|r| {
            let p =
                r.a.as_ref()
                    .or(r.b.as_ref())
                    .map_or("", |x| x.path.as_str());
            (p, r.state)
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("p1", RowState::Same),
            ("q", RowState::Added),
            ("p2", RowState::Removed),
            ("p3", RowState::Changed),
            ("r", RowState::Added),
        ]
    );
}

#[test]
fn counts_follow_the_toggle_and_a_noisy_difference_is_not_counted_while_hidden() {
    let a = [
        l("spec.replicas", "replicas: 3"),
        l("metadata.uid", "uid: aaa"),
        l("status.ready", "ready: 3"),
    ];
    let b = [
        l("spec.replicas", "replicas: 2"),
        l("metadata.uid", "uid: bbb"),
        l("status.ready", "ready: 3"),
    ];
    let c = ObjectComparison {
        rows: align(&a, &b),
    };
    // Hand count: one plain line differs (replicas); uid differs and status.ready is the same;
    // two of the three rows are noisy.
    assert_eq!(c.hidden(), 2);
    assert_eq!(c.differing(false), 1);
    assert_eq!(c.differing(true), 2);
    assert_eq!(c.visible(false, false).len(), 1);
    assert_eq!(c.visible(true, false).len(), 3);
    assert_eq!(c.visible(true, true).len(), 2);
}

#[test]
fn a_path_repeated_on_one_side_is_one_row_with_its_first_line() {
    let a = [l("x", "x: 1"), l("x", "x: 2")];
    let b = [l("x", "x: 1")];
    let rows = align(&a, &b);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, RowState::Same);
}

#[test]
fn secret_keys_are_added_removed_changed_or_same_by_token_and_the_sizes_carry_over() {
    // A: host (41, t1), user (12, t2), password (24, t3). B: host same, user same size but another
    // token, vhost new; password gone. Token equality is what "Same" means; sizes alone do not.
    let a: BTreeMap<String, (u64, u8)> = [
        ("host".to_owned(), (41, 1)),
        ("user".to_owned(), (12, 2)),
        ("password".to_owned(), (24, 3)),
    ]
    .into();
    let b: BTreeMap<String, (u64, u8)> = [
        ("host".to_owned(), (41, 1)),
        ("user".to_owned(), (12, 9)),
        ("vhost".to_owned(), (8, 4)),
    ]
    .into();
    let c = compare_secret_keys(&a, &b);
    let got: Vec<(&str, Option<u64>, Option<u64>, KeyVerdict)> = c
        .keys
        .iter()
        .map(|k| (k.name.as_str(), k.a_bytes, k.b_bytes, k.verdict))
        .collect();
    assert_eq!(
        got,
        [
            ("host", Some(41), Some(41), KeyVerdict::Same),
            ("password", Some(24), None, KeyVerdict::Removed),
            ("user", Some(12), Some(12), KeyVerdict::Changed),
            ("vhost", None, Some(8), KeyVerdict::Added),
        ]
    );
    assert_eq!(c.count(KeyVerdict::Changed), 1);
}
