//! How a context is named on screen (rule C5: the UI derives nothing, it draws what it is given).
//!
//! A kubeconfig context name is often a machine name: `aws eks update-kubeconfig` writes the
//! cluster's whole ARN, GKE writes `gke_<project>_<location>_<cluster>`. [`ContextDisplay`] holds
//! the short name to show, a secondary line (where the cluster runs), the badge letters and a
//! colour slot, all worked out here from the name. A name this module does not recognise is shown
//! as written (rule A1: a guess is never shown). The full name is always kept for a tooltip.

use serde::{Deserialize, Serialize};

/// How many colour slots [`ContextDisplay::color_slot`] ranges over.
pub const COLOR_SLOTS: usize = 8;

/// A context's on-screen name, worked out from its kubeconfig name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextDisplay {
    /// The name to show: the user's alias, else the cluster name inside a cloud form, else the
    /// kubeconfig name as written.
    pub name: String,
    /// Where it runs (a region, a location and project, a resource group), when the name says.
    pub secondary: Option<String>,
    /// The kubeconfig name as written, for tooltips and the context switcher.
    pub full: String,
    /// The one or two letters for the badge.
    pub initials: String,
    /// The colour slot the name prefers, below [`COLOR_SLOTS`]. See [`assign_color_slots`].
    pub color_slot: u8,
}

/// What a recognised form yields.
struct Parsed {
    name: String,
    secondary: String,
}

impl ContextDisplay {
    /// The display of the context named `id`. `alias` is the user's own name for it; when set and
    /// not blank it wins as the name. The secondary line still comes from `id`.
    pub fn of(id: &str, alias: Option<&str>) -> Self {
        let parsed = parse(id);
        let alias = alias.map(str::trim).filter(|a| !a.is_empty());
        let (derived, secondary) = match parsed {
            Some(Parsed { name, secondary }) => (name, Some(secondary)),
            None => (id.to_owned(), None),
        };
        let name = alias.map_or(derived, str::to_owned);
        let seed = format!("{name}\u{1f}{}", secondary.as_deref().unwrap_or(""));
        Self {
            initials: initials(&name),
            color_slot: slot_of(&seed),
            name,
            secondary,
            full: id.to_owned(),
        }
    }
}

/// The badge letters: the first letter of the first two words of `name` (`staging-eu` is `SE`),
/// or the first two letters of a one-word name. Upper case.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let letters: String = match words.as_slice() {
        [] => String::new(),
        [only] => only.chars().take(2).collect(),
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    };
    letters.to_uppercase()
}

/// Colour slots for `displays`, in order: each context gets the slot its name prefers, and moves
/// to the next free slot while an earlier context holds it, so up to [`COLOR_SLOTS`] contexts
/// never share one. Deterministic: the same list gives the same slots.
pub fn assign_color_slots(displays: &[ContextDisplay]) -> Vec<u8> {
    let mut taken = [false; COLOR_SLOTS];
    let mut out = Vec::with_capacity(displays.len());
    for display in displays {
        let start = usize::from(display.color_slot) % COLOR_SLOTS;
        let mut slot = start;
        for step in 0..COLOR_SLOTS {
            let candidate = (start + step) % COLOR_SLOTS;
            if taken.get(candidate) == Some(&false) {
                slot = candidate;
                break;
            }
        }
        if let Some(flag) = taken.get_mut(slot) {
            *flag = true;
        }
        out.push(u8::try_from(slot).unwrap_or(0));
    }
    out
}

fn slot_of(seed: &str) -> u8 {
    let slot = fnv1a(seed.as_bytes()) % u32::try_from(COLOR_SLOTS).unwrap_or(1);
    u8::try_from(slot).unwrap_or(0)
}

/// FNV-1a, 32 bit (offset basis 2166136261, prime 16777619): stable on every platform.
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}

fn parse(id: &str) -> Option<Parsed> {
    eks_arn(id)
        .or_else(|| eksctl(id))
        .or_else(|| gke(id))
        .or_else(|| aks_resource_id(id))
}

/// `arn:<partition>:eks:<region>:<account>:cluster/<name>`.
fn eks_arn(id: &str) -> Option<Parsed> {
    let mut parts = id.splitn(6, ':');
    let (arn, partition, service, region, account, resource) = (
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    );
    let name = resource.strip_prefix("cluster/")?;
    let valid = arn == "arn"
        && service == "eks"
        && !partition.is_empty()
        && !region.is_empty()
        && !account.is_empty()
        && !name.is_empty()
        && !name.contains(['/', ':']);
    valid.then(|| Parsed {
        name: name.to_owned(),
        secondary: region.to_owned(),
    })
}

