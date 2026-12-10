//! Provenance. Table rows: `observed`, the Kubernetes "Deprecated API Migration Guide" read as raw
//! HTML on 2026-12-09 UTC (`https://kubernetes.io/docs/reference/using-api/deprecation-guide/`),
//! sections v1.16, v1.22, v1.25, v1.26, v1.27, v1.29 and v1.32 only. Skew limits: `observed`,
//! `https://kubernetes.io/releases/version-skew-policy/` read 2026-12-10 ("kubelet must not be newer
//! than kube-apiserver"; "up to three minor versions older (kubelet < 1.25 may only be up to two)").
//! Every figure below is worked by hand from those two pages, not from the engine's output.

use super::*;
use crate::{ContextId, Freshness, ResourceKind};

fn ctx() -> ContextId {
    ContextId("c".to_owned())
}

fn release(name: &str) -> ReleaseRef {
    ReleaseRef {
        context: ctx(),
        namespace: "shop".to_owned(),
        name: name.to_owned(),
    }
}

fn object(api_version: &str, kind: &str, name: &str) -> ManifestObject {
    ManifestObject {
        api_version: api_version.to_owned(),
        kind: kind.to_owned(),
        name: name.to_owned(),
        namespace: Some("shop".to_owned()),
    }
}

fn inputs(objects: Vec<ManifestObject>, kubelets: &[(&str, Option<&str>)]) -> UpgradeInputs {
    UpgradeInputs {
        server_version: Input::read(vec!["v1.34.2+k3s1".to_owned()], Freshness::Live),
        manifests: Input::read(
            vec![ReleaseObjects {
                release: release("web"),
                revision: 3,
                objects,
            }],
            Freshness::Live,
        ),
        nodes: Input::read(
            kubelets
                .iter()
                .map(|(n, v)| NodeKubelet {
                    name: (*n).to_owned(),
                    kubelet_version: v.map(str::to_owned),
                })
                .collect(),
            Freshness::Live,
        ),
        budgets: Input::read(Vec::new(), Freshness::Live),
        api_services: Input::read(Vec::new(), Freshness::Live),
        partial: Vec::new(),
    }
}

fn v(minor: u32) -> KubeVersion {
    KubeVersion { major: 1, minor }
}

#[test]
fn versions_parse_with_build_and_prerelease_parts() {
    assert_eq!(KubeVersion::parse("v1.34.2"), Ok(v(34)));
    assert_eq!(KubeVersion::parse("1.35"), Ok(v(35)));
    assert_eq!(KubeVersion::parse("v1.31.6+k3s1"), Ok(v(31)));
    assert_eq!(KubeVersion::parse("v1.30.2-gke.100"), Ok(v(30)));
    assert_eq!(KubeVersion::parse("v1"), Err(VersionError::Shape));
    assert_eq!(KubeVersion::parse("v1.x.0"), Err(VersionError::NotNumeric));
}

#[test]
fn a_cronjob_on_batch_v1beta1_is_removed_for_a_target_from_1_25_and_not_before() {
    // Guide, v1.25: "The batch/v1beta1 API version of CronJob is no longer served as of v1.25."
    let i = inputs(vec![object("batch/v1beta1", "CronJob", "nightly")], &[]);
    let at_24 = check_upgrade(v(24), &i);
    let UpgradePart::Read(r) = &at_24.removed else {
        panic!("read")
    };
    assert_eq!(r.used.len(), 0);
    let at_25 = check_upgrade(v(25), &i);
    let UpgradePart::Read(r) = &at_25.removed else {
        panic!("read")
    };
    assert_eq!(r.used.len(), 1);
    assert_eq!(r.used[0].removed_in, 25);
    assert_eq!(r.used[0].replacement, "batch/v1");
    assert_eq!(r.not_covered, None);
}

#[test]
fn a_supported_version_of_the_same_kind_is_not_reported() {
    let i = inputs(
        vec![
            object("batch/v1", "CronJob", "nightly"),
            object("apps/v1", "Deployment", "web"),
        ],
        &[],
    );
    assert_eq!(check_upgrade(v(30), &i).removed_count(), Some(0));
}

