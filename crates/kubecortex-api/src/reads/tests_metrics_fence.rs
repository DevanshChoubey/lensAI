//! Wave 16 fence: no AI-facing tool list in kubecortex-api reaches free `PromQL`. The MCP server's
//! tools and the reads' names are checked by name; the names in `NEVER_MODEL_FACING` appear in
//! neither. Provenance: `derived` from owner decision 2026-12-01 in `docs/plans/wave-16.md` (a
//! model never writes `PromQL`). Wave 31 removed the in-app assistant and its schema half of this
//! test; the list below moved here from the removed `kubecortex-llm` crate.

use super::tools::ReadTool;
use crate::mcp::tools::McpTool;

/// Tools an AI tool is never offered (owner decision 2026-12-01, `docs/plans/wave-16.md`):
/// metrics are asked for by a named query from a closed enum, never by `PromQL` a model wrote.
/// `k8s.prometheusQuery` takes free `PromQL`.
const NEVER_MODEL_FACING: &[&str] = &["k8s.prometheusQuery"];

fn names_free_promql(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("promql") || lower.contains("prometheus")
}

#[test]
fn no_read_takes_free_promql() {
    for tool in ReadTool::ALL {
        let name = tool.name();
        assert!(!names_free_promql(name), "{name}");
        assert!(!names_free_promql(tool.description()), "{name}");
        assert!(!NEVER_MODEL_FACING.contains(&name), "{name}");
    }
}

#[test]
fn no_mcp_tool_takes_free_promql() {
    for tool in McpTool::all() {
        let name = tool.name();
        assert!(!names_free_promql(name), "{name}");
        assert!(!NEVER_MODEL_FACING.contains(&name), "{name}");
    }
}
