//! What an object points at, and whether it is there (Wave 37, survey feature 2; closes IR-5).
//!
//! One extractor ([`extract`]) and one mapping from an API answer to [`Presence`] serve both the
//! pane's "References" section (one `get` per target, by name) and the Problems inputs
//! ([`cluster_references`], one list per kind). A refused read is `Unknown`, never `Missing`
//! (rule A1). Secrets are read as metadata only: the server sends no `data` (rule D7).
//! Provenance for which fields name a target: the Kubernetes API reference for `PodSpec` and
//! `Ingress`, read 2026-12-09 (see `docs/plans/wave-37.md`, K1).

use super::kube_error::{CallError, call};
use crate::backend::BoxFuture;
use futures::StreamExt;
use futures::stream;
use kubecortex_core::sre::{Presence, ReferenceCheck, ReferenceKind};
use kubecortex_core::{
    ContextId, DetailsPart, DetailsSection, DetailsValue, ObjectRef, QueryError, QueryErrorKind,
    QueryResult, ReadScope, ResourceKind, ResultScope, Target, Tone,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::NamespaceResourceScope;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, Pod, Secret, Service, ServiceAccount,
};
use kubecortex_kube::k8s_openapi::api::networking::v1::Ingress;
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client, Resource};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::sync::Arc;

/// How many targets are looked up at once.
const AT_ONCE: usize = 8;
/// How many objects one page of a list holds.
const PAGE: u32 = 500;

/// One place an object points at another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RefUse {
    /// The kind pointed at.
    pub(crate) kind: ReferenceKind,
    /// Its name, in the referrer's namespace.
    pub(crate) name: String,
    /// How it is used, in words: `env from`, `volume config`, `TLS for shop.example.com`.
    pub(crate) used_as: String,
    /// The object says it may be absent (`optional: true`): a missing one is not broken.
    pub(crate) optional: bool,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn optional(value: &Value) -> bool {
    value.get("optional").and_then(Value::as_bool) == Some(true)
}

fn push(out: &mut Vec<RefUse>, kind: ReferenceKind, name: Option<&str>, used: String, opt: bool) {
    if let Some(name) = name {
        out.push(RefUse {
            kind,
            name: name.to_owned(),
            used_as: used,
            optional: opt,
        });
    }
}

/// A source with a `name` (a `ConfigMap` or Secret reference) in one of the two kinds.
fn named_source(out: &mut Vec<RefUse>, source: &Value, used: &str) {
    for (key, kind) in [
        ("configMapRef", ReferenceKind::ConfigMap),
        ("configMap", ReferenceKind::ConfigMap),
    ] {
        if let Some(r) = source.get(key) {
            push(out, kind, text(r, "name"), used.to_owned(), optional(r));
        }
    }
    for key in ["secretRef", "secret"] {
        if let Some(r) = source.get(key) {
            let name = text(r, "name").or_else(|| text(r, "secretName"));
            push(
                out,
                ReferenceKind::Secret,
                name,
                used.to_owned(),
                optional(r),
            );
        }
    }
}

fn container_refs(container: &Value, out: &mut Vec<RefUse>) {
    for source in list(container, "envFrom") {
        named_source(out, source, "env from");
    }
    for var in list(container, "env") {
        let Some(from) = var.get("valueFrom") else {
            continue;
        };
        let var_name = text(var, "name").unwrap_or("?");
        let used = format!("env {var_name}");
        for (key, kind) in [
            ("configMapKeyRef", ReferenceKind::ConfigMap),
            ("secretKeyRef", ReferenceKind::Secret),
        ] {
            if let Some(r) = from.get(key) {
                push(out, kind, text(r, "name"), used.clone(), optional(r));
            }
        }
    }
}

