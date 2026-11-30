//! Custom resource tests: Table conversion, the fallback signal, discovery grouping and access.
//! Fixtures are hand-written with fictional kinds.

use super::discover::{access_of, group_kinds, kind_of, serving_version};
use super::table::{TableProblem, parse_table};
use super::watch::list_path;
use crate::srelens_backend::access_review::Verdict;
use lensai_core::{Access, Cell, CrdKind, NamespaceScope};
use srelens_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use srelens_kube::k8s_openapi::serde_json;
use std::time::{Duration, UNIX_EPOCH};

fn at(secs: u64) -> Cell {
    Cell::Time(UNIX_EPOCH + Duration::from_secs(secs))
}

/// 2026-11-01T10:00:00Z and 2027-01-01T00:00:00Z as seconds since the epoch (hand count).
const CREATED: u64 = 1_793_527_200;
const EXPIRES: u64 = 1_798_761_600;

fn table(columns: &str, rows: &str) -> String {
    format!(
        r#"{{"kind":"Table","apiVersion":"meta.k8s.io/v1","columnDefinitions":[{columns}],"rows":[{rows}]}}"#
    )
}

const COLUMNS: &str = r#"
 {"name":"Name","type":"string","format":"name"},
 {"name":"Ready","type":"string"},
 {"name":"Replicas","type":"integer"},
 {"name":"Load","type":"number"},
 {"name":"Paused","type":"boolean"},
 {"name":"Expires","type":"date"},
 {"name":"Age","type":"date"},
 {"name":"Debug","type":"string","priority":1}"#;

fn row(name: &str, cells: &str) -> String {
    format!(
        r#"{{"cells":{cells},"object":{{"kind":"PartialObjectMetadata","metadata":{{"name":"{name}",
        "namespace":"shop","creationTimestamp":"2026-11-01T10:00:00Z"}}}}}}"#
    )
}

#[test]
fn a_table_becomes_columns_and_exact_cells() {
    // provenance: Kubernetes API concepts, "Receiving resources as Tables": columnDefinitions
    // carry name/type/priority, each row has cells in column order and the object's metadata;
    // priority 0 is kubectl's default view, so the Debug column (priority 1) is not shown.
    let body = table(
        COLUMNS,
        &row(
            "cert-a",
            r#"["cert-a","True",3,0.5,false,"2027-01-01T00:00:00Z","5d","x"]"#,
        ),
    );
    let list = parse_table(&body, true).expect("a table");
    assert_eq!(
        list.columns,
        [
            "Name",
            "Namespace",
            "Ready",
            "Replicas",
            "Load",
            "Paused",
            "Expires",
            "Age"
        ]
    );
    let cells = &list.rows[0].cells;
    assert_eq!(cells.len(), list.columns.len());
    assert_eq!(cells[0], Cell::Text("cert-a".to_owned()));
    assert_eq!(cells[1], Cell::Text("shop".to_owned()));
    assert_eq!(cells[2], Cell::Text("True".to_owned()));
    assert_eq!(cells[3], Cell::Number(3));
    // 0.5 is not an integer: it is not rendered, never rounded.
    assert!(matches!(cells[4], Cell::Unknown { .. }));
    assert_eq!(cells[5], Cell::Text("false".to_owned()));
    assert_eq!(cells[6], at(EXPIRES));
    // The server prints Age as a relative text; the creation timestamp is the exact value.
    assert_eq!(cells[7], at(CREATED));
    assert_eq!(
        list.rows[0].created,
        Some(UNIX_EPOCH + Duration::from_secs(CREATED))
    );
}

#[test]
fn null_and_empty_cells_are_none_and_a_wrong_type_is_unknown() {
    // provenance: the Table's cells may be null for a value the kind does not have; an empty
    // string is no text. A value that does not match its column's declared type is not guessed.
    let body = table(COLUMNS, &row("c", r#"["c","",null,null,"yes",5,"5d","x"]"#));
    let list = parse_table(&body, false).expect("a table");
    assert_eq!(list.columns[0], "Name");
    assert_eq!(
        list.columns.len(),
        7,
        "no Namespace column for a cluster kind"
    );
    let cells = &list.rows[0].cells;
    assert_eq!(cells[1], Cell::None);
    assert_eq!(cells[2], Cell::None);
    assert_eq!(cells[3], Cell::None);
    assert!(
        matches!(cells[4], Cell::Unknown { .. }),
        "a string in a boolean column"
    );
    assert!(
        matches!(cells[5], Cell::Unknown { .. }),
        "a number in a date column"
    );
}

#[test]
fn rows_are_sorted_by_namespace_then_name() {
    // provenance: rule A7 (stable order).
    let body = table(
        r#"{"name":"Name","type":"string"}"#,
        &format!("{},{}", row("b", r#"["b"]"#), row("a", r#"["a"]"#)),
    );
    let list = parse_table(&body, true).expect("a table");
    let names: Vec<&str> = list.rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
}

#[test]
fn a_negative_integer_is_shown_as_text_not_wrapped() {
    // provenance: rule A8: a figure that does not fit an unsigned count is not converted.
    let body = table(
        r#"{"name":"Name","type":"string"},{"name":"Delta","type":"integer"}"#,
        &row("a", r#"["a",-4]"#),
    );
    let list = parse_table(&body, true).expect("a table");
    assert_eq!(list.rows[0].cells[2], Cell::Text("-4".to_owned()));
}

#[test]
fn an_answer_that_is_not_a_table_asks_for_the_fallback() {
    // provenance: API concepts: a server that does not support the Table content type answers
    // with the plain list (kind `...List`) or 406. Both mean "no printer columns".
    let list = r#"{"kind":"CertificateList","apiVersion":"example.test/v1","items":[]}"#;
    assert!(matches!(
        parse_table(list, true),
        Err(TableProblem::NotATable(_))
    ));
    assert!(matches!(
        parse_table("<html>", true),
        Err(TableProblem::NotATable(_))
    ));
    assert!(matches!(
        parse_table("{}", true),
        Err(TableProblem::NotATable(_))
    ));
}

#[test]
fn a_row_without_a_name_breaks_the_table() {
    // provenance: rule A1: a row that cannot be identified is a failure, not a skipped row.
    let body = table(
        r#"{"name":"Name","type":"string"}"#,
        r#"{"cells":["a"],"object":{"metadata":{}}}"#,
    );
    assert!(matches!(
        parse_table(&body, true),
        Err(TableProblem::Broken(_))
    ));
}

fn crd(json: &str) -> CustomResourceDefinition {
    serde_json::from_str(json).expect("fixture parses")
}

fn definition(scope: &str, versions: &str) -> CustomResourceDefinition {
    crd(&format!(
        r#"{{"metadata":{{"name":"certificates.example.test"}},"spec":{{"group":"example.test",
        "scope":"{scope}","names":{{"plural":"certificates","kind":"Certificate"}},
        "versions":[{versions}]}}}}"#
    ))
}

fn version(name: &str, served: bool, storage: bool) -> String {
    format!(
        r#"{{"name":"{name}","served":{served},"storage":{storage},
        "schema":{{"openAPIV3Schema":{{"type":"object"}}}}}}"#
    )
}

