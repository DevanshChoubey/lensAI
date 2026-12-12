//! Macros for test doubles that wrap another [`crate::ClusterBackend`]: they forward the Wave 4
//! methods unchanged, so a double only writes the methods it watches. Test support, not part of
//! the API proper.

/// Forwards the Wave 4 read methods (`watch_kind`, `get_kind_detail`, `watch_secrets`,
/// `get_secret`, `discover`, `watch_custom`, `node_metrics`, `server_version`) to `$field`, a
/// field of the implementing type, written as `self, inner` (`self` is
/// passed in because macro hygiene hides the caller's `self`).
#[macro_export]
macro_rules! delegate_wave4_reads {
    ($s:ident, $field:ident) => {
        fn watch_kind(
            &$s,
            context: ::kubecortex_core::ContextId,
            kind: ::kubecortex_core::ResourceKind,
            scope: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::KindRow>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_kind(context, kind, scope, sink)
        }

        fn get_kind_detail(
            &$s,
            target: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::KindDetail>> {
            $s.$field.get_kind_detail(target)
        }

        fn object_details(
            &$s,
            target: &::kubecortex_core::DetailsTarget,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ObjectDetails>> {
            $s.$field.object_details(target)
        }

        fn watch_secrets(
            &$s,
            context: ::kubecortex_core::ContextId,
            scope: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::SecretRow>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_secrets(context, scope, sink)
        }

        fn get_secret(
            &$s,
            target: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::SecretRow>> {
            $s.$field.get_secret(target)
        }

        fn secret_rows(
            &$s,
            context: &::kubecortex_core::ContextId,
            scope: ::kubecortex_core::ReadScope,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::SecretRow>>> {
            $s.$field.secret_rows(context, scope)
        }

        fn compare_secrets(
            &$s,
            a: &::kubecortex_core::ObjectRef,
            b: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::compare::SecretComparison>> {
            $s.$field.compare_secrets(a, b)
        }

        fn discover(
            &$s,
            context: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::ApiGroupKinds>>> {
            $s.$field.discover(context)
        }

        fn watch_custom(
            &$s,
            context: ::kubecortex_core::ContextId,
            crd: ::kubecortex_core::CrdKind,
            scope: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::CustomList>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_custom(context, crd, scope, sink)
        }

        fn node_metrics(
            &$s,
            context: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::NodeUsage>>> {
            $s.$field.node_metrics(context)
        }

        fn server_version(
            &$s,
            context: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<String>> {
            $s.$field.server_version(context)
        }
    };
}

/// Forwards `prepare_reveal` and `reveal_secret_key` to `$field`.
#[macro_export]
macro_rules! delegate_reveal {
    ($s:ident, $field:ident) => {
        fn prepare_reveal(
            &$s,
            target: &::kubecortex_core::ObjectRef,
            key: &str,
        ) -> $crate::BoxFuture<Result<$crate::RevealCheck, ::kubecortex_core::QueryError>> {
            $s.$field.prepare_reveal(target, key)
        }

        fn reveal_secret_key(
            &$s,
            target: &::kubecortex_core::ObjectRef,
            key: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::SecretValue, ::kubecortex_core::QueryError>> {
            $s.$field.reveal_secret_key(target, key, resource_version)
        }
    };
}

/// Stubs for the Wave 4 methods for a double that serves none of them: watches report
/// `Unsupported`, reads answer `Unsupported`, and a reveal fails without reading anything.
#[macro_export]
macro_rules! unscripted_wave4 {
    () => {
        fn watch_kind(
            &self,
            _: ::kubecortex_core::ContextId,
            _: ::kubecortex_core::ResourceKind,
            _: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::KindRow>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn get_kind_detail(
            &self,
            _: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::KindDetail>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn watch_secrets(
            &self,
            _: ::kubecortex_core::ContextId,
            _: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::SecretRow>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn get_secret(
            &self,
            _: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::SecretRow>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn prepare_reveal(
            &self,
            target: &::kubecortex_core::ObjectRef,
            _: &str,
        ) -> $crate::BoxFuture<Result<$crate::RevealCheck, ::kubecortex_core::QueryError>> {
            let error = ::kubecortex_core::QueryError {
                kind: ::kubecortex_core::QueryErrorKind::Other,
                target: ::kubecortex_core::Target {
                    context: target.context.clone(),
                    namespace: target.namespace.clone(),
                    kind: target.kind.as_str().to_owned(),
                    name: Some(target.name.clone()),
                },
                message: "not scripted".to_owned(),
            };
            Box::pin(async move { Err(error) })
        }

        fn reveal_secret_key(
            &self,
            target: &::kubecortex_core::ObjectRef,
            _: &str,
            _: &str,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::SecretValue, ::kubecortex_core::QueryError>> {
            let error = ::kubecortex_core::QueryError {
                kind: ::kubecortex_core::QueryErrorKind::Other,
                target: ::kubecortex_core::Target {
                    context: target.context.clone(),
                    namespace: target.namespace.clone(),
                    kind: target.kind.as_str().to_owned(),
                    name: Some(target.name.clone()),
                },
                message: "not scripted".to_owned(),
            };
            Box::pin(async move { Err(error) })
        }

        fn discover(
            &self,
            _: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::ApiGroupKinds>>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn watch_custom(
            &self,
            _: ::kubecortex_core::ContextId,
            _: ::kubecortex_core::CrdKind,
            _: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::CustomList>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn node_metrics(
            &self,
            _: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::NodeUsage>>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn server_version(
            &self,
            _: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<String>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }
    };
}

/// Forwards the Wave 5 methods (apply, terminals, node shell, forwards) to `$field`.
#[macro_export]
macro_rules! delegate_wave5 {
    ($s:ident, $field:ident) => {
        fn replace_dry_run(
            &$s,
            target: &::kubecortex_core::ObjectRef,
            yaml: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<Result<$crate::ReplacePreview, ::kubecortex_core::QueryError>> {
            $s.$field.replace_dry_run(target, yaml, resource_version)
        }

        fn replace(
            &$s,
            target: &::kubecortex_core::ObjectRef,
            yaml: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<$crate::ReplaceOutcome> {
            $s.$field.replace(target, yaml, resource_version)
        }

        fn exec(
            &$s,
            request: $crate::ExecRequest,
            io: $crate::TermIo,
        ) -> $crate::BoxFuture<Result<(), ::kubecortex_core::QueryError>> {
            $s.$field.exec(request, io)
        }

        fn create_node_shell_pod(
            &$s,
            spec: &$crate::NodeShellSpec,
            dry_run: bool,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::DryRun, ::kubecortex_core::QueryError>> {
            $s.$field.create_node_shell_pod(spec, dry_run)
        }

        fn delete_node_shell_pod(
            &$s,
            pod: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<Result<(), ::kubecortex_core::QueryError>> {
            $s.$field.delete_node_shell_pod(pod)
        }

        fn list_node_shell_pods(
            &$s,
            context: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::NodeShellPod>>> {
            $s.$field.list_node_shell_pods(context)
        }

        fn forward_pods(
            &$s,
            target: &::kubecortex_core::ObjectRef,
            remote_port: u16,
        ) -> $crate::BoxFuture<Result<Vec<$crate::ForwardPod>, ::kubecortex_core::QueryError>> {
            $s.$field.forward_pods(target, remote_port)
        }

        fn port_forward(
            &$s,
            pod: &::kubecortex_core::ObjectRef,
            remote_port: u16,
            stream: $crate::ForwardStream,
        ) -> $crate::BoxFuture<Result<(), ::kubecortex_core::QueryError>> {
            $s.$field.port_forward(pod, remote_port, stream)
        }
    };
}

/// Stubs for the Wave 5 methods for a backend that serves none of them: every request answers
/// `Unsupported` or an error carrying `$msg` (default "not scripted"), and nothing is created or
/// deleted.
#[macro_export]
macro_rules! unscripted_wave5 {
    () => {
        $crate::unscripted_wave5!("not scripted");
    };
    ($msg:expr) => {
        fn replace_dry_run(
            &self,
            target: &::kubecortex_core::ObjectRef,
            _: &str,
            _: &str,
        ) -> $crate::BoxFuture<Result<$crate::ReplacePreview, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_error(target, $msg);
            Box::pin(async move { Err(error) })
        }

        fn replace(
            &self,
            target: &::kubecortex_core::ObjectRef,
            _: &str,
            _: &str,
        ) -> $crate::BoxFuture<$crate::ReplaceOutcome> {
            let error = $crate::unscripted_error(target, $msg);
            Box::pin(async move { $crate::ReplaceOutcome::Failed(error) })
        }

        fn exec(
            &self,
            request: $crate::ExecRequest,
            _: $crate::TermIo,
        ) -> $crate::BoxFuture<Result<(), ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_error(&request.target, $msg);
            Box::pin(async move { Err(error) })
        }

        fn create_node_shell_pod(
            &self,
            spec: &$crate::NodeShellSpec,
            _: bool,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::DryRun, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_error(&spec.pod(), $msg);
            Box::pin(async move { Err(error) })
        }

        fn delete_node_shell_pod(
            &self,
            pod: &::kubecortex_core::ObjectRef,
        ) -> $crate::BoxFuture<Result<(), ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_error(pod, $msg);
            Box::pin(async move { Err(error) })
        }

        fn list_node_shell_pods(
            &self,
            _: &::kubecortex_core::ContextId,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<Vec<::kubecortex_core::NodeShellPod>>>
        {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn forward_pods(
            &self,
            target: &::kubecortex_core::ObjectRef,
            _: u16,
        ) -> $crate::BoxFuture<Result<Vec<$crate::ForwardPod>, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_error(target, $msg);
            Box::pin(async move { Err(error) })
        }

        fn port_forward(
            &self,
            pod: &::kubecortex_core::ObjectRef,
            _: u16,
            _: $crate::ForwardStream,
        ) -> $crate::BoxFuture<Result<(), ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_error(pod, $msg);
            Box::pin(async move { Err(error) })
        }
    };
}

/// Forwards the Wave 6 methods (Helm releases and topology) to `$field`.
#[macro_export]
macro_rules! delegate_wave6 {
    ($s:ident, $field:ident) => {
        fn list_releases(
            &$s,
            context: &::kubecortex_core::ContextId,
            scope: ::kubecortex_core::ReadScope,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ReleaseList>> {
            $s.$field.list_releases(context, scope)
        }

        fn get_release(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ReleaseDetail>> {
            $s.$field.get_release(release)
        }

        fn get_release_diff(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
            from: i64,
            to: i64,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ReleaseDiff>> {
            $s.$field.get_release_diff(release, from, to)
        }

        fn release_now(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<Option<::kubecortex_core::ReleaseRow>, ::kubecortex_core::QueryError>> {
            $s.$field.release_now(release)
        }

        fn release_plan_changes(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
            op: ::kubecortex_core::HelmOp,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::PlanChanges, ::kubecortex_core::QueryError>> {
            $s.$field.release_plan_changes(release, op)
        }

        fn values_permission(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<$crate::RevealPermission, ::kubecortex_core::QueryError>> {
            $s.$field.values_permission(release)
        }

        fn read_values(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
            revision: i64,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::SecretValue, ::kubecortex_core::QueryError>> {
            $s.$field.read_values(release, revision)
        }

        fn helm_info(
            &$s,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::HelmInfo, ::kubecortex_core::HelmBlock>> {
            $s.$field.helm_info()
        }

        fn helm_dry_run(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
            op: ::kubecortex_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::kubecortex_core::QueryError>> {
            $s.$field.helm_dry_run(release, op)
        }

        fn helm_run(
            &$s,
            release: &::kubecortex_core::ReleaseRef,
            op: ::kubecortex_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::kubecortex_core::QueryError>> {
            $s.$field.helm_run(release, op)
        }

        fn watch_topology_inputs(
            &$s,
            context: ::kubecortex_core::ContextId,
            scope: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::TopologyInputs>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_topology_inputs(context, scope, sink)
        }
    };
}

/// Stubs for the Wave 6 methods for a backend that serves none of them: reads answer
/// `Unsupported` with `$msg` (default "not scripted"), a Helm call is an error carrying it, the
/// `helm` binary is reported as not found with it, and nothing is run. The topology watch has its
/// own macro, `unscripted_topology!`.
#[macro_export]
macro_rules! unscripted_wave6 {
    () => {
        $crate::unscripted_wave6!("not scripted");
    };
    ($msg:expr) => {
        fn list_releases(
            &self,
            _: &::kubecortex_core::ContextId,
            _: ::kubecortex_core::ReadScope,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ReleaseList>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn get_release(
            &self,
            _: &::kubecortex_core::ReleaseRef,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ReleaseDetail>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn get_release_diff(
            &self,
            _: &::kubecortex_core::ReleaseRef,
            _: i64,
            _: i64,
        ) -> $crate::BoxFuture<::kubecortex_core::QueryResult<::kubecortex_core::ReleaseDiff>> {
            Box::pin(async {
                ::kubecortex_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn release_now(
            &self,
            release: &::kubecortex_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<Option<::kubecortex_core::ReleaseRow>, ::kubecortex_core::QueryError>>
        {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn release_plan_changes(
            &self,
            release: &::kubecortex_core::ReleaseRef,
            _: ::kubecortex_core::HelmOp,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::PlanChanges, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn values_permission(
            &self,
            release: &::kubecortex_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<$crate::RevealPermission, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn read_values(
            &self,
            release: &::kubecortex_core::ReleaseRef,
            _: i64,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::SecretValue, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn helm_info(
            &self,
        ) -> $crate::BoxFuture<Result<::kubecortex_core::HelmInfo, ::kubecortex_core::HelmBlock>> {
            Box::pin(async {
                Err(::kubecortex_core::HelmBlock::NoHelm {
                    install_hint: ($msg).to_owned(),
                })
            })
        }

        fn helm_dry_run(
            &self,
            release: &::kubecortex_core::ReleaseRef,
            _: ::kubecortex_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn helm_run(
            &self,
            release: &::kubecortex_core::ReleaseRef,
            _: ::kubecortex_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::kubecortex_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }
    };
}

/// The stub for `watch_topology_inputs` for a backend that does not serve it: the watch reports
/// `Unsupported` with `$msg` (default "not scripted"). Split from `unscripted_wave6!` so the
/// KubeCortex backend can implement the topology watch (task H3) while its Helm methods are still
/// stubbed. A backend that serves neither uses both.
#[macro_export]
macro_rules! unscripted_topology {
    () => {
        $crate::unscripted_topology!("not scripted");
    };
    ($msg:expr) => {
        fn watch_topology_inputs(
            &self,
            _: ::kubecortex_core::ContextId,
            _: ::kubecortex_core::ReadScope,
            sink: $crate::WatchSink<::kubecortex_core::TopologyInputs>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported($msg) })
        }
    };
}