/// The references of a pod spec.
fn pod_spec_refs(spec: &Value, out: &mut Vec<RefUse>) {
    push(
        out,
        ReferenceKind::ServiceAccount,
        text(spec, "serviceAccountName").or_else(|| text(spec, "serviceAccount")),
        "pod service account".to_owned(),
        false,
    );
    for pull in list(spec, "imagePullSecrets") {
        push(
            out,
            ReferenceKind::Secret,
            text(pull, "name"),
            "image pull".to_owned(),
            false,
        );
    }
    for volume in list(spec, "volumes") {
        let vol = text(volume, "name").unwrap_or("?");
        named_source(out, volume, &format!("volume {vol}"));
        for source in list(volume.get("projected").unwrap_or(&Value::Null), "sources") {
            named_source(out, source, &format!("volume {vol}"));
        }
    }
    for kind in ["containers", "initContainers", "ephemeralContainers"] {
        for container in list(spec, kind) {
            container_refs(container, out);
        }
    }
}

fn ingress_refs(object: &Value, out: &mut Vec<RefUse>) {
    let spec = object.get("spec").unwrap_or(&Value::Null);
    let service = |backend: &Value| {
        backend
            .get("service")
            .and_then(|s| text(s, "name"))
            .map(str::to_owned)
    };
    if let Some(name) = spec.get("defaultBackend").and_then(service) {
        push(
            out,
            ReferenceKind::Service,
            Some(&name),
            "default backend".to_owned(),
            false,
        );
    }
    for rule in list(spec, "rules") {
        let host = text(rule, "host").unwrap_or("any host");
        let paths = rule.get("http").map_or(&[][..], |http| list(http, "paths"));
        for path in paths {
            let at = text(path, "path").unwrap_or("/");
            if let Some(name) = path.get("backend").and_then(service) {
                let used = format!("backend for {host} {at}");
                push(out, ReferenceKind::Service, Some(&name), used, false);
            }
        }
    }
    for tls in list(spec, "tls") {
        let hosts: Vec<&str> = list(tls, "hosts")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let used = if hosts.is_empty() {
            "TLS".to_owned()
        } else {
            format!("TLS for {}", hosts.join(", "))
        };
        push(
            out,
            ReferenceKind::Secret,
            text(tls, "secretName"),
            used,
            false,
        );
    }
}

/// Everything `object` (of `kind`) points at, sorted and without repeats. A kind that makes no
/// pods and is no Ingress points at nothing this wave checks.
pub(crate) fn extract(kind: ResourceKind, object: &Value) -> Vec<RefUse> {
    let spec = object.get("spec").unwrap_or(&Value::Null);
    let template = |s: &Value| {
        s.get("template")
            .and_then(|t| t.get("spec"))
            .unwrap_or(&Value::Null)
            .clone()
    };
    let mut out = Vec::new();
    match kind {
        ResourceKind::Pod => pod_spec_refs(spec, &mut out),
        ResourceKind::Deployment
        | ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job => pod_spec_refs(&template(spec), &mut out),
        ResourceKind::CronJob => {
            let job = spec
                .get("jobTemplate")
                .and_then(|j| j.get("spec"))
                .unwrap_or(&Value::Null);
            pod_spec_refs(&template(job), &mut out);
        }
        ResourceKind::Ingress => ingress_refs(object, &mut out),
        ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Node
        | ResourceKind::Service
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => {}
    }
    out.sort();
    out.dedup();
    out
}

/// Whether the pane shows a References section for this kind.
pub(crate) fn has_references(kind: ResourceKind) -> bool {
    matches!(
        kind,
        ResourceKind::Pod
            | ResourceKind::Deployment
            | ResourceKind::StatefulSet
            | ResourceKind::DaemonSet
            | ResourceKind::Ingress
    )
}

/// What an API failure says about a target: 404 means it is not there; anything else (403, a
/// timeout, a 5xx) means nobody knows. Never `Missing` for a refusal (rule A1).
pub(super) fn presence_of(error: &CallError) -> Presence {
    match error.status_code() {
        Some(404) => Presence::Missing,
        Some(403) => Presence::Unknown {
            reason: "forbidden (403)".to_owned(),
        },
        Some(401) => Presence::Unknown {
            reason: "not signed in (401)".to_owned(),
        },
        Some(code) => Presence::Unknown {
            reason: format!("the API server answered HTTP {code}"),
        },
        None => Presence::Unknown {
            reason: "the API server did not answer".to_owned(),
        },
    }
}

