//! Reading the text the user edited: is it YAML, is it still the same object, which version was it
//! opened at. Shared by every backend (rule C5). Input is untrusted (rule D5): the size is
//! bounded before parsing and `serde_yaml` limits nesting.

use kubecortex_core::{ApplyCheck, ObjectRef, OwnerKind};
use serde_yaml::Value;

/// The largest text accepted. The API server refuses requests over about 3 MiB (etcd's limit is
/// 1.5 MiB per object), so a larger text cannot be applied and is not worth parsing.
pub(crate) const MAX_YAML_BYTES: usize = 3 * 1024 * 1024;

const HELM_RELEASE: &str = "meta.helm.sh/release-name";

fn invalid(line: Option<u32>, message: impl Into<String>) -> ApplyCheck {
    ApplyCheck::Invalid {
        line,
        message: message.into(),
    }
}

/// Parses one YAML document that is a mapping. A parse error carries the line to mark.
pub(crate) fn parse(text: &str) -> Result<Value, ApplyCheck> {
    if text.len() > MAX_YAML_BYTES {
        return Err(invalid(
            None,
            format!(
                "the text is larger than {} MiB, which the API server refuses",
                MAX_YAML_BYTES / (1024 * 1024)
            ),
        ));
    }
    if text.trim().is_empty() {
        return Err(invalid(None, "the text is empty"));
    }
    match serde_yaml::from_str::<Value>(text) {
        Ok(value @ Value::Mapping(_)) => Ok(value),
        Ok(_) => Err(invalid(
            Some(1),
            "the document must be a mapping (an object)",
        )),
        Err(error) => {
            let message = error.to_string();
            let line = error_line(&message).or_else(|| {
                error
                    .location()
                    .and_then(|at| u32::try_from(at.line()).ok())
            });
            Err(invalid(line, plain(&message)))
        }
    }
}

/// The line a parse error is about. For a construct left open (a `[` or `{` never closed, a
/// quote never ended) libyaml's message says "while parsing a flow sequence at line 9 column 14":
/// the line where it was opened is the one to fix, not the line where the parser gave up.
fn error_line(message: &str) -> Option<u32> {
    let context = message.find(" while ")?;
    line_after(message.get(context..)?, "at line ")
}

fn line_after(text: &str, marker: &str) -> Option<u32> {
    let start = text.find(marker)?.checked_add(marker.len())?;
    let digits: String = text
        .get(start..)?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// libyaml's complaint in plainer words, for the cases people meet most (a `[`, a `{` or a quote
/// left open); any other message is kept, without its position.
fn plain(message: &str) -> String {
    let says =
        |context: &str, problem: &str| message.contains(context) && message.contains(problem);
    if says(
        "while parsing a flow sequence",
        "did not find expected ',' or ']'",
    ) {
        "a list opened with [ is never closed".to_owned()
    } else if says(
        "while parsing a flow mapping",
        "did not find expected ',' or '}'",
    ) {
        "a map opened with { is never closed".to_owned()
    } else if says(
        "while scanning a quoted scalar",
        "found unexpected end of stream",
    ) {
        "a quoted string is never closed".to_owned()
    } else {
        strip_location(message)
    }
}

/// The message without the trailing " at line N column M" that `serde_yaml` adds, because the
/// line is shown on its own.
fn strip_location(message: &str) -> String {
    let head = message.split(", while ").next().unwrap_or(message);
    let head = match head.rfind(" at line ") {
        Some(at) => head.get(..at).unwrap_or(head),
        None => head,
    };
    head.to_owned()
}

/// A string field of a mapping.
pub(crate) fn text<'a>(map: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut at = map;
    for key in path {
        at = at.get(*key)?;
    }
    at.as_str()
}

/// `metadata.resourceVersion` as text. A version the user stripped the quotes from is a YAML
/// number; it is still the same version.
pub(crate) fn resource_version(doc: &Value) -> Option<String> {
    let version = doc.get("metadata")?.get("resourceVersion")?;
    let text = match version {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Null
        | Value::Bool(_)
        | Value::Sequence(_)
        | Value::Mapping(_)
        | Value::Tagged(_) => {
            return None;
        }
    };
    (!text.is_empty()).then_some(text)
}

/// The 1-based line of the first `key:` at the nesting `path` names, for marking an error.
pub(crate) fn key_line(text: &str, path: &[&str]) -> Option<u32> {
    let mut depth = 0usize;
    let mut indent_floor = 0usize;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len().saturating_sub(trimmed.len());
        let key = path.get(depth)?;
        let hit = trimmed
            .strip_prefix(key)
            .is_some_and(|rest| rest.starts_with(':'));
        if hit && (depth == 0 && indent == 0 || depth > 0 && indent > indent_floor) {
            if depth.saturating_add(1) == path.len() {
                return u32::try_from(index.saturating_add(1)).ok();
            }
            depth = depth.saturating_add(1);
            indent_floor = indent;
        }
    }
    None
}

