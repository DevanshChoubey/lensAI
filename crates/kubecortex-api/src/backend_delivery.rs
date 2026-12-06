//! The backend methods of the Wave 10 delivery screens (Argo CD, Flux, Argo Rollouts), kept in
//! one place so the trait in `backend.rs` gains one line. Every default says "not wired yet"
//! (rule A1): a backend that does not override a method is unsupported, never empty.

/// Expands to the delivery methods of `ClusterBackend`, with their defaults.
macro_rules! delivery_trait_methods {
    () => {
        /// Wave 10: reads one custom object fresh (metadata, spec, status; never `data`),
        /// for a detail or to bind an action to its current resource version.
        fn get_custom_object(
            &self,
            _context: &kubecortex_core::ContextId,
            _crd: &kubecortex_core::CrdKind,
            _namespace: Option<&str>,
            _name: &str,
        ) -> crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::CustomObject>>
        {
            crate::backend::not_wired()
        }

        /// Wave 10: like `prepare_merge_patch`, sent to the `status` subresource. A custom
        /// resource with a status subresource ignores `status` in a main-resource patch.
        fn prepare_status_patch(
            &self,
            _target: &kubecortex_core::GatedPatchTarget,
            _resource_version: &str,
            _patch: &serde_json::Value,
        ) -> crate::backend::BoxFuture<Result<kubecortex_core::DryRun, kubecortex_core::QueryError>>
        {
            Box::pin(async {
                Ok(kubecortex_core::DryRun::NotOffered {
                    reason: "not wired yet".to_owned(),
                })
            })
        }

        /// Wave 10: like `gated_merge_patch`, sent to the `status` subresource.
        fn gated_status_patch(
            &self,
            _target: &kubecortex_core::GatedPatchTarget,
            _resource_version: &str,
            _patch: &serde_json::Value,
        ) -> crate::backend::BoxFuture<kubecortex_core::ActionOutcome> {
            Box::pin(async {
                kubecortex_core::ActionOutcome::Cancelled {
                    reason: "not wired yet".to_owned(),
                }
            })
        }

        /// Wave 10: Argo CD's tracking method, read from its `argocd-cm` `ConfigMap`. `Unknown`
        /// (with a reason) when it is not found, not unique, not readable or not set.
        fn argo_tracking(
            &self,
            _context: &kubecortex_core::ContextId,
        ) -> crate::backend::BoxFuture<
            kubecortex_core::QueryResult<kubecortex_core::TrackingKnowledge>,
        > {
            crate::backend::not_wired()
        }

        /// Wave 10: the Argo CD repository, credential-template and cluster Secrets, metadata
        /// only: the backend keeps the allowed keys and drops every other value (rule D7).
        fn argo_secrets(
            &self,
            _context: &kubecortex_core::ContextId,
        ) -> crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::ArgoSecrets>> {
            crate::backend::not_wired()
        }

        /// Wave 10: the labels and annotations of one object, for "Managed by".
        fn object_marks(
            &self,
            _target: &kubecortex_core::ObjectRef,
        ) -> crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::ObjectMarks>> {
            crate::backend::not_wired()
        }

        /// Wave 10: whether each of `probes` is installed, in the order given.
        fn delivery_kinds(
            &self,
            _context: &kubecortex_core::ContextId,
            _probes: Vec<kubecortex_core::KindProbe>,
        ) -> crate::backend::BoxFuture<
            kubecortex_core::QueryResult<Vec<kubecortex_core::KindPresence>>,
        > {
            crate::backend::not_wired()
        }
    };
}
