//! The Wave 6 bindings, kept apart so the main table stays under its size limit. They are read
//! with the others through [`super::all`]. Both are rows of the mock's keyboard map
//! (`["H","Helm"]` and `["T","Topology"]` in its Go-to list).

use super::{Action, Binding, Group, Scope};
use crate::shell::NavItem;
use egui::{Key, Modifiers};

/// `H` opens Helm releases and `T` opens Topology.
pub(super) const BINDINGS: &[Binding] = &[
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::H,
        Action::Go(NavItem::HelmReleases),
        "H",
        "Helm",
    ),
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::T,
        Action::Go(NavItem::Topology),
        "T",
        "Topology",
    ),
];