/// Looks one target up by name; the answer carries metadata only.
async fn lookup(client: &Client, namespace: &str, kind: ReferenceKind, name: &str) -> Presence {
    async fn meta<K>(client: &Client, namespace: &str, name: &str) -> Presence
    where
        K: Resource<DynamicType = (), Scope = NamespaceResourceScope>
            + Clone
            + serde::de::DeserializeOwned
            + Debug,
    {
        let api: Api<K> = Api::namespaced(client.clone(), namespace);
        match call(api.get_metadata(name)).await {
            Ok(_) => Presence::Found,
            Err(error) => presence_of(&error),
        }
    }
    match kind {
        ReferenceKind::ConfigMap => meta::<ConfigMap>(client, namespace, name).await,
        ReferenceKind::Secret => meta::<Secret>(client, namespace, name).await,
        ReferenceKind::ServiceAccount => meta::<ServiceAccount>(client, namespace, name).await,
        ReferenceKind::Service => meta::<Service>(client, namespace, name).await,
        ReferenceKind::StorageClass | ReferenceKind::Role => Presence::Unknown {
            reason: "this kind of reference is not checked yet".to_owned(),
        },
    }
}

/// What breaks when a target is missing, in words, from how it is used (K1: a Pod's missing
/// `ConfigMap` or Secret stops its container from starting, a missing `ServiceAccount` stops pods
/// being created).
fn consequence(r: &RefUse) -> String {
    match r.kind {
        ReferenceKind::ConfigMap | ReferenceKind::Secret if r.used_as == "image pull" => {
            "Pulls from a registry that needs it will fail.".to_owned()
        }
        ReferenceKind::ConfigMap | ReferenceKind::Secret if r.used_as.starts_with("TLS") => {
            "The ingress controller cannot load the certificate for these hosts.".to_owned()
        }
        ReferenceKind::ConfigMap | ReferenceKind::Secret => {
            "Running pods started before it went. A new pod will not start.".to_owned()
        }
        ReferenceKind::ServiceAccount => {
            "New pods are refused until it exists. Running pods are not affected.".to_owned()
        }
        ReferenceKind::Service => {
            "The ingress controller has nowhere to send requests for this path.".to_owned()
        }
        ReferenceKind::StorageClass | ReferenceKind::Role => {
            "Anything that needs it is stuck.".to_owned()
        }
    }
}

fn state_cell(presence: &Presence, optional: bool) -> DetailsValue {
    let (tone, label) = match (presence, optional) {
        (Presence::Found, _) => (Tone::Ok, "Found"),
        (Presence::Missing, true) => (Tone::Idle, "Missing, optional"),
        (Presence::Missing, false) => (Tone::Bad, "Missing"),
        (Presence::Unknown { .. }, _) => (Tone::Idle, "Unknown"),
    };
    DetailsValue::Status {
        tone,
        label: label.to_owned(),
    }
}

/// Looks one target up, keyed by `(kind, name)`.
async fn lookup_keyed(
    client: Client,
    namespace: String,
    kind: ReferenceKind,
    name: String,
) -> ((ReferenceKind, String), Presence) {
    let presence = lookup(&client, &namespace, kind, &name).await;
    ((kind, name), presence)
}

/// Looks every distinct target up, a few at a time.
async fn lookups(
    client: &Client,
    namespace: &str,
    refs: &[RefUse],
) -> BTreeMap<(ReferenceKind, String), Presence> {
    let wanted: BTreeSet<(ReferenceKind, String)> =
        refs.iter().map(|r| (r.kind, r.name.clone())).collect();
    let all: Vec<_> = wanted.into_iter().collect();
    stream::iter(all)
        .map(|(kind, name)| lookup_keyed(client.clone(), namespace.to_owned(), kind, name))
        .buffer_unordered(AT_ONCE)
        .collect()
        .await
}