#[test]
fn v1_32_flow_control_removal_still_counts_for_a_later_target_and_the_gap_is_named() {
    // Guide, v1.32: flowcontrol.apiserver.k8s.io/v1beta3 FlowSchema and PriorityLevelConfiguration.
    // The guide has no section after v1.32, so for target v1.35 releases 33 to 35 are not covered.
    let i = inputs(
        vec![object(
            "flowcontrol.apiserver.k8s.io/v1beta3",
            "FlowSchema",
            "fs",
        )],
        &[],
    );
    let UpgradePart::Read(r) = check_upgrade(v(35), &i).removed else {
        panic!("read")
    };
    assert_eq!(r.used.len(), 1);
    assert_eq!(r.not_covered, Some((33, 35)));
    let UpgradePart::Read(at_31) = check_upgrade(v(31), &i).removed else {
        panic!("read")
    };
    assert_eq!(at_31.used.len(), 0);
}

#[test]
fn objects_are_listed_oldest_removal_first() {
    // Removals: Ingress extensions/v1beta1 in 22, CronJob in 25, HPA v2beta2 in 26.
    let i = inputs(
        vec![
            object("autoscaling/v2beta2", "HorizontalPodAutoscaler", "h"),
            object("batch/v1beta1", "CronJob", "c"),
            object("extensions/v1beta1", "Ingress", "i"),
        ],
        &[],
    );
    let UpgradePart::Read(r) = check_upgrade(v(26), &i).removed else {
        panic!("read")
    };
    let order: Vec<u32> = r.used.iter().map(|u| u.removed_in).collect();
    assert_eq!(order, [22, 25, 26]);
}

#[test]
fn an_unread_manifest_set_is_unsupported_not_zero() {
    let mut i = inputs(Vec::new(), &[]);
    i.manifests = Input::unsupported("secrets are not listable");
    let report = check_upgrade(v(35), &i);
    assert_eq!(report.removed_count(), None);
    assert!(report.unchecked().contains(&"Removed APIs"));
}

#[test]
fn kubelets_are_judged_by_the_skew_policy() {
    // Target 1.35. 1.31 is 4 behind (limit 3): too old. 1.32 is 3 behind: ok. 1.36 is newer.
    // A kubelet below 1.25 may be only 2 behind: 1.24 against 1.27 is 3, too old; 1.24 against
    // 1.26 is 2, ok. "+k3s1" is build metadata.
    let i = inputs(
        Vec::new(),
        &[
            ("a", Some("v1.31.6+k3s1")),
            ("b", Some("v1.32.0")),
            ("c", Some("v1.36.0")),
            ("d", None),
            ("e", Some("nonsense")),
        ],
    );
    let UpgradePart::Read(rows) = check_upgrade(v(35), &i).skew else {
        panic!("read")
    };
    let verdicts: Vec<&SkewVerdict> = rows.iter().map(|r| &r.verdict).collect();
    assert_eq!(
        verdicts[0],
        &SkewVerdict::TooOld {
            behind: 4,
            allowed: 3
        }
    );
    assert_eq!(verdicts[1], &SkewVerdict::Ok { behind: 3 });
    assert_eq!(verdicts[2], &SkewVerdict::Newer { ahead: 1 });
    assert!(matches!(verdicts[3], SkewVerdict::Unsupported(_)));
    assert!(matches!(verdicts[4], SkewVerdict::Unsupported(_)));
    let old = inputs(Vec::new(), &[("o", Some("v1.24.9"))]);
    let at = |t| match check_upgrade(v(t), &old).skew {
        UpgradePart::Read(rows) => rows[0].verdict.clone(),
        UpgradePart::Unsupported(_) => panic!("read"),
    };
    assert_eq!(at(26), SkewVerdict::Ok { behind: 2 });
    assert_eq!(
        at(27),
        SkewVerdict::TooOld {
            behind: 3,
            allowed: 2
        }
    );
}

#[test]
fn a_kubelet_ahead_of_the_target_blocks_and_is_counted() {
    let i = inputs(
        Vec::new(),
        &[("c", Some("v1.36.0")), ("b", Some("v1.34.0"))],
    );
    assert_eq!(check_upgrade(v(35), &i).skew_blockers(), Some(1));
}