/// eksctl's `<user>@<cluster>.<region>.eksctl.io`.
fn eksctl(id: &str) -> Option<Parsed> {
    let (_, host) = id.rsplit_once('@')?;
    let rest = host.strip_suffix(".eksctl.io")?;
    let (cluster, region) = rest.rsplit_once('.')?;
    (!cluster.is_empty() && !region.is_empty() && !cluster.contains('.')).then(|| Parsed {
        name: cluster.to_owned(),
        secondary: region.to_owned(),
    })
}

/// GKE's `gke_<project>_<location>_<cluster>`. Project ids, locations and cluster names cannot
/// contain `_`, so exactly four parts split cleanly.
fn gke(id: &str) -> Option<Parsed> {
    let rest = id.strip_prefix("gke_")?;
    let parts: Vec<&str> = rest.split('_').collect();
    match parts.as_slice() {
        [project, location, cluster]
            if !project.is_empty() && !location.is_empty() && !cluster.is_empty() =>
        {
            Some(Parsed {
                name: (*cluster).to_owned(),
                secondary: format!("{location}, {project}"),
            })
        }
        _ => None,
    }
}

/// An Azure resource id for a managed cluster:
/// `/subscriptions/<id>/resourceGroups/<group>/providers/Microsoft.ContainerService/managedClusters/<name>`.
/// Segment names are case-insensitive in Azure.
fn aks_resource_id(id: &str) -> Option<Parsed> {
    let parts: Vec<&str> = id.strip_prefix('/')?.split('/').collect();
    match parts.as_slice() {
        [subs, sub, groups, group, providers, provider, kind, name]
            if subs.eq_ignore_ascii_case("subscriptions")
                && groups.eq_ignore_ascii_case("resourceGroups")
                && providers.eq_ignore_ascii_case("providers")
                && provider.eq_ignore_ascii_case("Microsoft.ContainerService")
                && kind.eq_ignore_ascii_case("managedClusters")
                && !sub.is_empty()
                && !group.is_empty()
                && !name.is_empty() =>
        {
            Some(Parsed {
                name: (*name).to_owned(),
                secondary: (*group).to_owned(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_eks_arn_shows_the_cluster_name_and_the_region() {
        // derived: AWS ARN format `arn:partition:service:region:account-id:resource-type/name`
        // (docs.aws.amazon.com/IAM/latest/UserGuide/reference-arns.html, read 2026-11-29); EKS
        // clusters are `cluster/<name>`. 111122223333 is AWS's documentation account id.
        let d = ContextDisplay::of(
            "arn:aws:eks:eu-west-1:111122223333:cluster/staging-eu",
            None,
        );
        assert_eq!(d.name, "staging-eu");
        assert_eq!(d.secondary.as_deref(), Some("eu-west-1"));
        assert_eq!(
            d.full,
            "arn:aws:eks:eu-west-1:111122223333:cluster/staging-eu"
        );
        assert_eq!(d.initials, "SE");
    }

    #[test]
    fn other_aws_partitions_parse_the_same_way() {
        // derived: the ARN format names the partition as `aws`, `aws-cn` or `aws-us-gov`.
        let d = ContextDisplay::of("arn:aws-cn:eks:cn-north-1:111122223333:cluster/lab", None);
        assert_eq!(
            (d.name.as_str(), d.secondary.as_deref()),
            ("lab", Some("cn-north-1"))
        );
        let d = ContextDisplay::of(
            "arn:aws-us-gov:eks:us-gov-west-1:111122223333:cluster/ops-east",
            None,
        );
        assert_eq!(d.name, "ops-east");
    }

    #[test]
    fn an_arn_that_is_not_an_eks_cluster_is_shown_as_written() {
        // derived: only `eks` + `cluster/<name>` is the cluster form; anything else is not
        // guessed at (rule A1).
        for id in [
            "arn:aws:iam::111122223333:role/admin",
            "arn:aws:eks:eu-west-1:111122223333:nodegroup/staging-eu/ng/abc",
            "arn:aws:eks:eu-west-1:111122223333:cluster/",
            "arn:aws:eks:eu-west-1:111122223333:cluster/a/b",
            "arn:aws:eks::111122223333:cluster/x",
        ] {
            let d = ContextDisplay::of(id, None);
            assert_eq!(d.name, id, "{id}");
            assert_eq!(d.secondary, None, "{id}");
        }
    }

    #[test]
    fn an_eksctl_context_shows_the_cluster_and_region() {
        // derived: eksctl names contexts `<iam identity>@<cluster>.<region>.eksctl.io`
        // (eksctl.io docs, "kubeconfig", read 2026-11-29). The identity may itself hold an `@`.
        let d = ContextDisplay::of("dev@example.com@payments.us-west-2.eksctl.io", None);
        assert_eq!(d.name, "payments");
        assert_eq!(d.secondary.as_deref(), Some("us-west-2"));
        assert_eq!(
            ContextDisplay::of("x@y.eksctl.io", None).name,
            "x@y.eksctl.io"
        );
    }

    #[test]
    fn a_gke_context_shows_the_cluster_with_location_and_project() {
        // derived: `gcloud container clusters get-credentials` writes
        // `gke_PROJECT_LOCATION_CLUSTER` (cloud.google.com/kubernetes-engine/docs, read
        // 2026-11-29). Project ids, locations and cluster names hold no underscore.
        let d = ContextDisplay::of("gke_demo-project_europe-west1-b_edge-lab", None);
        assert_eq!(d.name, "edge-lab");
        assert_eq!(d.secondary.as_deref(), Some("europe-west1-b, demo-project"));
        assert_eq!(d.initials, "EL");
        // Five parts is not the form.
        assert_eq!(ContextDisplay::of("gke_a_b_c_d", None).name, "gke_a_b_c_d");
    }

    #[test]
    fn an_aks_resource_id_shows_the_cluster_and_resource_group() {
        // derived: an Azure resource id is `/subscriptions/{id}/resourceGroups/{group}/
        // providers/{provider}/{type}/{name}`; segment names are case-insensitive
        // (learn.microsoft.com, "Azure resource IDs", read 2026-11-29).
        let d = ContextDisplay::of(
            "/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups/rg-demo/providers/Microsoft.ContainerService/managedClusters/aks-demo",
            None,
        );
        assert_eq!(d.name, "aks-demo");
        assert_eq!(d.secondary.as_deref(), Some("rg-demo"));
    }

    #[test]
    fn a_plain_name_is_shown_as_written() {
        // derived: no cloud form, so nothing to unwrap (rule A1).
        let d = ContextDisplay::of("kind-dev", None);
        assert_eq!(d.name, "kind-dev");
        assert_eq!(d.secondary, None);
        assert_eq!(d.full, "kind-dev");
    }

    #[test]
    fn an_alias_wins_and_a_blank_alias_does_not() {
        // derived: the brief: a user-set alias wins; the full name is kept for the tooltip.
        let arn = "arn:aws:eks:eu-west-1:111122223333:cluster/staging-eu";
        let d = ContextDisplay::of(arn, Some("  Staging EU  "));
        assert_eq!(d.name, "Staging EU");
        assert_eq!(d.initials, "SE");
        assert_eq!(d.full, arn);
        assert_eq!(d.secondary.as_deref(), Some("eu-west-1"));
        assert_eq!(ContextDisplay::of(arn, Some("   ")).name, "staging-eu");
    }

    #[test]
    fn initials_take_two_words_or_two_letters() {
        // derived: the mock's `short` values: KD, SE, PP, EL; one word takes two letters.
        assert_eq!(initials("kind-dev"), "KD");
        assert_eq!(initials("prod-payments"), "PP");
        assert_eq!(initials("minikube"), "MI");
        assert_eq!(initials("a"), "A");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn fnv1a_matches_the_published_vectors() {
        // observed: FNV-1a 32-bit test vectors from the FNV reference page
        // (isthe.com/chongo/tech/comp/fnv, read 2026-11-29): "" = 0x811c9dc5, "a" = 0xe40c292c,
        // "foobar" = 0xbf9cf968.
        assert_eq!(fnv1a(b""), 0x811c_9dc5);
        assert_eq!(fnv1a(b"a"), 0xe40c_292c);
        assert_eq!(fnv1a(b"foobar"), 0xbf9c_f968);
    }

    #[test]
    fn the_slot_depends_on_name_and_place_and_stays_in_range() {
        // derived: slot = FNV-1a(name, 0x1f, secondary) mod 8; same input, same slot (rule A7),
        // and the place is part of the seed so two clusters of one name apart differ in seed.
        let a = ContextDisplay::of("arn:aws:eks:eu-west-1:111122223333:cluster/app", None);
        let again = ContextDisplay::of("arn:aws:eks:eu-west-1:111122223333:cluster/app", None);
        assert_eq!(a, again);
        let seed = String::from("app\u{1f}eu-west-1");
        assert_eq!(u32::from(a.color_slot), fnv1a(seed.as_bytes()) % 8);
    }

    #[test]
    fn assigned_slots_are_distinct_for_up_to_eight_contexts() {
        // derived: the rule in `assign_color_slots`: a taken slot moves to the next free one, so
        // eight contexts that all prefer slot 3 take 3,4,5,6,7,0,1,2 in order.
        let mut d = ContextDisplay::of("x", None);
        d.color_slot = 3;
        let slots = assign_color_slots(&vec![d; COLOR_SLOTS]);
        assert_eq!(slots, vec![3, 4, 5, 6, 7, 0, 1, 2]);
        // A ninth has no free slot and shares its preferred one.
        let mut d = ContextDisplay::of("x", None);
        d.color_slot = 3;
        assert_eq!(assign_color_slots(&vec![d; 9]).last(), Some(&3));
    }
}