/// Whether `edited` still names the object being edited: `apiVersion`, `kind`, name and
/// namespace. Every kind the app edits is a built-in one, so the `apiVersion` is the kind's own.
pub(crate) fn identity(edited: &Value, text: &str, target: &ObjectRef) -> Result<(), ApplyCheck> {
    let expected_api = target.kind.api_version();
    let wrong = |path: &[&str], found: Option<&str>, expected: &str| {
        let what = path.join(".");
        let at =
            key_line(text, path).or_else(|| path.first().and_then(|top| key_line(text, &[*top])));
        let found = found.map_or_else(|| "missing".to_owned(), |f| format!("{f:?}"));
        invalid(
            at,
            format!(
                "{what} is {found}, but this editor was opened for {expected:?}; a changed \
                 identity is never applied (it would create or replace another object)"
            ),
        )
    };
    let api = text_of(edited, &["apiVersion"]);
    if api != Some(expected_api) {
        return Err(wrong(&["apiVersion"], api, expected_api));
    }
    let kind = text_of(edited, &["kind"]);
    if kind != Some(target.kind.as_str()) {
        return Err(wrong(&["kind"], kind, target.kind.as_str()));
    }
    let name = text_of(edited, &["metadata", "name"]);
    if name != Some(target.name.as_str()) {
        return Err(wrong(&["metadata", "name"], name, &target.name));
    }
    let namespace = text_of(edited, &["metadata", "namespace"]);
    if namespace != target.namespace.as_deref() {
        let expected = target.namespace.as_deref().unwrap_or("no namespace");
        return Err(wrong(&["metadata", "namespace"], namespace, expected));
    }
    Ok(())
}

fn text_of<'a>(doc: &'a Value, path: &[&str]) -> Option<&'a str> {
    text(doc, path)
}

