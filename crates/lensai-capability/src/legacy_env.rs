//! Environment variables renamed from srelens. The `LENSAI_*` name wins when it is set; the
//! old `SRELENS_*` name is still read when it is not, so existing setups keep working.

use std::ffi::OsString;

/// The value of `name`, or of `legacy` when `name` is unset. `lookup` reads a variable: the
/// process environment in the app, a map in tests.
pub fn lookup_with_legacy(
    lookup: impl Fn(&str) -> Option<OsString>,
    name: &str,
    legacy: &str,
) -> Option<OsString> {
    lookup(name).or_else(|| lookup(legacy))
}

/// [`lookup_with_legacy`] over the process environment.
pub fn env_with_legacy(name: &str, legacy: &str) -> Option<OsString> {
    lookup_with_legacy(|key| std::env::var_os(key), name, legacy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn the_lensai_name_wins_over_the_old_one() {
        let both = env(&[("LENSAI_X", "new"), ("SRELENS_X", "old")]);
        assert_eq!(
            lookup_with_legacy(both, "LENSAI_X", "SRELENS_X"),
            Some("new".into())
        );
    }

    #[test]
    fn the_old_name_is_read_when_the_new_one_is_unset() {
        let old_only = env(&[("SRELENS_X", "old")]);
        assert_eq!(
            lookup_with_legacy(old_only, "LENSAI_X", "SRELENS_X"),
            Some("old".into())
        );
    }

    #[test]
    fn neither_name_set_is_none() {
        let none = env(&[]);
        assert_eq!(lookup_with_legacy(none, "LENSAI_X", "SRELENS_X"), None);
    }
}
