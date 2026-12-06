//! Which namespaces the user chose to see, and which of them one request to a cluster covers.

use serde::{Deserialize, Serialize};

/// Which namespaces the app shows.
///
/// Holds every namespace, one, or a [`NamespaceSet`] of two to ten. An empty choice does not
/// exist: taking the last namespace out gives [`NamespaceScope::All`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NamespaceScope {
    /// Every namespace the user may list.
    All,
    /// One namespace.
    One(String),
    /// Two to ten namespaces.
    Several(NamespaceSet),
}

/// What one request to a cluster covers. The API server lists every namespace or one, so a
/// backend is never asked for several: `kubecortex-api` asks once per namespace and merges.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReadScope {
    /// Every namespace the user may list.
    All,
    /// One namespace.
    One(String),
}

/// Two to ten different namespaces, in the order they were chosen.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct NamespaceSet(Vec<String>);

/// Why some names do not make a scope of several namespaces.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScopeError {
    /// Fewer than two names.
    #[error("several namespaces need at least two names, got {0}")]
    TooFew(usize),
    /// More than [`NamespaceScope::MAX`] names.
    #[error("at most {max} namespaces at once, got {0}", max = NamespaceScope::MAX)]
    TooMany(usize),
    /// A name that is there twice.
    #[error("namespace {0} is named twice")]
    Duplicate(String),
}

impl NamespaceSet {
    /// The names, in the order they were chosen.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.0
    }
}

impl TryFrom<Vec<String>> for NamespaceSet {
    type Error = ScopeError;

