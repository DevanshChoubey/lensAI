//! Tests of the Pods list.

use super::{
    AGE, CHECK, CPU, MEMORY, NAME, NAMESPACE, NODE, READY, RESTARTS, STATUS, bulk, column_plan,
    refused_words, short_node, title_of, visible_count,
};
use crate::screens::table::Sort;
use kubecortex_core::{
    Freshness, NamespaceScope, PodPhase, PodRow, QueryResult, ReadyCount, ResultScope, Snapshot,
};

fn row(namespace: &str, name: &str) -> PodRow {
    PodRow {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: None,
        created: None,
    }
}

fn answer(rows: Vec<PodRow>, scope: ResultScope) -> QueryResult<Vec<PodRow>> {
    QueryResult::Value(Snapshot {
        value: rows,
        freshness: Freshness::Live,
        scope,
    })
}

// provenance: derived from U20 ("Back to Pods (N)") and rule A1: N is the rows the list shows,
// so the filter narrows it (a name match, or a namespace match when the scope spans
// namespaces); a partial list or no answer has no honest N.
#[test]
fn the_back_link_count_is_the_rows_the_filter_leaves_and_never_a_guess() {
    let sort = Sort {
        column: NAME,
        descending: false,
    };
    let rows = vec![row("web", "api-1"), row("web", "api-2"), row("db", "pg-1")];
    let all = NamespaceScope::All;
    let complete = answer(rows.clone(), ResultScope::Complete);
    assert_eq!(visible_count(Some(&complete), ("", &all), sort), Some(3));
    assert_eq!(visible_count(Some(&complete), ("api", &all), sort), Some(2));
    // The namespace is matched only when the scope spans namespaces.
    assert_eq!(visible_count(Some(&complete), ("db", &all), sort), Some(1));
    let one = NamespaceScope::One("web".to_owned());
    assert_eq!(visible_count(Some(&complete), ("db", &one), sort), Some(0));
    let partial = answer(
        rows,
        ResultScope::Partial {
            missing: vec!["namespace x: forbidden".to_owned()],
        },
    );
    assert_eq!(visible_count(Some(&partial), ("", &all), sort), None);
    assert_eq!(visible_count(None, ("", &all), sort), None);
}

// provenance: derived from the mock's nodeName (first label of the node's DNS name); an IP
// address has no labels to drop.
#[test]
fn a_node_name_is_cut_at_the_first_dot_unless_it_is_an_address() {
    assert_eq!(short_node("ip-10-4-1-21.example.internal"), "ip-10-4-1-21");
    assert_eq!(short_node("kind-control-plane"), "kind-control-plane");
    assert_eq!(short_node("10.0.0.7"), "10.0.0.7");
}

// provenance: derived from U1 (design/mock/NOTES.md, Wave 19): wide enough shows every column;
// too narrow drops whole columns in the order Age, Node, Namespace, Memory, CPU (both since Wave
// 24), Restarts, Ready, Status
// (the name and the tick stay), and says which went, in that order.
#[test]
fn narrow_windows_drop_whole_columns_in_the_approved_order() {
    let bulk = bulk::Bulk::default();
    let wide = column_plan(4000.0, &NamespaceScope::All, &bulk, false);
    assert_eq!(wide.hidden, Vec::<usize>::new());
    assert!(wide.columns.iter().all(|c| c.enabled));
    let narrow = column_plan(1.0, &NamespaceScope::All, &bulk, false);
    assert_eq!(
        narrow.hidden,
        vec![AGE, NODE, NAMESPACE, MEMORY, CPU, RESTARTS, READY, STATUS]
    );
    assert!(narrow.columns.get(NAME).is_some_and(|c| c.enabled));
    assert!(narrow.columns.get(CHECK).is_some_and(|c| c.enabled));
}

// provenance: derived from U1: a column that is off by scope (Namespace on one namespace) is
// not "hidden for width"; the count only names columns the window dropped.
#[test]
fn a_column_off_by_scope_is_not_counted_as_dropped() {
    let bulk = bulk::Bulk::default();
    let one = NamespaceScope::One("web".to_owned());
    let plan = column_plan(1.0, &one, &bulk, false);
    assert!(!plan.hidden.contains(&NAMESPACE));
    assert!(plan.columns.get(NAMESPACE).is_some_and(|c| !c.enabled));
}

// provenance: derived from U10 and decision 2: a context that offers no delete has no tick
// column, and the line says why in the approved words for production.
#[test]
fn a_refused_context_has_no_tick_column_and_says_why() {
    let mut bulk = bulk::Bulk::default();
    bulk.set_refused(Some("pull request".to_owned()));
    let plan = column_plan(4000.0, &NamespaceScope::All, &bulk, false);
    assert!(plan.columns.get(CHECK).is_some_and(|c| !c.enabled));
    assert_eq!(
        refused_words("changes go through a pull request"),
        "No bulk delete on production: changes go through a pull request."
    );
    assert_eq!(
        refused_words("read-only credentials"),
        "No bulk delete: read-only credentials"
    );
}

// provenance: derived from U1: the hidden-columns chip names columns by their header words.
#[test]
fn a_column_is_named_by_its_header() {
    assert_eq!(title_of(STATUS), "Status");
    assert_eq!(title_of(READY), "Ready");
    assert_eq!(title_of(99), "");
}

// derived: the approved mock's list beside a pane at 1440 and 1280 (`05-pod.png`) has the tick box,
// the name with its middle cut, and the status. 378 points are what the pane leaves it there.
#[test]
fn the_status_stays_beside_a_pane() {
    let plan = column_plan(378.0, &NamespaceScope::All, &bulk::Bulk::default(), true);
    let shown = |index: usize| plan.columns.get(index).is_some_and(|c| c.enabled);
    assert!(shown(CHECK) && shown(NAME) && shown(STATUS));
    assert!(!shown(READY));
}
