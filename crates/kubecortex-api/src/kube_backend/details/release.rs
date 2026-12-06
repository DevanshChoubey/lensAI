//! What Helm stores of a release (Wave 25). A release is no Kubernetes object: Helm keeps each
//! revision in a Secret, and only the parts named here are read out of it, never the values, the
//! templates or the manifest (rule D7).

use super::text::{SectionExt, fact, pairs, rest, section, text};
use super::{obj, parse_time, str_of, user_pairs};
use crate::kube_backend::helm::has_userinfo;
use kubecortex_core::{DetailsFact, DetailsPart, DetailsValue, ObjectDetails};
use kubecortex_kube::k8s_openapi::serde_json::Value;

/// A release's sections: `info` is Helm's own record of the revision, `chart` the chart's
/// `Chart.yaml`, and `labels` those of the Secret named `stored_in`.
pub(crate) fn build(info: &Value, chart: &Value, labels: &Value, stored_in: &str) -> ObjectDetails {
    let (info, chart) = (screened(info), screened(chart));
    let mut not_set = Vec::new();
    let mut sections = Vec::new();
    let shown = ["annotations", "dependencies"];
    let facts = rest(&chart, &shown);
    let title = str_of(&chart, "name").unwrap_or_default().to_owned();
    sections.push(section("Chart", title, vec![DetailsPart::Facts(facts)]).opened());
    let dependencies: Vec<DetailsFact> = super::items(&chart, "dependencies")
        .iter()
        .map(|d| {
            let name = str_of(d, "name").unwrap_or_default();
            let lines = rest(d, &["name"])
                .into_iter()
                .flat_map(|f| f.lines.into_iter().map(move |line| (f.label.clone(), line)))
                .map(|(label, line)| match line {
                    DetailsValue::Text(value) => text(format!("{label}: {value}")),
                    other @ (DetailsValue::Status { .. }
                    | DetailsValue::Time(_)
                    | DetailsValue::Ref { .. }
                    | DetailsValue::Withheld { .. }
                    | DetailsValue::Unset(_)
                    | DetailsValue::Unknown { .. }) => other,
                });
            fact(name, lines.collect())
        })
        .collect();
    for (title, found, unset) in [
        ("Chart dependencies", dependencies, "chart dependencies"),
        (
            "Chart annotations",
            pairs(obj(&chart, "annotations"), false),
            "chart annotations",
        ),
        ("Labels", pairs(labels, false), "labels"),
    ] {
        match user_pairs(title, found) {
            Some(section) if title == "Labels" => sections.push(section.opened()),
            Some(section) => sections.push(section),
            None => not_set.push(unset.to_owned()),
        }
    }
    let mut facts = Vec::new();
    for (label, key) in [
        ("First deployed", "first_deployed"),
        ("Last deployed", "last_deployed"),
        ("Deleted", "deleted"),
    ] {
        // Helm writes the year 1 for "never".
        if let Some(written) =
            str_of(&info, key).filter(|t| !t.is_empty() && !t.starts_with("0001"))
        {
            let time = parse_time(written).map_or_else(|| text(written), DetailsValue::Time);
            facts.push(fact(label, vec![time]));
        }
    }
    if let Some(words) = str_of(&info, "description").filter(|d| !d.is_empty()) {
        facts.push(fact("Description", vec![text(words)]));
    }
    facts.push(fact("Stored in", vec![text(format!("Secret {stored_in}"))]));
    sections.push(section("Object", "", vec![DetailsPart::Facts(facts)]));
    ObjectDetails { sections, not_set }
}

/// `value` with every text that holds a URL with a password replaced.
fn screened(value: &Value) -> Value {
    match value {
        Value::String(text) if has_userinfo(text) => {
            Value::String("not shown: it can hold a password".to_owned())
        }
        Value::Array(list) => Value::Array(list.iter().map(screened).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, inner)| (key.clone(), screened(inner)))
                .collect(),
        ),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value.clone(),
    }
}