/// The pane's "References" section for `object`, or `None` when it points at nothing checked.
pub(crate) async fn pane_section(
    client: &Client,
    of: &ObjectRef,
    object: &Value,
) -> Option<DetailsSection> {
    if !has_references(of.kind) {
        return None;
    }
    let namespace = of.namespace.as_deref()?;
    let refs = extract(of.kind, object);
    if refs.is_empty() {
        return None;
    }
    let found = lookups(client, namespace, &refs).await;
    Some(section_of(&refs, &found))
}

/// The gist of the section and its colour: what is wrong first, then what is only optional.
fn gist_of(
    refs: &[RefUse],
    found: &BTreeMap<(ReferenceKind, String), Presence>,
) -> (String, Option<Tone>) {
    let presence = |r: &RefUse| found.get(&(r.kind, r.name.clone()));
    let count = |want: fn(&Presence, bool) -> bool| {
        refs.iter()
            .filter(|r| presence(r).is_some_and(|p| want(p, r.optional)))
            .count()
    };
    let missing = count(|p, optional| *p == Presence::Missing && !optional);
    let unknown = count(|p, _| matches!(p, Presence::Unknown { .. }));
    let optional = count(|p, optional| *p == Presence::Missing && optional);
    if missing > 0 {
        (format!("{missing} missing"), Some(Tone::Bad))
    } else if unknown > 0 {
        (format!("{unknown} unknown"), Some(Tone::Warn))
    } else if optional > 0 {
        (format!("{optional} optional missing"), None)
    } else {
        (format!("all {} found", refs.len()), None)
    }
}

/// The section, from the references and what was found. Pure.
pub(crate) fn section_of(
    refs: &[RefUse],
    found: &BTreeMap<(ReferenceKind, String), Presence>,
) -> DetailsSection {
    let presence = |r: &RefUse| {
        found
            .get(&(r.kind, r.name.clone()))
            .cloned()
            .unwrap_or(Presence::Unknown {
                reason: "not looked up".to_owned(),
            })
    };
    let rows: Vec<Vec<DetailsValue>> = refs
        .iter()
        .map(|r| {
            vec![
                DetailsValue::Text(r.kind.as_str().to_owned()),
                DetailsValue::Text(r.name.clone()),
                DetailsValue::Text(if r.optional {
                    format!("{}, optional", r.used_as)
                } else {
                    r.used_as.clone()
                }),
                state_cell(&presence(r), r.optional),
            ]
        })
        .collect();
    let broken: Vec<&RefUse> = refs
        .iter()
        .filter(|r| presence(r) == Presence::Missing && !r.optional)
        .collect();
    let unknown: Vec<&RefUse> = refs
        .iter()
        .filter(|r| matches!(presence(r), Presence::Unknown { .. }))
        .collect();
    let mut parts = Vec::new();
    for kind in [ReferenceKind::Secret, ReferenceKind::ConfigMap] {
        let n = unknown.iter().filter(|r| r.kind == kind).count();
        if n > 0 {
            let first = unknown.iter().find(|r| r.kind == kind).map(|r| presence(r));
            let why = match first {
                Some(Presence::Unknown { reason }) => reason,
                Some(Presence::Found | Presence::Missing) | None => String::new(),
            };
            parts.push(DetailsPart::Note(format!(
                "{}s: {n} could not be checked ({why}), so {} unknown, not missing.",
                kind.as_str(),
                if n == 1 { "it is" } else { "they are" },
            )));
        }
    }
    parts.push(DetailsPart::Table {
        columns: ["Kind", "Name", "Used as", "State"]
            .map(str::to_owned)
            .to_vec(),
        rows,
    });
    for r in &broken {
        parts.push(DetailsPart::Note(format!(
            "{} {} does not exist in this namespace. {}",
            r.kind.as_str(),
            r.name,
            consequence(r)
        )));
    }
    parts.push(DetailsPart::Note(
        "Secrets are checked by name only; their contents are not read.".to_owned(),
    ));
    let (gist, tone) = gist_of(refs, found);
    // Open when something is missing; "could not check" is said by the gist and the note, and
    // is not a finding that earns the room.
    let open = tone == Some(Tone::Bad);
    DetailsSection {
        title: "References".to_owned(),
        gist,
        tone,
        open,
        parts,
    }
}

