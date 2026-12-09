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
//!
//! [metrics_source."prod-eu"]
//! mode = "external"            # Wave 36: an address the user typed
//! url = "https://prom-eu.example.com/workspaces/ws-01/"
//! auth = "sigv4"               # "none", "bearer", "basic" or "sigv4"
//! user = "metrics-reader"      # basic only
//! region = "eu-west-1"         # sigv4 only
//! aws_profile = "metrics-reader"       # sigv4: a named profile, or
//! aws_access_key_id = "EXAMPLEKEYID"   # sigv4: keys (the secret is in the keychain)
//! ```
//!
//! Tokens, passwords and secret keys are never written here (rule D7).
//!
//! An entry this build cannot read is a [`SettingsIssue`] and the context stays on Auto (rule A1:
//! never a guess). The spellings are part of the file format and never change.

use kubecortex_core::{
    AwsCredentials, ExternalAuth, ExternalPrometheus, MetricsSource, MetricsTransport,
    SettingsIssue,
};
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item, Table, value};

/// The table's name.
pub(super) const TABLE: &str = "metrics_source";

fn transport_key(transport: MetricsTransport) -> &'static str {
    match transport {
        MetricsTransport::ServiceProxy => "service_proxy",
        MetricsTransport::PortForward => "port_forward",
        MetricsTransport::External => "external",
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

fn external_entry(table: &dyn toml_edit::TableLike) -> Option<ExternalPrometheus> {
    let text = |key: &str| table.get(key).and_then(Item::as_str);
    let url = text("url").filter(|u| crate::external::validate_url(u).is_ok())?;
    let nonempty = |key: &str| text(key).filter(|v| !v.is_empty()).map(str::to_owned);
    let auth = match text("auth")? {
        "none" => ExternalAuth::None,
        "bearer" => ExternalAuth::Bearer,
        "basic" => ExternalAuth::Basic {
            user: nonempty("user")?,
        },
        "sigv4" => ExternalAuth::SigV4 {
            region: nonempty("region")?,
            credentials: match (nonempty("aws_profile"), nonempty("aws_access_key_id")) {
                (Some(name), None) => AwsCredentials::Profile { name },
                (None, Some(access_key_id)) => AwsCredentials::Keys { access_key_id },
                (Some(_), Some(_)) | (None, None) => return None,
            },
        },
        _ => return None,
    };
    Some(ExternalPrometheus {
        url: url.to_owned(),
        auth,
    })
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
        "external" => external_entry(table).map(MetricsSource::External),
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
        MetricsSource::External(external) => {
            table.insert("mode", value("external"));
            table.insert("url", value(external.url.as_str()));
            table.insert("auth", value(external.auth.kind()));
            match &external.auth {
                ExternalAuth::None | ExternalAuth::Bearer => {}
                ExternalAuth::Basic { user } => {
                    table.insert("user", value(user.as_str()));
                }
                ExternalAuth::SigV4 {
                    region,
                    credentials,
                } => {
                    table.insert("region", value(region.as_str()));
                    match credentials {
                        AwsCredentials::Profile { name } => {
                            table.insert("aws_profile", value(name.as_str()));
                        }
                        AwsCredentials::Keys { access_key_id } => {
                            table.insert("aws_access_key_id", value(access_key_id.as_str()));
                        }
                    }
                }
            }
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
