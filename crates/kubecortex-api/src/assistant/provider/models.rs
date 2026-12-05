//! The models endpoint: its address for each provider and the reading of its answer. KubeCortex's
//! own reader returns an empty list for a body of the wrong shape, which would show as "this
//! provider offers no models" (rule A1), so this one says the shape was wrong.

use kubecortex_llm::{ModelInfo, ProviderKind};
use serde_json::Value;

/// The models-list address under `base` (no trailing slash). Anthropic and Gemini page their
/// lists, so one full page is asked for; the other lists are not paged. Provenance: `pending`
/// (from KubeCortex's `client.rs` at the pinned rev, read 2026-11-29; not checked against the
/// vendors' documentation).
pub(super) fn models_url(kind: ProviderKind, base: &str) -> String {
    match kind {
        ProviderKind::Anthropic => format!("{base}/v1/models?limit=1000"),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => format!("{base}/models"),
        ProviderKind::Gemini => format!("{base}/v1beta/models?pageSize=1000"),
    }
}

/// Reads a models answer into a list sorted by id. `Err` carries a fixed sentence when the body
/// is not the expected shape or an entry has no id: a list with holes is never shown as whole.
pub(super) fn parse_models(
    kind: ProviderKind,
    body: &Value,
) -> Result<Vec<ModelInfo>, &'static str> {
    let entries = match kind {
        ProviderKind::Anthropic | ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            body.get("data")
        }
        ProviderKind::Gemini => body.get("models"),
    };
    let Some(entries) = entries.and_then(Value::as_array) else {
        return Err("the models list is not in the shape this provider documents");
    };
    let mut models = Vec::with_capacity(entries.len());
    for entry in entries {
        models.push(one(kind, entry).ok_or("a model in the list has no id")?);
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    Ok(models)
}

fn one(kind: ProviderKind, entry: &Value) -> Option<ModelInfo> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    match kind {
        ProviderKind::Gemini => {
            let name = text("name")?;
            let id = name.strip_prefix("models/").unwrap_or(name);
            let display = text("displayName").unwrap_or(id);
            Some(ModelInfo {
                id: id.to_owned(),
                display_name: display.to_owned(),
            })
        }
        ProviderKind::Anthropic | ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            let id = text("id")?;
            Some(ModelInfo {
                id: id.to_owned(),
                display_name: text("display_name").unwrap_or(id).to_owned(),
            })
        }
    }
}