// ---------------------------------------------------------------------------------------------
// IR-5: the Problems input, one list per kind.
// ---------------------------------------------------------------------------------------------

/// Every object of a typed kind, to the last page.
pub(super) async fn pages<K>(api: Api<K>) -> Result<Vec<K>, CallError>
where
    K: Resource + Clone + serde::de::DeserializeOwned + Debug,
{
    let mut all = Vec::new();
    let mut params = ListParams::default().limit(PAGE);
    loop {
        let page = call(api.list(&params)).await?;
        let next = page.metadata.continue_.filter(|t| !t.is_empty());
        all.extend(page.items);
        match next {
            Some(token) => params = ListParams::default().limit(PAGE).continue_token(&token),
            None => return Ok(all),
        }
    }
}

/// The names of a kind's objects, from metadata only, by `(namespace, name)`.
async fn names<K>(api: Api<K>) -> Result<BTreeSet<(String, String)>, CallError>
where
    K: Resource + Clone + serde::de::DeserializeOwned + Debug,
{
    let mut all = BTreeSet::new();
    let mut params = ListParams::default().limit(PAGE);
    loop {
        let page = call(api.list_metadata(&params)).await?;
        let next = page.metadata.continue_.filter(|t| !t.is_empty());
        for item in page.items {
            all.insert((
                item.metadata.namespace.unwrap_or_default(),
                item.metadata.name.unwrap_or_default(),
            ));
        }
        match next {
            Some(token) => params = ListParams::default().limit(PAGE).continue_token(&token),
            None => return Ok(all),
        }
    }
}

pub(super) fn api_of<K>(client: &Client, scope: &ReadScope) -> Api<K>
where
    K: Resource<DynamicType = (), Scope = NamespaceResourceScope>,
{
    match scope {
        ReadScope::One(ns) => Api::namespaced(client.clone(), ns),
        ReadScope::All => Api::all(client.clone()),
    }
}

/// A referrer: who points, and at what.
struct Referrer {
    from: ObjectRef,
    refs: Vec<RefUse>,
}

fn referrers_of<K>(
    context: &ContextId,
    kind: ResourceKind,
    objects: &[K],
    bare_pods_only: bool,
) -> Vec<Referrer>
where
    K: serde::Serialize + Resource,
{
    objects
        .iter()
        .filter_map(|o| {
            let meta = o.meta();
            if bare_pods_only
                && meta
                    .owner_references
                    .as_ref()
                    .is_some_and(|r| !r.is_empty())
            {
                return None;
            }
            let value = serde_json::to_value(o).ok()?;
            Some(Referrer {
                from: ObjectRef {
                    context: context.clone(),
                    namespace: meta.namespace.clone(),
                    kind,
                    name: meta.name.clone()?,
                },
                refs: extract(kind, &value),
            })
        })
        .collect()
}

/// What was read of the kinds that can be a target: names, or why not.
struct Targets {
    by_kind: BTreeMap<ReferenceKind, Result<BTreeSet<(String, String)>, Presence>>,
}

impl Targets {
    fn presence(&self, kind: ReferenceKind, namespace: &str, name: &str) -> Presence {
        match self.by_kind.get(&kind) {
            Some(Ok(names)) => {
                if names.contains(&(namespace.to_owned(), name.to_owned())) {
                    Presence::Found
                } else {
                    Presence::Missing
                }
            }
            Some(Err(why)) => why.clone(),
            None => Presence::Unknown {
                reason: "this kind of reference is not checked yet".to_owned(),
            },
        }
    }
}