#[test]
fn control_planes_move_one_minor_at_a_time() {
    // Server v1.34.2: to v1.36 the steps are v1.35 then v1.36; to v1.35 one step; to v1.34 none.
    let i = inputs(Vec::new(), &[]);
    let steps = |t| match check_upgrade(v(t), &i).control_plane {
        UpgradePart::Read(c) => c.steps,
        UpgradePart::Unsupported(_) => panic!("read"),
    };
    assert_eq!(steps(36), [v(35), v(36)]);
    assert_eq!(steps(35), [v(35)]);
    assert_eq!(steps(34).len(), 0);
}

#[test]
fn blocks_add_the_three_blocking_parts_and_leave_out_unchecked_ones() {
    // 1 removed API (CronJob), 1 kubelet too old (1.31 vs 1.35), 1 budget at 0 of two budgets.
    let mut i = inputs(
        vec![object("batch/v1beta1", "CronJob", "c")],
        &[("a", Some("v1.31.0")), ("b", Some("v1.35.0"))],
    );
    let budget = |name: &str, allowed| BudgetState {
        anchor: ObjectRef {
            context: ctx(),
            namespace: None,
            kind: ResourceKind::Namespace,
            name: "shop".to_owned(),
        },
        budget: name.to_owned(),
        disruptions_allowed: allowed,
        blocked_since: None,
    };
    i.budgets = Input::read(vec![budget("x", 0), budget("y", 1)], Freshness::Live);
    let report = check_upgrade(v(35), &i);
    assert_eq!(report.blocks(), 3);
    assert_eq!(report.budgets_at_zero(), Some(1));
    i.nodes = Input::unsupported("not watched");
    let report = check_upgrade(v(35), &i);
    assert_eq!(report.blocks(), 2);
    assert!(report.unchecked().contains(&"Kubelet version skew"));
}

#[test]
fn every_table_row_is_one_of_the_guides_releases() {
    // The guide's sections: 16, 22, 25, 26, 27, 29, 32.
    for r in REMOVALS {
        assert!(
            [16, 22, 25, 26, 27, 29, 32].contains(&r.removed_in),
            "{r:?}"
        );
    }
    assert_eq!(GUIDE_COVERS_THROUGH, 32);
    // Worked count of rows from the guide's text: v1.16 has 12 (NetworkPolicy 1, DaemonSet 2,
    // Deployment 3, StatefulSet 2, ReplicaSet 3, PodSecurityPolicy 1); v1.22 has 23 (webhooks 2, CRD 1, APIService 1, TokenReview 1, access reviews 4, CSR 1, Lease 1,
    // Ingress 2, IngressClass 1, RBAC 4, PriorityClass 1, storage 4); v1.25 has 7;
    // v1.26 has 3; v1.27 has 1; v1.29 has 2; v1.32 has 2.
    let n = |m| REMOVALS.iter().filter(|r| r.removed_in == m).count();
    assert_eq!(
        [n(16), n(22), n(25), n(26), n(27), n(29), n(32)],
        [12, 23, 7, 3, 1, 2, 2]
    );
}

#[test]
fn budgets_that_allow_zero_come_first_in_the_report() {
    // derived: the Upgrade check lists what blocks a drain before what does not (coordinator
    // review of Wave 39: the "1 allow 0" badge must not sit over a first row that allows 1). Input
    // order is y (allows 1), x (allows 0), z (allows 0): x and z first, in input order, then y.
    let mut i = inputs(Vec::new(), &[("a", Some("v1.34.0"))]);
    let budget = |name: &str, allowed| BudgetState {
        anchor: ObjectRef {
            context: ctx(),
            namespace: None,
            kind: ResourceKind::Namespace,
            name: "shop".to_owned(),
        },
        budget: name.to_owned(),
        disruptions_allowed: allowed,
        blocked_since: None,
    };
    i.budgets = Input::read(
        vec![budget("y", 1), budget("x", 0), budget("z", 0)],
        Freshness::Live,
    );
    let report = check_upgrade(v(35), &i);
    let UpgradePart::Read(rows) = &report.budgets else {
        panic!("budgets were read");
    };
    let names: Vec<&str> = rows.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["x", "z", "y"]);
}
