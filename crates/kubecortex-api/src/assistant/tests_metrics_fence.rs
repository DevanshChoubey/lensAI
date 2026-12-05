//! Wave 16 fence: no model-facing tool list in kubecortex-api reaches free `PromQL`. The assistant's
//! tools and the MCP server's tools are checked by name and (assistant) by schema; the names in
//! `kubecortex_llm::NEVER_MODEL_FACING` appear in neither. Provenance: `derived` from owner decision
//! 2026-12-01 in `docs/plans/wave-16.md` (the model never writes `PromQL`).

use super::tools::all_defs;
use crate::mcp::tools::McpTool;

fn names_free_promql(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("promql") || lower.contains("prometheus")
}

#[test]
fn no_assistant_tool_takes_free_promql() {
    for def in all_defs() {
        assert!(!names_free_promql(&def.name), "{}", def.name);
        assert!(
            !names_free_promql(&def.input_schema.to_string()),
            "{}: {}",
            def.name,
            def.input_schema
        );
        assert!(
            !kubecortex_llm::NEVER_MODEL_FACING.contains(&def.name.as_str()),
            "{}",
            def.name
        );
    }
}

#[test]
fn no_mcp_tool_takes_free_promql() {
    for tool in McpTool::all() {
        let name = tool.name();
        assert!(!names_free_promql(name), "{name}");
        assert!(
            !kubecortex_llm::NEVER_MODEL_FACING.contains(&name),
            "{name}"
        );
    }
}