async fn read_targets(client: &Client, scope: &ReadScope) -> Targets {
    fn done(
        r: Result<BTreeSet<(String, String)>, CallError>,
    ) -> Result<BTreeSet<(String, String)>, Presence> {
        r.map_err(|e| presence_of(&e))
    }
    let (cm, secret, sa, svc) = futures::join!(
        names(api_of::<ConfigMap>(client, scope)),
        names(api_of::<Secret>(client, scope)),
        names(api_of::<ServiceAccount>(client, scope)),
        names(api_of::<Service>(client, scope)),
    );
    Targets {
        by_kind: BTreeMap::from([
            (ReferenceKind::ConfigMap, done(cm)),
            (ReferenceKind::Secret, done(secret)),
            (ReferenceKind::ServiceAccount, done(sa)),
            (ReferenceKind::Service, done(svc)),
        ]),
    }
}

pub(super) fn failure(error: &CallError, kind: &str, scope: &ReadScope) -> String {
    let target = Target {
        context: ContextId(String::new()),
        namespace: match scope {
            ReadScope::One(ns) => Some(ns.clone()),
            ReadScope::All => None,
        },
        kind: kind.to_owned(),
        name: None,
    };
    format!("{kind}: {}", error.to_query_error(&target).message)
}

/// IR-5: every reference of the Deployments, `StatefulSets`, `DaemonSets`, bare pods and Ingresses
/// in `scope`, and whether its target exists. A kind that could not be listed is named in
/// `ResultScope::Partial`; a target kind that could not be listed makes its references `Unknown`.
pub(crate) fn cluster_references(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<ReferenceCheck>>> {
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(why) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::ConnectionFailed,
                    target: Target {
                        context: context.clone(),
                        namespace: None,
                        kind: "references".to_owned(),
                        name: None,
                    },
                    message: why,
                });
            }
        };
        let (deployments, sets, daemons, pods, ingresses, targets) = futures::join!(
            pages(api_of::<Deployment>(&client, &scope)),
            pages(api_of::<StatefulSet>(&client, &scope)),
            pages(api_of::<DaemonSet>(&client, &scope)),
            pages(api_of::<Pod>(&client, &scope)),
            pages(api_of::<Ingress>(&client, &scope)),
            read_targets(&client, &scope),
        );
        let mut missing = Vec::new();
        let mut referrers = Vec::new();
        macro_rules! take {
            ($read:expr, $kind:expr, $name:expr, $bare:expr) => {
                match $read {
                    Ok(objects) => referrers.extend(referrers_of(&context, $kind, &objects, $bare)),
                    Err(error) => missing.push(failure(&error, $name, &scope)),
                }
            };
        }
        take!(deployments, ResourceKind::Deployment, "Deployments", false);
        take!(sets, ResourceKind::StatefulSet, "StatefulSets", false);
        take!(daemons, ResourceKind::DaemonSet, "DaemonSets", false);
        take!(pods, ResourceKind::Pod, "Pods", true);
        take!(ingresses, ResourceKind::Ingress, "Ingresses", false);
        if missing.len() == 5 {
            return QueryResult::Unsupported {
                reason: format!(
                    "no referring object could be listed ({})",
                    missing.join("; ")
                ),
            };
        }
        let mut checks: Vec<ReferenceCheck> = referrers
            .iter()
            .flat_map(|r| {
                r.refs.iter().filter_map(|u| {
                    let namespace = r.from.namespace.clone().unwrap_or_default();
                    let presence = targets.presence(u.kind, &namespace, &u.name);
                    // A missing optional reference is not broken: it gives no row.
                    if u.optional && presence == Presence::Missing {
                        return None;
                    }
                    Some(ReferenceCheck {
                        from: r.from.clone(),
                        to_kind: u.kind,
                        to_name: u.name.clone(),
                        to_namespace: Some(namespace),
                        presence,
                    })
                })
            })
            .collect();
        checks.sort_by(|a, b| {
            (&a.from, a.to_kind, &a.to_name).cmp(&(&b.from, b.to_kind, &b.to_name))
        });
        checks
            .dedup_by(|a, b| a.from == b.from && a.to_kind == b.to_kind && a.to_name == b.to_name);
        missing.sort();
        let scope_of = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        super::reads::read_scoped(checks, scope_of)
    })
}

#[cfg(test)]
mod tests;