/// What manages the object, from the live document: a Helm release, then controllers.
pub(crate) fn owners(live: &Value) -> Vec<(OwnerKind, String)> {
    let mut found = Vec::new();
    if let Some(release) = live
        .get("metadata")
        .and_then(|m| m.get("annotations"))
        .and_then(|a| a.get(HELM_RELEASE))
        .and_then(Value::as_str)
    {
        found.push((OwnerKind::Helm, release.to_owned()));
    }
    let references = live
        .get("metadata")
        .and_then(|m| m.get("ownerReferences"))
        .and_then(Value::as_sequence);
    for reference in references.into_iter().flatten() {
        let controller = reference.get("controller").and_then(Value::as_bool) == Some(true);
        let kind = reference.get("kind").and_then(Value::as_str);
        let name = reference.get("name").and_then(Value::as_str);
        if let (true, Some(kind), Some(name)) = (controller, kind, name) {
            found.push((OwnerKind::Controller, format!("{kind}/{name}")));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, ResourceKind};

    fn deployment() -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: Some("payments".into()),
            kind: ResourceKind::Deployment,
            name: "payments-gateway".into(),
        }
    }

    /// The mock's YAML up to its `spec:` block, with `replicas: [3` on line 9 (the mock's
    /// "not valid YAML" state).
    const MOCK_INVALID: &str = "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: \
        payments-gateway\n  namespace: payments\n  labels:\n    app: payments-gateway\nspec:\n  \
        replicas: [3\n  template:\n    spec:\n      containers:\n        - name: gateway\n          \
        image: registry.example.com/payments-gateway:7.0.0\n";

    #[test]
    fn an_unclosed_list_is_marked_on_the_line_that_opened_it() {
        // provenance: observed in design/mock/index.html SCREENS.yaml, state "invalid": "Line 9:
        // a list opened with [ is never closed" for `  replicas: [3`, which is line 9 of the
        // mock's document (apiVersion is line 1, spec: line 8).
        let Err(ApplyCheck::Invalid { line, message }) = parse(MOCK_INVALID) else {
            panic!("the mock's text must not parse");
        };
        assert_eq!(line, Some(9));
        assert!(!message.contains(" at line "), "{message}");
        // The mock's own words, not libyaml's "did not find expected ',' or ']'".
        assert_eq!(message, "a list opened with [ is never closed");
    }

    #[test]
    fn an_open_map_or_quote_is_said_plainly_too() {
        // derived: the same wording as the mock's list case ("a list opened with [ is never
        // closed"), for the other two constructs a person leaves open; the line is where it opened.
        let Err(ApplyCheck::Invalid { line, message }) = parse("a: 1\nb: {c: 1\n") else {
            panic!("an open map must not parse");
        };
        assert_eq!(
            (line, message.as_str()),
            (Some(2), "a map opened with { is never closed")
        );
        let Err(ApplyCheck::Invalid { line, message }) = parse("a: 1\nb: \"text\n") else {
            panic!("an open quote must not parse");
        };
        assert_eq!(
            (line, message.as_str()),
            (Some(2), "a quoted string is never closed")
        );
    }

    #[test]
    fn empty_scalar_and_oversized_text_are_invalid_without_a_line_to_blame() {
        // provenance: derived from the engine plan (docs/plans/wave-5.md): a parse error is
        // `Invalid` and nothing is sent; a text with no document, a scalar document, or one over
        // the API server's request limit cannot be an object.
        assert!(matches!(
            parse("  \n"),
            Err(ApplyCheck::Invalid { line: None, .. })
        ));
        assert!(matches!(
            parse("just text"),
            Err(ApplyCheck::Invalid { line: Some(1), .. })
        ));
        let huge = "a: ".to_owned() + &"x".repeat(MAX_YAML_BYTES);
        assert!(matches!(
            parse(&huge),
            Err(ApplyCheck::Invalid { line: None, .. })
        ));
    }

    #[test]
    fn a_changed_identity_is_invalid_and_points_at_the_field() {
        // provenance: derived from docs/plans/wave-5.md step 0 (Edit YAML, point 3): apiVersion,
        // kind, name and namespace must equal the target's; a changed identity is Invalid.
        let target = deployment();
        let ok = MOCK_INVALID.replace("[3", "3");
        let doc = parse(&ok).unwrap();
        assert_eq!(identity(&doc, &ok, &target), Ok(()));
        let renamed = ok.replace(
            "name: payments-gateway\n  namespace",
            "name: other\n  namespace",
        );
        let doc = parse(&renamed).unwrap();
        let Err(ApplyCheck::Invalid { line, message }) = identity(&doc, &renamed, &target) else {
            panic!("a rename must be refused");
        };
        assert_eq!(line, Some(4));
        assert!(message.contains("metadata.name"), "{message}");
        let moved = ok.replace("namespace: payments", "namespace: other");
        let doc = parse(&moved).unwrap();
        assert!(matches!(
            identity(&doc, &moved, &target),
            Err(ApplyCheck::Invalid { line: Some(5), .. })
        ));
        let kind = ok.replace("kind: Deployment", "kind: StatefulSet");
        let doc = parse(&kind).unwrap();
        assert!(matches!(
            identity(&doc, &kind, &target),
            Err(ApplyCheck::Invalid { line: Some(2), .. })
        ));
        let api = ok.replace("apps/v1", "apps/v1beta1");
        let doc = parse(&api).unwrap();
        assert!(matches!(
            identity(&doc, &api, &target),
            Err(ApplyCheck::Invalid { line: Some(1), .. })
        ));
    }

    #[test]
    fn a_resource_version_is_the_same_with_or_without_quotes() {
        // provenance: derived from the YAML 1.2 core schema: `884213` is an integer and
        // `"884213"` a string; both name the same Kubernetes resourceVersion (an opaque string).
        let quoted = parse("metadata:\n  resourceVersion: \"884213\"\n").unwrap();
        let bare = parse("metadata:\n  resourceVersion: 884213\n").unwrap();
        assert_eq!(resource_version(&quoted).as_deref(), Some("884213"));
        assert_eq!(resource_version(&bare).as_deref(), Some("884213"));
        let gone = parse("metadata:\n  name: x\n").unwrap();
        assert_eq!(resource_version(&gone), None);
    }

    #[test]
    fn owners_come_from_the_helm_annotation_and_controller_references() {
        // provenance: derived from the Helm docs (the `meta.helm.sh/release-name` annotation is
        // set on every object a release installs, read 2026-11-29) and the Kubernetes API
        // reference for ownerReferences (`controller: true` marks the managing controller).
        let doc = parse(
            "metadata:\n  annotations:\n    meta.helm.sh/release-name: payments-gateway\n  \
             ownerReferences:\n    - kind: ReplicaSet\n      name: rs-1\n      controller: true\n    \
             - kind: Other\n      name: o\n",
        )
        .unwrap();
        assert_eq!(
            owners(&doc),
            vec![
                (OwnerKind::Helm, "payments-gateway".to_owned()),
                (OwnerKind::Controller, "ReplicaSet/rs-1".to_owned()),
            ]
        );
    }
}
