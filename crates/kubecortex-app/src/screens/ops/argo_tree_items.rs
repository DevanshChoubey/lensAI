//! Wave 30: the Tree's items and its Filters column (`w29Visible`, `W29_TG` and `w29Facets` in
//! `design/mock/index.html`): each declared or owned object with its kind, sync and health
//! values; the counts of each value among the items that pass the other groups' picks; and which
//! objects stay drawn (those that pass, and the ones above them, faint).

use crate::theme::Palette;
use egui::{Align, Label, Layout, RichText, Sense, Ui};
use std::collections::{BTreeMap, BTreeSet};

/// A filter group of the Tree (the mock's `W29_TG`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TreeFacet {
    /// The object's kind.
    Kind,
    /// Its Argo CD sync. An owned object has none, so it is not counted here.
    Sync,
    /// Its health, as shown.
    Health,
}

impl TreeFacet {
    /// Every group, in the column's order.
    pub(super) const ALL: [Self; 3] = [Self::Kind, Self::Sync, Self::Health];

    /// The group's heading.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Kind => "Kind",
            Self::Sync => "Sync",
            Self::Health => "Health",
        }
    }
}

/// The picks, by group.
pub(crate) type TreePicks = BTreeMap<TreeFacet, BTreeSet<String>>;

/// One object of the tree, for the filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TreeItem {
    /// Its key.
    pub(super) key: String,
    /// Its parent's key (the root's is `app`).
    pub(super) parent: String,
    /// Kind and health, as the filters group them.
    pub(super) kind: String,
    /// The Argo CD sync of a declared object ("No sync status" when it has none); `None` for an
    /// owned object, which has no sync of its own.
    pub(super) sync: Option<String>,
    pub(super) health: String,
}

impl TreeItem {
    /// The item's value in `facet`; `None` when the facet does not apply to it.
    fn value(&self, facet: TreeFacet) -> Option<&str> {
        match facet {
            TreeFacet::Kind => Some(&self.kind),
            TreeFacet::Sync => self.sync.as_deref(),
            TreeFacet::Health => Some(&self.health),
        }
    }

    /// Whether the item passes every group's picks except `skip` (an empty group passes all).
    /// An item without a value in a picked group does not pass it.
    fn passes(&self, picks: &TreePicks, skip: Option<TreeFacet>) -> bool {
        picks.iter().all(|(facet, set)| {
            Some(*facet) == skip
                || set.is_empty()
                || self.value(*facet).is_some_and(|v| set.contains(v))
        })
    }
}

/// The counts of each value of `facet` among the items that pass the other groups' picks, in
/// order of the values (the mock's `w29Facets`: counts follow the other picks).
pub(super) fn counts(
    items: &[TreeItem],
    picks: &TreePicks,
    facet: TreeFacet,
) -> Vec<(String, usize)> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for value in items.iter().filter_map(|i| i.value(facet)) {
        out.entry(value.to_owned()).or_insert(0);
    }
    for item in items.iter().filter(|i| i.passes(picks, Some(facet))) {
        if let Some(n) = item.value(facet).and_then(|v| out.get_mut(v)) {
            *n = n.saturating_add(1);
        }
    }
    out.into_iter().collect()
}

/// What stays drawn: the keys of the items that pass, and of every item above one (`kept`);
/// the kept items that do not pass themselves are drawn faint (`dim`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Visible {
    pub(super) kept: BTreeSet<String>,
    pub(super) dim: BTreeSet<String>,
}

/// The mock's `w29Visible` over `items`.
pub(super) fn visible(items: &[TreeItem], picks: &TreePicks) -> Visible {
    let by_key: BTreeMap<&str, &TreeItem> = items.iter().map(|i| (i.key.as_str(), i)).collect();
    let pass: BTreeSet<&str> = items
        .iter()
        .filter(|i| i.passes(picks, None))
        .map(|i| i.key.as_str())
        .collect();
    let mut kept = BTreeSet::new();
    for key in &pass {
        let mut at = by_key.get(key).copied();
        // Bounded by the number of items: a loop of parents ends.
        for _ in 0..=items.len() {
            let Some(item) = at else { break };
            if !kept.insert(item.key.clone()) {
                break;
            }
            at = by_key.get(item.parent.as_str()).copied();
        }
    }
    let dim = kept
        .iter()
        .filter(|k| !pass.contains(k.as_str()))
        .cloned()
        .collect();
    Visible { kept, dim }
}

/// The Filters column: a heading with Clear, then each group's values, each count at the
/// column's right edge (the mock's `.w29f .c`).
pub(super) fn column(
    ui: &mut Ui,
    ctx: &crate::shell::ContentCtx<'_>,
    items: &[TreeItem],
    picks: &mut TreePicks,
) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Filters").strong().color(p.ink_2));
        if picks.values().any(|v| !v.is_empty()) && ui.small_button("Clear").clicked() {
            picks.clear();
        }
    });
    for facet in TreeFacet::ALL {
        ui.add_space(6.0);
        ui.label(RichText::new(facet.label()).size(11.0).color(p.ink_3));
        for (value, n) in counts(items, picks, facet) {
            let on = picks.get(&facet).is_some_and(|s| s.contains(&value));
            if value_row(ui, &p, (&value, n), on) {
                let set = picks.entry(facet).or_default();
                if on {
                    set.remove(&value);
                } else {
                    set.insert(value);
                }
            }
        }
    }
}

