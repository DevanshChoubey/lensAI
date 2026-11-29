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
            context: ::lens_core::ContextId,
            kind: ::lens_core::ResourceKind,
            scope: ::lens_core::NamespaceScope,
            sink: $crate::WatchSink<::lens_core::KindRow>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_kind(context, kind, scope, sink)
        }

        fn get_kind_detail(
            &$s,
            target: &::lens_core::ObjectRef,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<::lens_core::KindDetail>> {
            $s.$field.get_kind_detail(target)
        }

        fn watch_secrets(
            &$s,
            context: ::lens_core::ContextId,
            scope: ::lens_core::NamespaceScope,
            sink: $crate::WatchSink<::lens_core::SecretRow>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_secrets(context, scope, sink)
        }

        fn get_secret(
            &$s,
            target: &::lens_core::ObjectRef,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<::lens_core::SecretRow>> {
            $s.$field.get_secret(target)
        }

        fn discover(
            &$s,
            context: &::lens_core::ContextId,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<Vec<::lens_core::ApiGroupKinds>>> {
            $s.$field.discover(context)
        }

        fn watch_custom(
            &$s,
            context: ::lens_core::ContextId,
            crd: ::lens_core::CrdKind,
            scope: ::lens_core::NamespaceScope,
            sink: $crate::WatchSink<::lens_core::CustomList>,
        ) -> $crate::BoxFuture {
            $s.$field.watch_custom(context, crd, scope, sink)
        }

        fn node_metrics(
            &$s,
            context: &::lens_core::ContextId,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<Vec<::lens_core::NodeUsage>>> {
            $s.$field.node_metrics(context)
        }

        fn server_version(
            &$s,
            context: &::lens_core::ContextId,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<String>> {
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
            target: &::lens_core::ObjectRef,
            key: &str,
        ) -> $crate::BoxFuture<Result<$crate::RevealCheck, ::lens_core::QueryError>> {
            $s.$field.prepare_reveal(target, key)
        }

        fn reveal_secret_key(
            &$s,
            target: &::lens_core::ObjectRef,
            key: &str,
            resource_version: &str,
        ) -> $crate::BoxFuture<Result<::lens_core::SecretValue, ::lens_core::QueryError>> {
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
            _: ::lens_core::ContextId,
            _: ::lens_core::ResourceKind,
            _: ::lens_core::NamespaceScope,
            sink: $crate::WatchSink<::lens_core::KindRow>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn get_kind_detail(
            &self,
            _: &::lens_core::ObjectRef,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<::lens_core::KindDetail>> {
            Box::pin(async {
                ::lens_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn watch_secrets(
            &self,
            _: ::lens_core::ContextId,
            _: ::lens_core::NamespaceScope,
            sink: $crate::WatchSink<::lens_core::SecretRow>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn get_secret(
            &self,
            _: &::lens_core::ObjectRef,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<::lens_core::SecretRow>> {
            Box::pin(async {
                ::lens_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn prepare_reveal(
            &self,
            target: &::lens_core::ObjectRef,
            _: &str,
        ) -> $crate::BoxFuture<Result<$crate::RevealCheck, ::lens_core::QueryError>> {
            let error = ::lens_core::QueryError {
                kind: ::lens_core::QueryErrorKind::Other,
                target: ::lens_core::Target {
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
            target: &::lens_core::ObjectRef,
            _: &str,
            _: &str,
        ) -> $crate::BoxFuture<Result<::lens_core::SecretValue, ::lens_core::QueryError>> {
            let error = ::lens_core::QueryError {
                kind: ::lens_core::QueryErrorKind::Other,
                target: ::lens_core::Target {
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
            _: &::lens_core::ContextId,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<Vec<::lens_core::ApiGroupKinds>>> {
            Box::pin(async {
                ::lens_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn watch_custom(
            &self,
            _: ::lens_core::ContextId,
            _: ::lens_core::CrdKind,
            _: ::lens_core::NamespaceScope,
            sink: $crate::WatchSink<::lens_core::CustomList>,
        ) -> $crate::BoxFuture {
            Box::pin(async move { sink.unsupported("not scripted") })
        }

        fn node_metrics(
            &self,
            _: &::lens_core::ContextId,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<Vec<::lens_core::NodeUsage>>> {
            Box::pin(async {
                ::lens_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }

        fn server_version(
            &self,
            _: &::lens_core::ContextId,
        ) -> $crate::BoxFuture<::lens_core::QueryResult<String>> {
            Box::pin(async {
                ::lens_core::QueryResult::Unsupported {
                    reason: "not scripted".to_owned(),
                }
            })
        }
    };
}
