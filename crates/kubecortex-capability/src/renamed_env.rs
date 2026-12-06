//! The `KUBECORTEX_*` environment variables. Before the rename to KubeCortex AI they were
//! `LENSAI_*`; the old name is read only when the new one is unset, so a setup that still exports
//! it keeps working.

use std::ffi::OsString;

/// The prefix of every variable the app reads.
pub const PREFIX: &str = "KUBECORTEX_";
/// The prefix the same variables had before the rename. Read only as a fallback.
pub const LEGACY_PREFIX: &str = "LENSAI_";

/// The name `name` had before the rename: `KUBECORTEX_X` is `LENSAI_X`. `None` for a name that
/// does not start with [`PREFIX`].
pub fn legacy_name(name: &str) -> Option<String> {
    name.strip_prefix(PREFIX)
        .map(|rest| format!("{LEGACY_PREFIX}{rest}"))
}

/// `name` from the process environment, else its pre-rename name.
pub fn var_os(name: &str) -> Option<OsString> {
    var_os_with(name, |key| std::env::var_os(key))
}

/// [`var_os`] as text; a value that is not Unicode counts as unset, as `std::env::var` has it.
pub fn var(name: &str) -> Option<String> {
    var_os(name).and_then(|value| value.into_string().ok())
}

/// `name` from `lookup`, else its pre-rename name from `lookup`. A set new name wins, even when
/// it is empty; the old name is read only when the new one is unset.
pub fn var_os_with(name: &str, lookup: impl Fn(&str) -> Option<OsString>) -> Option<OsString> {
    lookup(name).or_else(|| legacy_name(name).and_then(|old| lookup(&old)))
}

#[cfg(test)]
mod tests {
    // Each test: old environment variables (`LENSAI_*`) are still read as a fallback when the
    // new ones are unset.
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn only_the_old_variable_set_is_read() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
        let lookup = env(&[("LENSAI_CACHE_DIR", "/srv/old-cache")]);
        assert_eq!(
            var_os_with("KUBECORTEX_CACHE_DIR", lookup),
            Some(OsString::from("/srv/old-cache"))
        );
    }

    #[test]
    fn with_both_set_the_new_one_wins() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
        let lookup = env(&[
            ("KUBECORTEX_TIMEOUT_SECS", "60"),
            ("LENSAI_TIMEOUT_SECS", "30"),
        ]);
        assert_eq!(
            var_os_with("KUBECORTEX_TIMEOUT_SECS", lookup),
            Some(OsString::from("60"))
        );
    }

    #[test]
    fn a_new_variable_set_empty_still_wins() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
        let lookup = env(&[("KUBECORTEX_SKILLS_DIR", ""), ("LENSAI_SKILLS_DIR", "/old")]);
        assert_eq!(
            var_os_with("KUBECORTEX_SKILLS_DIR", lookup),
            Some(OsString::new())
        );
    }

    #[test]
    fn with_neither_set_there_is_nothing() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
        assert_eq!(var_os_with("KUBECORTEX_MCP_TOKEN", env(&[])), None);
    }

    #[test]
    fn only_kubecortex_names_have_an_old_name() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
        assert_eq!(
            legacy_name("KUBECORTEX_MCP_TOKEN").as_deref(),
            Some("LENSAI_MCP_TOKEN")
        );
        assert_eq!(legacy_name("KUBECONFIG"), None);
        let lookup = env(&[("LENSAI_KUBECONFIG", "/x")]);
        assert_eq!(var_os_with("KUBECONFIG", lookup), None);
    }
}
