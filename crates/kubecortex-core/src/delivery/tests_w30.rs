//! Wave 30 (Delivery gaps): the engine side of the gaps Wave 29 left.
//!
//! provenance (derived; read 2026-12-07 unless noted):
//! - fluxcd.io/flux/components/helm/helmreleases/: `.spec.targetNamespace` defaults to the
//!   namespace of the `HelmRelease` (the page's words, with the kind in backticks).
//! - fluxcd.io/flux/components/kustomize/kustomizations/: `.spec.targetNamespace` is optional and
//!   overrides the Kustomize namespace; no default (each manifest keeps its own namespace).
//! - The Wave 29 mock (`design/mock/index.html`, owner approved 2026-12-06): `w29Items` gives a
//!   Flux row the namespace it deploys to (`dest`), which the Destination namespace facet and the
//!   filter (`lfAny(i.n, i.proj, i.dest, i.kind)`) match; `w29ListSources` has a URL column.

use super::json::tests::object;
use super::*;
use serde_json::{Value, json};

fn flux(kind: FluxResourceKind, name: &str, fields: Value) -> FluxRow {
    FluxRow::from_object(kind, &object("flux-system", name, "3", fields))
}

#[test]
fn a_flux_item_deploys_where_flux_says_and_the_facet_counts_it() {
    let rows = [
        flux(
            FluxResourceKind::Kustomization,
            "payments",
            json!({"spec": {"targetNamespace": "payments"}}),
        ),
        flux(
            FluxResourceKind::Kustomization,
            "infra",
            json!({"spec": {}}),
        ),
        flux(
            FluxResourceKind::HelmRelease,
            "ingress",
            json!({"spec": {}}),
        ),
    ];
    let items = gitops_items(&[], &[], &rows);
    let dest = |name: &str| {
        items
            .iter()
            .find(|i| i.name == name)
            .and_then(|i| i.destination.clone())
    };
    assert_eq!(dest("payments").as_deref(), Some("payments"));
    assert_eq!(dest("infra"), None);
    assert_eq!(dest("ingress").as_deref(), Some("flux-system"));
    // Destination namespace: payments 1, flux-system 1; infra has none, so it is not counted.
    let facets = facet_counts(&items, None, &FacetPicks::default());
    let destination = facets
        .iter()
        .find(|f| f.group == FacetGroup::Destination)
        .map(|f| f.values.clone());
    assert_eq!(
        destination,
        Some(vec![
            ("flux-system".to_owned(), 1),
            ("payments".to_owned(), 1)
        ])
    );
    // A pick on it lets the Flux row through.
    let mut picks = FacetPicks::default();
    picks.insert(
        FacetGroup::Destination,
        std::iter::once("payments".to_owned()).collect(),
    );
    let through: Vec<&str> = items
        .iter()
        .filter(|i| in_view(i, None, &picks))
        .map(|i| i.name.as_str())
        .collect();
    assert_eq!(through, vec!["payments"]);
}

#[test]
fn a_source_summary_carries_the_url() {
    let sources = [flux(
        FluxResourceKind::GitRepository,
        "fleet",
        json!({"spec": {"url": "https://git.example.com/shop/fleet.git"}}),
    )];
    let rows = source_summaries(&sources, &[]);
    assert_eq!(
        rows.first().and_then(|r| r.url.as_deref()),
        Some("https://git.example.com/shop/fleet.git")
    );
}

// ---- column sorts (`W29_SORT`: name, project, latest activity; urgency the default) ----

fn argo(name: &str, project: &str, finished: &str) -> ArgoAppRow {
    ArgoAppRow::from_object(&object(
        "argocd",
        name,
        "7",
        json!({"spec": {"project": project},
               "status": {"health": {"status": "Healthy"}, "sync": {"status": "Synced"},
                          "operationState": {"phase": "Succeeded",
                                             "startedAt": finished, "finishedAt": finished}}}),
    ))
}

fn names(items: &[GitOpsItem]) -> Vec<&str> {
    items.iter().map(|i| i.name.as_str()).collect()
}

#[test]
fn the_list_sorts_by_project_with_no_project_last() {
    // By hand: billing < shop; the Flux object has no project, so it goes last.
    let apps = [
        argo("cart", "shop", "2026-11-30T08:00:00Z"),
        argo("invoices", "billing", "2026-11-30T09:00:00Z"),
    ];
    let fx = [flux(FluxResourceKind::Kustomization, "apps", json!({}))];
    let mut items = gitops_items(&apps, &[], &fx);
    sort_items(&mut items, GitOpsSort::Project);
    assert_eq!(names(&items), vec!["invoices", "cart", "apps"]);
}

#[test]
fn the_list_sorts_by_latest_activity_with_no_time_last() {
    // By hand: invoices finished 09:00, cart 08:00; the Flux object has no Ready transition time.
    let apps = [
        argo("cart", "shop", "2026-11-30T08:00:00Z"),
        argo("invoices", "billing", "2026-11-30T09:00:00Z"),
    ];
    let fx = [flux(FluxResourceKind::Kustomization, "apps", json!({}))];
    let mut items = gitops_items(&apps, &[], &fx);
    sort_items(&mut items, GitOpsSort::Activity);
    assert_eq!(names(&items), vec!["invoices", "cart", "apps"]);
    sort_items(&mut items, GitOpsSort::Name);
    assert_eq!(names(&items), vec!["apps", "cart", "invoices"]);
}
