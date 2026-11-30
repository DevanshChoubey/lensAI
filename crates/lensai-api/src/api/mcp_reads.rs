//! The MCP reads beyond the assistant's thirteen, each through the backend read a screen makes
//! (rule C5) and the parsers in `lensai_core`. Results keep the Api's own values: `Unsupported`
//! stays `Unsupported` (rule A1). No read returns a Secret value, a `ConfigMap` value, Helm
//! values, a manifest or chart notes (rule D7): Secrets list key names only, the detail of a
//! Secret or `ConfigMap` is refused, YAML is masked and never of a Secret.

use super::delivery::{application_crd, argo_crd, flux_crd, rollout_crd};
use super::delivery_watch::map_result;
use crate::assistant::{MASK, ReadDeps, first_result, mask_lines};
use crate::mcp::args::Args;
use crate::mcp::reply::Reply;
use crate::mcp::state::Deps;
use crate::mcp::tools::{McpTool, MoreRead};
use lensai_core::{
    AdmissionKind, ArgoAppDetail, ArgoAppRow, ArgoAppSetRow, ArgoProjectRow, ContextId,
    CustomObject, FindingFilter, FluxDetail, FluxResourceKind, FluxRow, GatewayKind,
    NamespaceScope, ObjectRef, ResourceKind, RolloutDetail, RolloutRow,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::Arc;

/// Runs one read. Arguments are checked before anything is asked of the cluster.
pub(crate) async fn read_more(deps: Arc<Deps>, tool: MoreRead, arguments: Option<Value>) -> Reply {
    let names = McpTool::More(tool).argument_names();
    let allowed: Vec<&str> = names.iter().map(String::as_str).collect();
    let args = match Args::new(arguments.as_ref(), &allowed) {
        Ok(a) => a,
        Err(reason) => return Reply::refused(&reason),
    };
    match run(&deps, tool, &args).await {
        Ok(reply) => reply,
        Err(reason) => Reply::refused(&reason),
    }
}

fn scope_of(args: &Args) -> Result<NamespaceScope, String> {
    Ok(args
        .namespace()?
        .map_or(NamespaceScope::All, NamespaceScope::One))
}

fn read_deps(deps: &Deps) -> ReadDeps {
    ReadDeps {
        backend: Arc::clone(&deps.backend),
        clock: Arc::clone(&deps.clock),
    }
}

async fn run(deps: &Deps, tool: MoreRead, args: &Args) -> Result<Reply, String> {
    let context = args.context()?;
    let clock = deps.clock.as_ref();
    let backend = &deps.backend;
    Ok(match tool {
        MoreRead::ListKind => list_kind(deps, args, context).await?,
        MoreRead::KindDetail => kind_detail(deps, args, context).await?,
        MoreRead::Yaml => yaml(deps, args, context).await?,
        MoreRead::NodeMetrics => Reply::from_query(backend.node_metrics(&context).await, clock),
        MoreRead::ServerVersion => Reply::from_query(backend.server_version(&context).await, clock),
        MoreRead::ApiResources => Reply::from_query(backend.discover(&context).await, clock),
        MoreRead::HelmRelease => helm_release(deps, args, context).await?,
        MoreRead::ArgoApps => {
            objects(
                deps,
                args,
                context,
                application_crd(),
                ArgoAppRow::from_object,
            )
            .await?
        }
        MoreRead::ArgoAppSets => {
            let crd = argo_crd("ApplicationSet", "applicationsets");
            objects(deps, args, context, crd, ArgoAppSetRow::from_object).await?
        }
        MoreRead::ArgoProjects => {
            let crd = argo_crd("AppProject", "appprojects");
            objects(deps, args, context, crd, ArgoProjectRow::from_object).await?
        }
        MoreRead::ArgoApp => argo_app(deps, args, context).await?,
        MoreRead::FluxList => {
            let kind = flux_kind(args)?;
            let crd = flux_crd(kind);
            objects(deps, args, context, crd, move |o| {
                FluxRow::from_object(kind, o)
            })
            .await?
        }
        MoreRead::FluxObject => flux_object(deps, args, context).await?,
        MoreRead::Rollouts => {
            objects(deps, args, context, rollout_crd(), RolloutRow::from_object).await?
        }
        MoreRead::Rollout => rollout(deps, args, context).await?,
        MoreRead::GatewayKinds => Reply::from_query(backend.gateway_kinds(&context).await, clock),
        MoreRead::GatewayList => {
            let kind = gateway_kind(args)?;
            let scope = scope_of(args)?;
            Reply::from_query(backend.list_gateway(&context, kind, scope).await, clock)
        }
        MoreRead::GatewayObject => {
            let (kind, ns, name) = (gateway_kind(args)?, args.namespace()?, args.name()?);
            Reply::from_query(
                backend
                    .get_gateway(&context, kind, ns.as_deref(), &name)
                    .await,
                clock,
            )
        }
        MoreRead::ServiceRoutes => {
            let (ns, name) = (args.need_namespace()?, args.name()?);
            Reply::from_query(backend.service_routes(&context, &ns, &name).await, clock)
        }
        MoreRead::AdmissionKinds => {
            Reply::from_query(backend.admission_kinds(&context).await, clock)
        }
        MoreRead::AdmissionList => {
            let kind = admission_kind(args)?;
            Reply::from_query(backend.list_admission(&context, kind).await, clock)
        }
        MoreRead::AdmissionObject => {
            let (kind, name) = (admission_kind(args)?, args.name()?);
            Reply::from_query(backend.get_admission(&context, kind, &name).await, clock)
        }
        MoreRead::TwinFindings => twin_findings(deps, context),
    })
}

async fn argo_app(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let (ns, name) = (args.need_namespace()?, args.name()?);
    let read = deps
        .backend
        .get_custom_object(&context, &application_crd(), Some(&ns), &name)
        .await;
    Ok(Reply::from_query(
        map_result(&read, ArgoAppDetail::from_object),
        deps.clock.as_ref(),
    ))
}

async fn flux_object(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let kind = flux_kind(args)?;
    let (ns, name) = (args.need_namespace()?, args.name()?);
    let read = deps
        .backend
        .get_custom_object(&context, &flux_crd(kind), Some(&ns), &name)
        .await;
    Ok(Reply::from_query(
        map_result(&read, |o| FluxDetail::from_object(kind, o)),
        deps.clock.as_ref(),
    ))
}

/// The rollout alone; its analysis runs are read by `Api::get_rollout`.
async fn rollout(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let (ns, name) = (args.need_namespace()?, args.name()?);
    let read = deps
        .backend
        .get_custom_object(&context, &rollout_crd(), Some(&ns), &name)
        .await;
    Ok(Reply::from_query(
        map_result(&read, |o| RolloutDetail::from_object(o, &[])),
        deps.clock.as_ref(),
    ))
}

fn flux_kind(args: &Args) -> Result<FluxResourceKind, String> {
    args.named(
        "flux_kind",
        &FluxResourceKind::ALL,
        FluxResourceKind::kind_name,
    )
}

fn gateway_kind(args: &Args) -> Result<GatewayKind, String> {
    args.named("gateway_kind", &GatewayKind::ALL, GatewayKind::kind_name)
}

fn admission_kind(args: &Args) -> Result<AdmissionKind, String> {
    args.named(
        "admission_kind",
        &AdmissionKind::ALL,
        AdmissionKind::kind_name,
    )
}

/// A custom kind's first list, parsed by `parse`.
async fn objects<U: Serialize>(
    deps: &Deps,
    args: &Args,
    context: ContextId,
    crd: lensai_core::CrdKind,
    parse: impl Fn(&CustomObject) -> U,
) -> Result<Reply, String> {
    let scope = scope_of(args)?;
    let backend = Arc::clone(&deps.backend);
    let list = first_result(&read_deps(deps), move |sink| {
        backend.watch_objects(context, crd, scope, sink)
    })
    .await;
    let parsed = list.map(|r| map_result(&r, |rows| rows.iter().map(&parse).collect::<Vec<U>>()));
    Ok(Reply::from_list(parsed, deps.clock.as_ref()))
}

async fn list_kind(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let kind = args.kind()?;
    let scope = if kind.is_namespaced() {
        scope_of(args)?
    } else {
        NamespaceScope::All
    };
    let backend = Arc::clone(&deps.backend);
    let rd = read_deps(deps);
    let clock = deps.clock.as_ref();
    if kind == ResourceKind::Secret {
        // Key names and sizes only: the Secret list has no field for a value (rule D7).
        let list = first_result(&rd, move |sink| backend.watch_secrets(context, scope, sink)).await;
        return Ok(Reply::from_list(list, clock));
    }
    let list = first_result(&rd, move |sink| {
        backend.watch_kind(context, kind, scope, sink)
    })
    .await;
    Ok(Reply::from_list(list, clock))
}

fn object_of(args: &Args, context: ContextId, kind: ResourceKind) -> Result<ObjectRef, String> {
    let namespace = if kind.is_namespaced() {
        Some(args.need_namespace()?)
    } else {
        None
    };
    Ok(ObjectRef {
        context,
        namespace,
        kind,
        name: args.name()?,
    })
}

async fn kind_detail(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let kind = args.kind()?;
    match kind {
        ResourceKind::Secret => {
            return Err("a Secret's detail is not read: use read_secret_keys".to_owned());
        }
        ResourceKind::ConfigMap => {
            return Err("a ConfigMap's detail is not read: use read_config_keys".to_owned());
        }
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node
        | ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => {}
    }
    let target = object_of(args, context, kind)?;
    let read = deps.backend.get_kind_detail(&target).await;
    Ok(Reply::from_query(read, deps.clock.as_ref()))
}

async fn yaml(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let kind = args.kind()?;
    if kind == ResourceKind::Secret {
        return Err("a Secret's YAML is never read (it holds the values)".to_owned());
    }
    let target = object_of(args, context, kind)?;
    let read = deps.backend.get_yaml(&target).await;
    // Credentials in any object are masked line by line, as in logs (Wave 7 O5).
    let masked = map_result(&read, |text| mask_yaml(text));
    Ok(Reply::from_query(masked, deps.clock.as_ref()))
}

/// Masks the YAML with the log rules over all its lines at once, so a PEM block spanning lines
/// is seen whole (Wave 7 O5). A line the masking cannot be sure of is left out and counted.
fn mask_yaml(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let masked = mask_lines(&lines);
    let mut out = masked.lines.join("\n");
    if masked.withheld > 0 {
        let _ = write!(
            out,
            "\n# {} line(s) withheld: masking could not be sure of them ({MASK})",
            masked.withheld
        );
    }
    out
}

async fn helm_release(deps: &Deps, args: &Args, context: ContextId) -> Result<Reply, String> {
    let release = lensai_core::ReleaseRef {
        context,
        namespace: args.need_namespace()?,
        name: args.name()?,
    };
    let read = deps.backend.get_release(&release).await;
    // Chart notes are "never logged or sent on" (lensai_core::ReleaseDetail): left out.
    let shown = map_result(
        &read,
        |d| json!({"row": d.row, "history": d.history, "notes": "not sent: chart notes stay in the app"}),
    );
    Ok(Reply::from_query(shown, deps.clock.as_ref()))
}

fn twin_findings(deps: &Deps, context: ContextId) -> Reply {
    let filter = FindingFilter {
        context: Some(context),
        detector: None,
    };
    let found = crate::twin::list_findings(&crate::twin::locked(&deps.twin), &filter);
    let at = deps.clock.now();
    let Ok(value) = serde_json::to_value(&found.findings) else {
        return Reply::failed("the findings could not be written as JSON");
    };
    // A paused twin's list is the last run's: shown as a snapshot of then, never as live (A2).
    let scope = if found.current {
        lensai_core::ResultScope::Complete
    } else {
        lensai_core::ResultScope::Partial {
            missing: vec!["the twin is not running: this is its last run's list".to_owned()],
        }
    };
    Reply::shaped(value, lensai_core::Freshness::Snapshot { at }, scope)
}
