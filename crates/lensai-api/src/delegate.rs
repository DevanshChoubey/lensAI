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
            context: ::lensai_core::ContextId,
            kind: ::lensai_core::ResourceKind,
            scope: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::KindRow>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_kind(context, kind, scope, sink)
        }

        fn get_kind_detail(
            &$s,
            target: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::KindDetail>> {
            $s.$field.get_kind_detail(target)
        }

        fn object_details(
            &$s,
            target: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ObjectDetails>> {
            $s.$field.object_details(target)
        }

        fn watch_secrets(
            &$s,
            context: ::lensai_core::ContextId,
            scope: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::SecretRow>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_secrets(context, scope, sink)
        }

        fn get_secret(
            &$s,
            target: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::SecretRow>> {
            $s.$field.get_secret(target)
        }

        fn discover(
            &$s,
            context: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<Vec<::lensai_core::ApiGroupKinds>>> {
            $s.$field.discover(context)
        }

        fn watch_custom(
            &$s,
            context: ::lensai_core::ContextId,
            crd: ::lensai_core::CrdKind,
            scope: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::CustomList>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_custom(context, crd, scope, sink)
        }

        fn node_metrics(
            &$s,
            context: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<Vec<::lensai_core::NodeUsage>>> {
            $s.$field.node_metrics(context)
        }

        fn server_version(
            &$s,
            context: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<String>> {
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
            target: &::lensai_core::ObjectRef,
            key: &str,
        ) -> $crate::BoxFuture<Result<$crate::RevealCheck, ::lensai_core::QueryError>> {
            $s.$field.prepare_reveal(target, key)
        }

        fn reveal_secret_key(
            &$s,
            target: &::lensai_core::ObjectRef,
            key: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<Result<::lensai_core::SecretValue, ::lensai_core::QueryError>> {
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
            _: ::lensai_core::ContextId,
            _: ::lensai_core::ResourceKind,
            _: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::KindRow>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn get_kind_detail(
            &self,
            _: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::KindDetail>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn watch_secrets(
            &self,
            _: ::lensai_core::ContextId,
            _: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::SecretRow>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn get_secret(
            &self,
            _: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::SecretRow>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn prepare_reveal(
            &self,
            target: &::lensai_core::ObjectRef,
            _: &str,
        ) -> $crate::BoxFuture<Result<$crate::RevealCheck, ::lensai_core::QueryError>> {
            let error = ::lensai_core::QueryError {
                kind: ::lensai_core::QueryErrorKind::Other,
                target: ::lensai_core::Target {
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
            target: &::lensai_core::ObjectRef,
            _: &str,
            _: &str,
        ) -> $crate::BoxFuture<Result<::lensai_core::SecretValue, ::lensai_core::QueryError>> {
            let error = ::lensai_core::QueryError {
                kind: ::lensai_core::QueryErrorKind::Other,
                target: ::lensai_core::Target {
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
            _: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<Vec<::lensai_core::ApiGroupKinds>>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn watch_custom(
            &self,
            _: ::lensai_core::ContextId,
            _: ::lensai_core::CrdKind,
            _: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::CustomList>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn node_metrics(
            &self,
            _: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<Vec<::lensai_core::NodeUsage>>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn server_version(
            &self,
            _: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<String>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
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
            target: &::lensai_core::ObjectRef,
            yaml: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<Result<$crate::ReplacePreview, ::lensai_core::QueryError>> {
            $s.$field.replace_dry_run(target, yaml, resource_version)
        }

        fn replace(
            &$s,
            target: &::lensai_core::ObjectRef,
            yaml: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<$crate::ReplaceOutcome> {
            $s.$field.replace(target, yaml, resource_version)
        }

        fn exec(
            &$s,
            request: $crate::ExecRequest,
            io: $crate::TermIo,
        ) -> $crate::BoxFuture<Result<(), ::lensai_core::QueryError>> {
            $s.$field.exec(request, io)
        }

        fn create_node_shell_pod(
            &$s,
            spec: &$crate::NodeShellSpec,
            dry_run: bool,
        ) -> $crate::BoxFuture<Result<::lensai_core::DryRun, ::lensai_core::QueryError>> {
            $s.$field.create_node_shell_pod(spec, dry_run)
        }

        fn delete_node_shell_pod(
            &$s,
            pod: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<Result<(), ::lensai_core::QueryError>> {
            $s.$field.delete_node_shell_pod(pod)
        }

        fn list_node_shell_pods(
            &$s,
            context: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<Vec<::lensai_core::NodeShellPod>>> {
            $s.$field.list_node_shell_pods(context)
        }

        fn forward_pods(
            &$s,
            target: &::lensai_core::ObjectRef,
            remote_port: u16,
        ) -> $crate::BoxFuture<Result<Vec<$crate::ForwardPod>, ::lensai_core::QueryError>> {
            $s.$field.forward_pods(target, remote_port)
        }

        fn port_forward(
            &$s,
            pod: &::lensai_core::ObjectRef,
            remote_port: u16,
            stream: $crate::ForwardStream,
        ) -> $crate::BoxFuture<Result<(), ::lensai_core::QueryError>> {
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
            target: &::lensai_core::ObjectRef,
            _: &str,
            _: &str,
        ) -> $crate::BoxFuture<Result<$crate::ReplacePreview, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_error(target, $msg);
            Box::pin(async move { Err(error) })
        }

        fn replace(
            &self,
            target: &::lensai_core::ObjectRef,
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
        ) -> $crate::BoxFuture<Result<(), ::lensai_core::QueryError>> {
            let error = $crate::unscripted_error(&request.target, $msg);
            Box::pin(async move { Err(error) })
        }

        fn create_node_shell_pod(
            &self,
            spec: &$crate::NodeShellSpec,
            _: bool,
        ) -> $crate::BoxFuture<Result<::lensai_core::DryRun, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_error(&spec.pod(), $msg);
            Box::pin(async move { Err(error) })
        }

        fn delete_node_shell_pod(
            &self,
            pod: &::lensai_core::ObjectRef,
        ) -> $crate::BoxFuture<Result<(), ::lensai_core::QueryError>> {
            let error = $crate::unscripted_error(pod, $msg);
            Box::pin(async move { Err(error) })
        }

        fn list_node_shell_pods(
            &self,
            _: &::lensai_core::ContextId,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<Vec<::lensai_core::NodeShellPod>>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn forward_pods(
            &self,
            target: &::lensai_core::ObjectRef,
            _: u16,
        ) -> $crate::BoxFuture<Result<Vec<$crate::ForwardPod>, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_error(target, $msg);
            Box::pin(async move { Err(error) })
        }

        fn port_forward(
            &self,
            pod: &::lensai_core::ObjectRef,
            _: u16,
            _: $crate::ForwardStream,
        ) -> $crate::BoxFuture<Result<(), ::lensai_core::QueryError>> {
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
            context: &::lensai_core::ContextId,
            scope: ::lensai_core::NamespaceScope,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ReleaseList>> {
            $s.$field.list_releases(context, scope)
        }

        fn get_release(
            &$s,
            release: &::lensai_core::ReleaseRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ReleaseDetail>> {
            $s.$field.get_release(release)
        }

        fn get_release_diff(
            &$s,
            release: &::lensai_core::ReleaseRef,
            from: i64,
            to: i64,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ReleaseDiff>> {
            $s.$field.get_release_diff(release, from, to)
        }

        fn release_now(
            &$s,
            release: &::lensai_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<Option<::lensai_core::ReleaseRow>, ::lensai_core::QueryError>> {
            $s.$field.release_now(release)
        }

        fn release_plan_changes(
            &$s,
            release: &::lensai_core::ReleaseRef,
            op: ::lensai_core::HelmOp,
        ) -> $crate::BoxFuture<Result<::lensai_core::PlanChanges, ::lensai_core::QueryError>> {
            $s.$field.release_plan_changes(release, op)
        }

        fn values_permission(
            &$s,
            release: &::lensai_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<$crate::RevealPermission, ::lensai_core::QueryError>> {
            $s.$field.values_permission(release)
        }

        fn read_values(
            &$s,
            release: &::lensai_core::ReleaseRef,
            revision: i64,
        ) -> $crate::BoxFuture<Result<::lensai_core::SecretValue, ::lensai_core::QueryError>> {
            $s.$field.read_values(release, revision)
        }

        fn helm_info(
            &$s,
        ) -> $crate::BoxFuture<Result<::lensai_core::HelmInfo, ::lensai_core::HelmBlock>> {
            $s.$field.helm_info()
        }

        fn helm_dry_run(
            &$s,
            release: &::lensai_core::ReleaseRef,
            op: ::lensai_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::lensai_core::QueryError>> {
            $s.$field.helm_dry_run(release, op)
        }

        fn helm_run(
            &$s,
            release: &::lensai_core::ReleaseRef,
            op: ::lensai_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::lensai_core::QueryError>> {
            $s.$field.helm_run(release, op)
        }

        fn watch_topology_inputs(
            &$s,
            context: ::lensai_core::ContextId,
            scope: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::TopologyInputs>,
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
            _: &::lensai_core::ContextId,
            _: ::lensai_core::NamespaceScope,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ReleaseList>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn get_release(
            &self,
            _: &::lensai_core::ReleaseRef,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ReleaseDetail>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn get_release_diff(
            &self,
            _: &::lensai_core::ReleaseRef,
            _: i64,
            _: i64,
        ) -> $crate::BoxFuture<::lensai_core::QueryResult<::lensai_core::ReleaseDiff>> {
            Box::pin(async {
                ::lensai_core::QueryResult::Unsupported {
                    reason: ($msg).to_owned(),
                }
            })
        }

        fn release_now(
            &self,
            release: &::lensai_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<Option<::lensai_core::ReleaseRow>, ::lensai_core::QueryError>>
        {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn release_plan_changes(
            &self,
            release: &::lensai_core::ReleaseRef,
            _: ::lensai_core::HelmOp,
        ) -> $crate::BoxFuture<Result<::lensai_core::PlanChanges, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn values_permission(
            &self,
            release: &::lensai_core::ReleaseRef,
        ) -> $crate::BoxFuture<Result<$crate::RevealPermission, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn read_values(
            &self,
            release: &::lensai_core::ReleaseRef,
            _: i64,
        ) -> $crate::BoxFuture<Result<::lensai_core::SecretValue, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn helm_info(
            &self,
        ) -> $crate::BoxFuture<Result<::lensai_core::HelmInfo, ::lensai_core::HelmBlock>> {
            Box::pin(async {
                Err(::lensai_core::HelmBlock::NoHelm {
                    install_hint: ($msg).to_owned(),
                })
            })
        }

        fn helm_dry_run(
            &self,
            release: &::lensai_core::ReleaseRef,
            _: ::lensai_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }

        fn helm_run(
            &self,
            release: &::lensai_core::ReleaseRef,
            _: ::lensai_core::HelmOp,
        ) -> $crate::BoxFuture<Result<String, ::lensai_core::QueryError>> {
            let error = $crate::unscripted_release_error(release, $msg);
            Box::pin(async move { Err(error) })
        }
    };
}

/// The stub for `watch_topology_inputs` for a backend that does not serve it: the watch reports
/// `Unsupported` with `$msg` (default "not scripted"). Split from `unscripted_wave6!` so the
/// lensai backend can implement the topology watch (task H3) while its Helm methods are still
/// stubbed. A backend that serves neither uses both.
#[macro_export]
macro_rules! unscripted_topology {
    () => {
        $crate::unscripted_topology!("not scripted");
    };
    ($msg:expr) => {
        fn watch_topology_inputs(
            &self,
            _: ::lensai_core::ContextId,
            _: ::lensai_core::NamespaceScope,
            sink: $crate::WatchSink<::lensai_core::TopologyInputs>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported($msg) })
        }
    };
}
