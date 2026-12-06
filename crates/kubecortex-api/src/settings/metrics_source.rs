//! `[metrics_source."<context>"]` in `settings.toml` (Wave 16 phase 1): each context's metrics
//! source when it is not Auto. A context missing from the table is Auto.
//!
//! ```toml
//! [metrics_source."staging-eu"]
//! mode = "in_cluster"          # or "off"
//! namespace = "monitoring"
//! service = "kube-prom-prometheus"
//! port = 9090
//! transport = "service_proxy"  # or "port_forward", the user's one-click choice
//! ```
//!
//! An entry this build cannot read is a [`SettingsIssue`] and the context stays on Auto (rule A1:
//! never a guess). The spellings are part of the file format and never change.

use kubecortex_core::{MetricsSource, MetricsTransport, SettingsIssue};
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item, Table, value};

/// The table's name.
pub(super) const TABLE: &str = "metrics_source";

fn transport_key(transport: MetricsTransport) -> &'static str {
    match transport {
        MetricsTransport::ServiceProxy => "service_proxy",
        MetricsTransport::PortForward => "port_forward",
    }
}

fn transport_from(text: &str) -> Option<MetricsTransport> {
    [
        MetricsTransport::ServiceProxy,
        MetricsTransport::PortForward,
    ]
    .into_iter()
    .find(|t| transport_key(*t) == text)
}

fn entry(item: &Item) -> Option<MetricsSource> {
    let table = item.as_table_like()?;
    let text = |key: &str| table.get(key).and_then(Item::as_str);
    match text("mode")? {
        "auto" => Some(MetricsSource::Auto),
        "off" => Some(MetricsSource::Off),
        "in_cluster" => Some(MetricsSource::InCluster {
            namespace: text("namespace").filter(|n| !n.is_empty())?.to_owned(),
            service: text("service").filter(|n| !n.is_empty())?.to_owned(),
            port: table
                .get("port")
                .and_then(Item::as_integer)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p != 0)?,
            transport: transport_from(text("transport")?)?,
        }),
        _ => None,
    }
}

/// Every readable entry; an unreadable one is an issue and left out (Auto).
pub(super) fn read(
    doc: &DocumentMut,
    issues: &mut Vec<SettingsIssue>,
) -> BTreeMap<String, MetricsSource> {
    let mut out = BTreeMap::new();
    let Some(table) = doc.get(TABLE).and_then(Item::as_table_like) else {
        return out;
    };
    for (context, item) in table.iter() {
        match entry(item) {
            Some(MetricsSource::Auto) => {}
            Some(source) => {
                out.insert(context.to_owned(), source);
            }
            None => issues.push(SettingsIssue::UnknownValue {
                key: format!("{TABLE}.{context}"),
                value: item.to_string().trim().to_owned(),
            }),
        }
    }
    out
}

fn item_for(source: &MetricsSource) -> Option<Item> {
    let mut table = Table::new();
    match source {
        MetricsSource::Auto => return None,
        MetricsSource::Off => {
            table.insert("mode", value("off"));
        }
        MetricsSource::InCluster {
            namespace,
            service,
            port,
            transport,
        } => {
            table.insert("mode", value("in_cluster"));
            table.insert("namespace", value(namespace.as_str()));
            table.insert("service", value(service.as_str()));
            table.insert("port", value(i64::from(*port)));
            table.insert("transport", value(transport_key(*transport)));
        }
    }
    Some(Item::Table(table))
}

/// Writes the entries that changed; an entry back on Auto is removed.
pub(super) fn write(
    doc: &mut DocumentMut,
    old: &BTreeMap<String, MetricsSource>,
    new: &BTreeMap<String, MetricsSource>,
) -> Result<(), String> {
    if old == new {
        return Ok(());
    }
    if doc.get(TABLE).is_none() {
        let mut table = Table::new();
        table.set_implicit(true);
        doc.insert(TABLE, Item::Table(table));
    }
    let table = doc
        .get_mut(TABLE)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| format!("{TABLE} in settings.toml is not a table, so it was not changed"))?;
    let contexts: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for context in contexts {
        let (before, after) = (old.get(context), new.get(context));
        if before == after {
            continue;
        }
        match after.and_then(item_for) {
            Some(item) => {
                table.insert(context, item);
            }
            None => {
                table.remove(context);
            }
        }
    }
    Ok(())
}
