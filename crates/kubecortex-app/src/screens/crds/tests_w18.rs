//! Wave 18: a custom resource list that has not answered shows the only header it can know, Name
//! (its other columns come from the server's answer, so none is invented while loading).
//! provenance: derived from design/mock/NOTES.md "Wave 18: loading (skeleton shimmer,
//! 2026-12-01)" owner decision 7 and rule A1; the kind is fictional (rule E7).

use crate::app::tests::harness_sized;
use crate::screens::kinds::rig::{self, WIDE, see, shown};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{FixtureBackend, Gate, Scenario, Step};
use kubecortex_core::{
    Access, ApiGroupKinds, Cell, ContextId, ContextInfo, CrdKind, CustomList, KindRow,
    NamespacePhase, NamespaceRow, ResultScope,
};

fn lab(gate: &Gate) -> FixtureBackend {
    let info = ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/lab.yaml".into(),
        is_current: false,
    };
    let list = CustomList {
        columns: ["Name", "Namespace", "Replicas", "State"]
            .map(str::to_owned)
            .to_vec(),
        rows: vec![KindRow {
            kind: None,
            name: "gizmo".to_owned(),
            namespace: Some("x".to_owned()),
            created: None,
            cells: vec![
                Cell::Text("gizmo".to_owned()),
                Cell::Text("x".to_owned()),
                Cell::Number(2),
                Cell::None,
            ],
        }],
    };
    let scenario = Scenario {
        namespaces: vec![
            Step::Rows(
                vec![NamespaceRow {
                    name: "x".to_owned(),
                    phase: NamespacePhase::Active,
                    created: None,
                }],
                ResultScope::Complete,
            ),
            Step::Hang,
        ],
        discovery: Some(vec![ApiGroupKinds {
            group: "example.com".to_owned(),
            kinds: vec![CrdKind {
                group: "example.com".to_owned(),
                version: "v1".to_owned(),
                kind: "Widget".to_owned(),
                plural: "widgets".to_owned(),
                namespaced: true,
                access: Access::Listable,
            }],
        }]),
        custom: [(
            ("example.com".to_owned(), "widgets".to_owned()),
            vec![
                Step::Until(gate.clone()),
                Step::Rows(vec![list], ResultScope::Complete),
            ],
        )]
        .into(),
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

#[test]
fn a_custom_list_that_has_not_answered_has_the_name_header_only() {
    let gate = Gate::new();
    let (mut h, _clock) = harness_sized(lab(&gate), WIDE);
    rig::open_context(&mut h, egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "1 kind in 1 API group");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Widget")
        .click();
    h.run_steps(4);
    h.get_by_label("Loading widgets from lab");
    h.get_by_label("Name");
    // The server's columns are not known yet, so none is drawn.
    for header in ["Replicas", "State"] {
        assert!(
            h.query_by_label(header).is_none(),
            "{header} is not known yet"
        );
    }
    assert!(!shown(&h, "gizmo"), "no row before the answer");
    gate.open();
    see(&mut h, "Live, watching 1 widget");
    h.get_by_label("Replicas");
}