/// One value of a group: its box, its words and its count at the right edge. The box is named
/// "value (n)" for a screen reader and the words and the count take the click too. True when
/// it was clicked.
fn value_row(ui: &mut Ui, p: &Palette, (value, n): (&str, usize), on: bool) -> bool {
    ui.horizontal(|ui| {
        let boxed = crate::tick::tick_bare(ui, p, on, &format!("{value} ({n})"));
        let words = ui.add(Label::new(RichText::new(value).color(p.ink)).sense(Sense::click()));
        let count = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    Label::new(RichText::new(n.to_string()).color(p.ink_3)).sense(Sense::click()),
                )
            })
            .inner;
        boxed || words.clicked() || count.clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the mock's `w29Visible` and `w29Facets`
    //! (`design/mock/index.html`, owner approved 2026-12-06): a group's counts are over the items
    //! passing the other groups' picks; an item stays when it passes or something under it does,
    //! and a kept item that does not pass is faint. The expected sets are worked by hand.
    use super::*;

    fn item(key: &str, parent: &str, kind: &str, sync: &str, health: &str) -> TreeItem {
        TreeItem {
            key: key.to_owned(),
            parent: parent.to_owned(),
            kind: kind.to_owned(),
            sync: Some(sync.to_owned()),
            health: health.to_owned(),
        }
    }

    /// An owned object: no sync of its own (`None`), so no Sync value.
    fn owned(key: &str, parent: &str, kind: &str, health: &str) -> TreeItem {
        TreeItem {
            sync: None,
            ..item(key, parent, kind, "", health)
        }
    }

    fn items() -> Vec<TreeItem> {
        vec![
            item("dep", "app", "Deployment", "OutOfSync", "Progressing"),
            owned("rs", "dep", "ReplicaSet", "Progressing"),
            owned("pod", "rs", "Pod", "Degraded"),
            item("svc", "app", "Service", "Synced", "Healthy"),
        ]
    }

    fn picks(facet: TreeFacet, values: &[&str]) -> TreePicks {
        BTreeMap::from([(facet, values.iter().map(|v| (*v).to_owned()).collect())])
    }

    #[test]
    fn counts_follow_the_other_groups_picks() {
        // Health = Degraded picked: Kind counts only the pod (Pod 1, others 0); Health's own
        // counts ignore its pick (Degraded 1, Healthy 1, Progressing 2).
        let p = picks(TreeFacet::Health, &["Degraded"]);
        let kinds = counts(&items(), &p, TreeFacet::Kind);
        assert_eq!(
            kinds,
            vec![
                ("Deployment".to_owned(), 0),
                ("Pod".to_owned(), 1),
                ("ReplicaSet".to_owned(), 0),
                ("Service".to_owned(), 0),
            ]
        );
        let health = counts(&items(), &p, TreeFacet::Health);
        assert_eq!(
            health,
            vec![
                ("Degraded".to_owned(), 1),
                ("Healthy".to_owned(), 1),
                ("Progressing".to_owned(), 2),
            ]
        );
    }

    #[test]
    fn a_match_keeps_what_is_above_it_faint() {
        // The pod passes; rs and dep stay, faint; svc goes.
        let v = visible(&items(), &picks(TreeFacet::Health, &["Degraded"]));
        let kept: Vec<&str> = v.kept.iter().map(String::as_str).collect();
        assert_eq!(kept, vec!["dep", "pod", "rs"]);
        let dim: Vec<&str> = v.dim.iter().map(String::as_str).collect();
        assert_eq!(dim, vec!["dep", "rs"]);
    }

    #[test]
    fn owned_objects_have_no_sync_value_so_the_sync_group_lists_only_argo_values() {
        // Derived: the declared Deployment is OutOfSync and the Service Synced; the two owned
        // objects carry no sync, so they add no value and no count (no "Owned" entry).
        let sync = counts(&items(), &TreePicks::new(), TreeFacet::Sync);
        assert_eq!(
            sync,
            vec![("OutOfSync".to_owned(), 1), ("Synced".to_owned(), 1)]
        );
    }

    #[test]
    fn an_owned_object_does_not_pass_a_sync_pick() {
        // Sync = OutOfSync keeps the Deployment alone; the owned ReplicaSet and Pod (no sync)
        // do not pass, and nothing under the Deployment is picked, so nothing is faint.
        let v = visible(&items(), &picks(TreeFacet::Sync, &["OutOfSync"]));
        let kept: Vec<&str> = v.kept.iter().map(String::as_str).collect();
        assert_eq!(kept, vec!["dep"]);
        assert!(v.dim.is_empty());
    }

    #[test]
    fn no_pick_keeps_everything_and_dims_nothing() {
        let v = visible(&items(), &TreePicks::new());
        assert_eq!(v.kept.len(), 4);
        assert!(v.dim.is_empty());
    }
}
