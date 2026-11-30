//! Rebasing the user's text onto the cluster's current `resourceVersion` after a conflict
//! (rules A5, C5). Only the one `metadata.resourceVersion` line changes: nothing is merged, and
//! nothing is applied. The user reads a fresh dry run against the new version and confirms again.

use std::fmt::Write as _;

/// `text` with the `metadata.resourceVersion` line set to `version`, quoted as the API server
/// writes it. `None` when `metadata:` has no such line. Only that one line changes.
pub(crate) fn rebind_version(text: &str, version: &str) -> Option<String> {
    let mut in_metadata = false;
    let mut child_indent: Option<usize> = None;
    let mut out = String::with_capacity(text.len() + 8);
    let mut done = false;
    for piece in text.split_inclusive('\n') {
        let line = piece.trim_end_matches(['\n', '\r']);
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && !line.trim().is_empty() {
            in_metadata = line.trim_end() == "metadata:";
            child_indent = None;
        } else if in_metadata && !line.trim().is_empty() {
            let wanted = *child_indent.get_or_insert(indent);
            if !done && indent == wanted && line.trim_start().starts_with("resourceVersion:") {
                out.push_str(&" ".repeat(indent));
                let _ = write!(out, "resourceVersion: \"{version}\"");
                out.push_str(piece.get(line.len()..).unwrap_or(""));
                done = true;
                continue;
            }
        }
        out.push_str(piece);
    }
    done.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from how the API server writes an object: `resourceVersion` is a
    // quoted string directly under `metadata`; a nested `resourceVersion` (in `ownerReferences`
    // or a template) is another field and must not change.
    #[test]
    fn only_the_metadata_resource_version_line_is_rewritten() {
        let text = "kind: X\nmetadata:\n  name: a\n  resourceVersion: \"1\"\n  other:\n    resourceVersion: \"9\"\nspec:\n  resourceVersion: \"7\"\n";
        let got = rebind_version(text, "42").expect("a version line");
        assert_eq!(
            got,
            "kind: X\nmetadata:\n  name: a\n  resourceVersion: \"42\"\n  other:\n    resourceVersion: \"9\"\nspec:\n  resourceVersion: \"7\"\n"
        );
    }

    #[test]
    fn a_text_without_the_line_is_left_alone() {
        assert_eq!(rebind_version("kind: X\nmetadata:\n  name: a\n", "2"), None);
        assert_eq!(rebind_version("", "2"), None);
    }

    #[test]
    fn a_bare_version_and_crlf_endings_are_kept_in_shape() {
        let got = rebind_version("metadata:\r\n  resourceVersion: 5\r\n", "6").expect("found");
        assert_eq!(got, "metadata:\r\n  resourceVersion: \"6\"\r\n");
    }
}
