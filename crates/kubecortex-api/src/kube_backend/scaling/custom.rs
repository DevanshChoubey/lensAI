//! The reads of the operator-defined scaling kinds (Wave 11): VPA, KEDA and Karpenter. Each
//! tool is gated by its operator presence (the same probe as Wave 10), listed through the
//! dynamic API at a version this app parses, and parsed by `kubecortex-core`. A failure on any object
//! makes the whole tool unreadable with the reason: no object is silently dropped (rule A1).

use super::super::net_read::{ListFailure, dynamic_api, list_json};
use super::super::operators::probe;
use super::cluster::target;
use kubecortex_core::{
    AuthKind, ContextId, KarpenterInputs, KedaInputs, NodeClaim, NodePool, OperatorFamily,
    OperatorPresence, ScaledObject, ToolRead, TriggerAuth, VpaDetail, parse_node_claim,
    parse_node_pool, parse_scaled_object, parse_trigger_auth, parse_vpa,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;
use kubecortex_kube::kube::Client;

/// The version to read, or the tool's state when it cannot be read.
async fn gate<T>(
    client: &Client,
    context: &ContextId,
    family: OperatorFamily,
) -> Result<String, ToolRead<T>> {
    match probe(client.clone(), context, family).await {
        Err(e) => Err(ToolRead::NotReadable { reason: e.message }),
        Ok(OperatorPresence::Installed { served_versions }) => family
            .known_versions()
            .iter()
            .find(|k| served_versions.iter().any(|s| s == **k))
            .map(|v| (*v).to_owned())
            .ok_or_else(|| ToolRead::UnsupportedVersion {
                served: served_versions.clone(),
                known: family
                    .known_versions()
                    .iter()
                    .map(|k| (*k).to_owned())
                    .collect(),
            }),
        Ok(OperatorPresence::NotInstalled { crd }) => Err(ToolRead::NotInstalled { crd }),
        Ok(OperatorPresence::NotReadable { reason }) => Err(ToolRead::NotReadable { reason }),
        Ok(OperatorPresence::UnsupportedVersion { served, known }) => {
            Err(ToolRead::UnsupportedVersion { served, known })
        }
    }
}

async fn list(
    client: &Client,
    context: &ContextId,
    gvk: (&str, &str, &str, &str),
) -> Result<Vec<Value>, String> {
    let api = dynamic_api(client.clone(), gvk, None);
    list_json(&api).await.map_err(|f| match f {
        ListFailure::Call(e) => format!(
            "{}: {}",
            gvk.2,
            e.to_query_error(&target(context, gvk.2)).message
        ),
        ListFailure::Unreadable(why) => format!("{}: {why}", gvk.2),
    })
}

fn parse_all<T>(
    items: &[Value],
    parse: impl Fn(&Value) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    items.iter().map(parse).collect()
}

fn finish<T>(r: Result<T, String>) -> ToolRead<T> {
    match r {
        Ok(v) => ToolRead::Read(v),
        Err(reason) => ToolRead::NotReadable { reason },
    }
}

/// VPAs.
pub(super) async fn vpas(client: &Client, context: &ContextId) -> ToolRead<Vec<VpaDetail>> {
    let family = OperatorFamily::Vpa;
    let version = match gate(client, context, family).await {
        Ok(v) => v,
        Err(state) => return state,
    };
    let gvk = (
        family.group(),
        version.as_str(),
        "VerticalPodAutoscaler",
        family.plural(),
    );
    finish(match list(client, context, gvk).await {
        Ok(items) => parse_all(&items, parse_vpa),
        Err(e) => Err(e),
    })
}

/// KEDA: `ScaledObjects`, `TriggerAuthentications` and `ClusterTriggerAuthentications`.
pub(super) async fn keda(client: &Client, context: &ContextId) -> ToolRead<KedaInputs> {
    let family = OperatorFamily::Keda;
    let version = match gate(client, context, family).await {
        Ok(v) => v,
        Err(state) => return state,
    };
    let group = family.group();
    let v = version.as_str();
    finish(read_keda(client, context, group, v).await)
}

async fn read_keda(
    client: &Client,
    context: &ContextId,
    group: &str,
    v: &str,
) -> Result<KedaInputs, String> {
    let sos = list(client, context, (group, v, "ScaledObject", "scaledobjects")).await?;
    let scaled_objects: Vec<ScaledObject> = parse_all(&sos, parse_scaled_object)?;
    let mut auths: Vec<TriggerAuth> = Vec::new();
    for (kind, name, plural) in [
        (
            AuthKind::TriggerAuthentication,
            "TriggerAuthentication",
            "triggerauthentications",
        ),
        (
            AuthKind::ClusterTriggerAuthentication,
            "ClusterTriggerAuthentication",
            "clustertriggerauthentications",
        ),
    ] {
        let items = list(client, context, (group, v, name, plural)).await?;
        auths.extend(parse_all(&items, |o| parse_trigger_auth(kind, o))?);
    }
    Ok(KedaInputs {
        scaled_objects,
        auths,
    })
}

/// Karpenter: `NodePools`, `NodeClaims` and each node's do-not-disrupt mark.
pub(super) async fn karpenter(client: &Client, context: &ContextId) -> ToolRead<KarpenterInputs> {
    let family = OperatorFamily::Karpenter;
    let version = match gate(client, context, family).await {
        Ok(v) => v,
        Err(state) => return state,
    };
    let v = version.as_str();
    let group = family.group();
    finish(read_karpenter(client, context, group, v).await)
}

async fn read_karpenter(
    client: &Client,
    context: &ContextId,
    group: &str,
    v: &str,
) -> Result<KarpenterInputs, String> {
    let pools = list(client, context, (group, v, "NodePool", "nodepools")).await?;
    let claims = list(client, context, (group, v, "NodeClaim", "nodeclaims")).await?;
    let nodes = super::cluster::node_marks(client, context).await?;
    Ok(KarpenterInputs {
        pools: parse_all::<NodePool>(&pools, parse_node_pool)?,
        claims: parse_all::<NodeClaim>(&claims, parse_node_claim)?,
        nodes,
    })
}
