use kubecortex_core::{NamespacePhase, NodeReady, QueryResult};
use kubecortex_e2e::scenario::{BILLING, NODE, PAYMENTS};
use kubecortex_e2e::{Harness, await_ticket, watch_rows};

#[test]
fn contexts_list_has_only_the_kind_context_and_it_is_current() {
    // derived: `kind create cluster --name kubecortex-e2e --kubeconfig <file>` writes one context,
    // kind-kubecortex-e2e, as current-context (kind docs, "Configuring your kind cluster"); the server
    // is on 127.0.0.1.
    let h = Harness::connect();
    let list = await_ticket(h.api.list_contexts()).expect("contexts");
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].id.as_str(), "kind-kubecortex-e2e");
    assert!(list[0].is_current);
    assert!(
        list[0].server.starts_with("https://127.0.0.1:"),
        "{}",
        list[0].server
    );
}

#[test]
fn server_version_is_the_kind_node_image_version() {
    // derived: run.sh creates the cluster from kindest/node:v1.30.0, so the API server reports
    // gitVersion v1.30.0.
    let h = Harness::connect();
    match await_ticket(h.api.server_version(&h.context)) {
        QueryResult::Value(snapshot) => {
            assert!(snapshot.value.starts_with("v1.30.0"), "{}", snapshot.value)
        }
        other => panic!("server version: {other:?}"),
    }
}

#[test]
fn namespaces_include_the_scenario_ones_as_active() {
    // derived: 00-namespaces.yaml creates payments and billing; kind ships kube-system.
    let h = Harness::connect();
    let watch = h.api.watch_namespaces(&h.context);
    let rows = watch_rows(&watch, "scenario namespaces", |rows| {
        [PAYMENTS, BILLING, "kube-system"]
            .iter()
            .all(|n| rows.iter().any(|r| r.name == *n))
    });
    for name in [PAYMENTS, BILLING] {
        let row = rows.iter().find(|r| r.name == name).expect("row");
        assert_eq!(row.phase, NamespacePhase::Active);
    }
}

#[test]
fn the_single_node_is_ready_with_a_control_plane_role() {
    // derived: run.sh builds a one-node kind cluster; kind names the node
    // <cluster>-control-plane with role control-plane.
    let h = Harness::connect();
    let watch = h.api.watch_nodes(&h.context);
    let rows = watch_rows(&watch, "the node", |rows| {
        rows.iter().any(|r| r.name == NODE)
    });
    assert_eq!(rows.len(), 1, "{rows:?}");
    let node = &rows[0];
    assert_eq!(node.ready, NodeReady::Ready);
    assert!(
        node.roles.iter().any(|r| r == "control-plane"),
        "{:?}",
        node.roles
    );
    assert!(
        node.kubelet_version
            .as_deref()
            .is_some_and(|v| v.starts_with("v1.30.0")),
        "{:?}",
        node.kubelet_version
    );
}