    fn try_from(names: Vec<String>) -> Result<Self, ScopeError> {
        if names.len() < 2 {
            return Err(ScopeError::TooFew(names.len()));
        }
        if names.len() > NamespaceScope::MAX {
            return Err(ScopeError::TooMany(names.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for name in &names {
            if !seen.insert(name) {
                return Err(ScopeError::Duplicate(name.clone()));
            }
        }
        Ok(Self(names))
    }
}

impl From<NamespaceSet> for Vec<String> {
    fn from(set: NamespaceSet) -> Self {
        set.0
    }
}

impl NamespaceScope {
    /// The most namespaces that can be in scope by name: each is its own set of watches on the
    /// API server.
    pub const MAX: usize = 10;

    /// The scope of these namespaces: none is [`NamespaceScope::All`].
    ///
    /// # Errors
    ///
    /// [`ScopeError`] when a name is there twice or there are more than [`NamespaceScope::MAX`].
    pub fn of(names: Vec<String>) -> Result<Self, ScopeError> {
        if names.is_empty() {
            return Ok(Self::All);
        }
        if let [name] = names.as_slice() {
            return Ok(Self::One(name.clone()));
        }
        NamespaceSet::try_from(names).map(Self::Several)
    }

    /// The namespaces chosen by name, in the order they were chosen; none for
    /// [`NamespaceScope::All`].
    #[must_use]
    pub fn names(&self) -> &[String] {
        match self {
            Self::All => &[],
            Self::One(name) => std::slice::from_ref(name),
            Self::Several(set) => set.names(),
        }
    }

    /// Whether objects of `namespace` are in scope.
    #[must_use]
    pub fn covers(&self, namespace: &str) -> bool {
        match self {
            Self::All => true,
            Self::One(_) | Self::Several(_) => self.names().iter().any(|n| n == namespace),
        }
    }

    /// Whether rows of more than one namespace can be in a list, so it must say which.
    #[must_use]
    pub fn spans_namespaces(&self) -> bool {
        match self {
            Self::All | Self::Several(_) => true,
            Self::One(_) => false,
        }
    }

    /// Whether only some namespaces were asked for, so a list is not the whole cluster.
    #[must_use]
    pub fn is_narrowed(&self) -> bool {
        match self {
            Self::All => false,
            Self::One(_) | Self::Several(_) => true,
        }
    }

    /// Whether [`NamespaceScope::MAX`] namespaces are in scope.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.names().len() >= Self::MAX
    }

    /// This scope with `namespace` as the last of its names; unchanged when it is already one.
    ///
    /// # Errors
    ///
    /// [`ScopeError::TooMany`] when the scope is full.
    pub fn with(&self, namespace: &str) -> Result<Self, ScopeError> {
        let mut names = self.names().to_vec();
        if names.iter().any(|n| n == namespace) {
            return Ok(self.clone());
        }
        names.push(namespace.to_owned());
        Self::of(names)
    }

    /// This scope without `namespace`. Without its last name it is [`NamespaceScope::All`].
    #[must_use]
    pub fn without(&self, namespace: &str) -> Self {
        let mut names = self.names().to_vec();
        names.retain(|n| n != namespace);
        // Fewer names of a valid scope are a valid scope.
        Self::of(names).unwrap_or_else(|_| self.clone())
    }

    /// The requests that cover this scope: one for everything, or one per namespace.
    #[must_use]
    pub fn reads(&self) -> Vec<ReadScope> {
        match self {
            Self::All => vec![ReadScope::All],
            Self::One(_) | Self::Several(_) => {
                self.names().iter().cloned().map(ReadScope::One).collect()
            }
        }
    }
}

impl From<ReadScope> for NamespaceScope {
    fn from(read: ReadScope) -> Self {
        match read {
            ReadScope::All => Self::All,
            ReadScope::One(name) => Self::One(name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("team-{i}")).collect()
    }

    // provenance: observed: the serde_json text of the enum before Wave 23 (externally tagged).
    #[test]
    fn a_scope_saved_before_wave_23_still_loads() {
        let load = |s: &str| serde_json::from_str::<NamespaceScope>(s).expect("loads");
        assert_eq!(load(r#""All""#), NamespaceScope::All);
        assert_eq!(
            load(r#"{"One":"shop"}"#),
            NamespaceScope::One("shop".into())
        );
        let several = NamespaceScope::of(names(3)).expect("three");
        let text = serde_json::to_string(&several).expect("saves");
        assert_eq!(text, r#"{"Several":["team-0","team-1","team-2"]}"#);
        assert_eq!(load(&text), several);
    }

    // provenance: derived from NOTES "Wave 23" Z7 (ten at most) and the task (no empty set, no
    // duplicates, a stable order).
    #[test]
    fn several_is_two_to_ten_different_names() {
        let set = NamespaceSet::try_from;
        assert_eq!(set(names(0)), Err(ScopeError::TooFew(0)));
        assert_eq!(set(names(1)), Err(ScopeError::TooFew(1)));
        assert_eq!(set(names(11)), Err(ScopeError::TooMany(11)));
        assert!(set(names(2)).is_ok() && set(names(10)).is_ok());
        let twice = vec!["shop".to_owned(), "shop".to_owned()];
        assert_eq!(set(twice), Err(ScopeError::Duplicate("shop".into())));
        for bad in [
            r#"{"Several":[]}"#,
            r#"{"Several":["a"]}"#,
            r#"{"Several":["a","a"]}"#,
        ] {
            assert!(
                serde_json::from_str::<NamespaceScope>(bad).is_err(),
                "{bad}"
            );
        }
    }

    // provenance: derived from NOTES "Wave 23" Z1, Z7 and Z8.
    #[test]
    fn adding_and_removing_keeps_the_order_and_the_limit() {
        let one = NamespaceScope::All.with("shop").expect("one");
        assert_eq!(one, NamespaceScope::One("shop".into()));
        let two = one.with("api").expect("two");
        assert_eq!(two.names(), ["shop", "api"]);
        assert_eq!(two.with("shop"), Ok(two.clone()));
        assert_eq!(two.without("shop"), NamespaceScope::One("api".into()));
        assert_eq!(two.without("other"), two);
        assert_eq!(one.without("shop"), NamespaceScope::All);
        let full = NamespaceScope::of(names(10)).expect("ten");
        assert!(full.is_full() && !two.is_full());
        assert_eq!(full.with("more"), Err(ScopeError::TooMany(11)));
        assert_eq!(full.with("team-3"), Ok(full.clone()));
    }

    // provenance: derived: the API server lists all namespaces or one.
    #[test]
    fn several_namespaces_are_one_request_each_and_never_the_whole_cluster() {
        let two = NamespaceScope::of(vec!["b".into(), "a".into()]).expect("two");
        assert_eq!(
            two.reads(),
            [ReadScope::One("b".into()), ReadScope::One("a".into())]
        );
        assert_eq!(NamespaceScope::All.reads(), [ReadScope::All]);
        assert!(two.covers("a") && !two.covers("c") && two.spans_namespaces());
    }

    // provenance: derived from rule A1: "none found" is never said of a namespace that did not
    // answer, and leaving every namespace out must not read as the whole cluster.
    #[test]
    fn only_the_namespaces_that_answered_are_spoken_for() {
        use crate::{NamespacePart, PartState, ResultScope};
        let asked = NamespaceScope::of(vec!["a".into(), "b".into()]).expect("two");
        let part = |namespace: &str, state| NamespacePart {
            namespace: namespace.to_owned(),
            state,
        };
        let answered = PartState::Answered {
            freshness: crate::Freshness::Live,
            missing: Vec::new(),
        };
        let one = ResultScope::Namespaces {
            parts: vec![part("a", answered), part("b", PartState::Connecting)],
        };
        assert_eq!(one.answered_of(&asked), NamespaceScope::One("a".into()));
        let none = ResultScope::Namespaces {
            parts: vec![
                part("a", PartState::Connecting),
                part("b", PartState::Connecting),
            ],
        };
        assert_eq!(none.answered_of(&asked), asked);
        assert_eq!(ResultScope::Complete.answered_of(&asked), asked);
    }
}
