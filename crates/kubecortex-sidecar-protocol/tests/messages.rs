//! Real lines of each kind, as each side writes them. Lines starting with `#`
//! explain the ones below them. (Upstream also validated every line against the
//! committed schema with `jsonschema`, which is not in the offline cache here;
//! those tests were left out, see docs/plans/imported-backend.md.)

use kubecortex_sidecar_protocol::{MethodSpec, METHODS};
use serde_json::Value;
use std::path::PathBuf;

/// `(line number, message)` for every message in a fixture file.
fn messages(side: &str, file: &str) -> Vec<(usize, Value)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/messages")
        .join(side)
        .join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|(n, line)| {
            let message = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("{side}/{file}:{}: not JSON: {e}", n + 1));
            (n + 1, message)
        })
        .collect()
}

#[test]
fn the_fixtures_show_every_method_and_both_kinds_of_answer() {
    for side in ["host", "sidecar"] {
        let sends = |spec: &MethodSpec| match side {
            "host" => spec.direction.from_host(),
            _ => spec.direction.from_sidecar(),
        };
        let valid = messages(side, "valid.jsonl");
        let named: Vec<&str> = valid
            .iter()
            .filter_map(|(_, m)| m["method"].as_str())
            .collect();
        for spec in METHODS.iter().filter(|spec| sends(spec)) {
            assert!(
                named.contains(&spec.name),
                "{side}/valid.jsonl has no {}",
                spec.name
            );
        }
        let answers = valid.iter().filter(|(_, m)| m.get("method").is_none());
        let (results, errors): (Vec<_>, Vec<_>) =
            answers.partition(|(_, m)| m.get("result").is_some());
        assert!(
            !results.is_empty() && !errors.is_empty(),
            "{side}/valid.jsonl lacks a result or an error answer"
        );
    }
}
