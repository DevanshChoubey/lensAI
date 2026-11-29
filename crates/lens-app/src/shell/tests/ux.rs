//! The UX recheck's context issues (UXR-C1 to C4 in `docs/plans/ux-recheck.md`), over the mock's
//! long context set (`LONG_CTX` in `design/mock/index.html`). The ARNs use AWS's documentation
//! account ids (111122223333, 444455556666), never a real account (rule E7).

use super::*;

/// The mock's eight long contexts, in its order (`LONG_CTX`).
pub(super) const LONG: [&str; 8] = [
    "arn:aws:eks:eu-west-1:111122223333:cluster/payments",
    "arn:aws:eks:us-east-1:111122223333:cluster/payments",
    "arn:aws:eks:eu-west-1:111122223333:cluster/orders",
    "arn:aws:eks:eu-west-1:444455556666:cluster/orders",
    "arn:aws:eks:us-east-1:444455556666:cluster/data-platform-prod",
    "arn:aws:eks:us-east-1:444455556666:cluster/data-platform-dev",
    "gke_example-data_europe-west4_analytics",
    "team-a-shared-services-admin@corp-k8s-07.example.internal",
];

/// The unrecognised name the mock opens with `ctxcur=7`.
const UNPARSED: &str = "team-a-shared-services-admin@corp-k8s-07.example.internal";

/// The mock's four demo contexts followed by its long set, as the app builds them.
pub(super) fn long_contexts() -> Vec<ContextView> {
    let mut infos: Vec<ContextInfo> = ["kind-dev", "staging-eu", "prod-payments", "edge-lab"]
        .iter()
        .map(|n| info(n, "https://10.4.0.1:6443"))
        .collect();
    infos.extend(LONG.iter().map(|n| info(n, "https://api.example.com:6443")));
    crate::shell::context_views_of(&infos, |_| (false, RailStatus::not_opened()))
}

fn long_fixture(current: &str) -> Fixture {
    let mut f = Fixture::new();
    f.contexts = long_contexts();
    f.current = Some(ContextId(current.to_owned()));
    f
}

// derived: UXR-C1: the card names the context by its display name, never cut without a tooltip,
// with a middle ellipsis for a name `ContextDisplay` does not recognise. The drawn form must keep
// both ends ("team-a-…internal") and stay inside the 232 px sidebar (72 + 232 = 304).
#[test]
fn the_sidebar_card_cuts_a_long_name_in_the_middle_and_stays_in_the_card() {
    let h = harness(long_fixture(UNPARSED));
    // The card's name is the first label that starts like the name and was cut.
    let node = h
        .query_all_by_label_contains("team-a")
        .filter(|n| n.rect().left() < 304.0)
        .find(|n| {
            n.accesskit_node()
                .value()
                .is_some_and(|v| v.contains('\u{2026}'))
        })
        .expect("a cut name");
    let shown = node.accesskit_node().value().unwrap_or_default();
    assert!(shown.contains('\u{2026}'), "{shown}");
    assert!(shown.starts_with("team-a"), "{shown}");
    assert!(shown.ends_with("internal"), "{shown}");
    assert!(node.rect().right() <= 304.0, "{:?}", node.rect());
}

// derived: UXR-C1 and the mock's scope chip, `mid(c.name, 32)`: head 16, tail 15.
#[test]
fn the_scope_chip_shows_the_mocks_middle_cut() {
    let h = harness(long_fixture(UNPARSED));
    h.get_by_label("team-a-shared-se\u{2026}xample.internal");
}

// derived: UXR-C1: an EKS ARN shows its cluster name ("payments"), never the ARN, on the card and
// in the chip; the ARN is kept for the tooltip.
#[test]
fn an_arn_context_is_named_by_its_cluster_on_the_card_and_chip() {
    let h = harness(long_fixture(LONG[0]));
    assert!(h.query_all_by_label(LONG[0]).next().is_none());
    assert!(h.query_all_by_label("payments").count() >= 2);
}