#[test]
fn the_storage_version_is_listed_when_served_else_the_first_served() {
    // provenance: CustomResourceDefinition v1 reference: versions[].served says whether a
    // version is available on the REST API, storage marks the persisted one. A served version
    // is needed to list at all.
    let both = definition(
        "Namespaced",
        &format!(
            "{},{}",
            version("v1beta1", true, false),
            version("v1", true, true)
        ),
    );
    assert_eq!(serving_version(&both.spec), Some("v1"));
    let hidden = definition(
        "Namespaced",
        &format!(
            "{},{}",
            version("v1", false, true),
            version("v1beta1", true, false)
        ),
    );
    assert_eq!(serving_version(&hidden.spec), Some("v1beta1"));
    let none = definition("Namespaced", &version("v1", false, true));
    assert_eq!(serving_version(&none.spec), None);
    assert!(kind_of(&none).is_none());
}

#[test]
fn a_kind_carries_its_group_plural_and_scope() {
    // provenance: CustomResourceDefinition v1 reference: spec.group, spec.names.kind/plural,
    // spec.scope (Namespaced or Cluster).
    let namespaced = kind_of(&definition("Namespaced", &version("v1", true, true))).expect("kind");
    assert_eq!(
        (
            namespaced.group.as_str(),
            namespaced.kind.as_str(),
            namespaced.plural.as_str()
        ),
        ("example.test", "Certificate", "certificates")
    );
    assert!(namespaced.namespaced);
    let cluster = kind_of(&definition("Cluster", &version("v1", true, true))).expect("kind");
    assert!(!cluster.namespaced);
}

fn kind(group: &str, name: &str) -> CrdKind {
    CrdKind {
        group: group.to_owned(),
        version: "v1".to_owned(),
        kind: name.to_owned(),
        plural: format!("{}s", name.to_ascii_lowercase()),
        namespaced: true,
        access: Access::Listable,
    }
}

#[test]
fn kinds_are_grouped_by_api_group_and_sorted() {
    // provenance: rule A7 (sorted), the spec's "grouped by API group".
    let groups = group_kinds(vec![
        kind("zeta.test", "Widget"),
        kind("alpha.test", "Zed"),
        kind("alpha.test", "Apple"),
    ]);
    let shown: Vec<(&str, Vec<&str>)> = groups
        .iter()
        .map(|g| {
            (
                g.group.as_str(),
                g.kinds.iter().map(|k| k.kind.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("alpha.test", vec!["Apple", "Zed"]),
            ("zeta.test", vec!["Widget"])
        ]
    );
}

#[test]
fn an_access_review_verdict_maps_to_listable_or_forbidden() {
    // provenance: the spec: Listable or Forbidden from a SelfSubjectAccessReview for `list`.
    assert_eq!(access_of(&Verdict::Allowed), Access::Listable);
    let denied = Verdict::Denied {
        reason: String::new(),
    };
    assert_eq!(access_of(&denied), Access::Forbidden);
}

#[test]
fn list_urls_follow_the_api_conventions() {
    // provenance: Kubernetes API concepts: /apis/{group}/{version}/namespaces/{ns}/{plural},
    // all namespaces and cluster kinds without the namespaces segment, core group under /api.
    let namespaced = kind("example.test", "Certificate");
    assert_eq!(
        list_path(&namespaced, &NamespaceScope::One("shop".to_owned())),
        "/apis/example.test/v1/namespaces/shop/certificates"
    );
    assert_eq!(
        list_path(&namespaced, &NamespaceScope::All),
        "/apis/example.test/v1/certificates"
    );
    let mut cluster = kind("example.test", "Issuer");
    cluster.namespaced = false;
    assert_eq!(
        list_path(&cluster, &NamespaceScope::One("shop".to_owned())),
        "/apis/example.test/v1/issuers"
    );
}
