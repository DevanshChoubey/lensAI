//! Wave 11 Secret sync (External Secrets), the `lensai-api` half: the backend seam (three
//! trait methods, expanded by macros so the shared files stay small) and the create plan.
//! The engine is `lensai_core::esync`; the reads are in `kube_backend::esync` and the fixture's
//! in `fixture_backend::esync`; the `Api` methods are in `api::esync`.

mod create;

pub use create::EsyncCreatePlan;
pub(crate) use create::kind_refusal;
#[cfg(feature = "fixtures")]
pub(crate) use create::refused_error;

/// The trait methods, expanded inside `trait ClusterBackend` (all defaulted: "not wired yet").
macro_rules! esync_trait_methods {
    () => {
        /// Wave 11: reads the External Secrets objects of `scope` (stores, `ExternalSecrets`,
        /// `ClusterExternalSecrets`), the metadata of the Secrets and the Secret uses of the pods,
        /// at the version the cluster serves (`v1`, else `v1beta1`), or says why it cannot: not
        /// installed, not readable, an unsupported version. Never reads a Secret's data
        /// (rule D7). Default: `Unsupported`.
        fn esync_read(
            &self,
            _context: &lensai_core::ContextId,
            _scope: lensai_core::NamespaceScope,
        ) -> $crate::backend::BoxFuture<lensai_core::QueryResult<lensai_core::esync::EsyncRead>> {
            $crate::backend::not_wired()
        }

        /// Wave 11: a server dry run (`dryRun=All`) of creating the `ExternalSecret` `body`. A
        /// server that refuses it is `Ok` with `DryRun::Rejected`. Creates nothing. Default:
        /// `NotOffered`, so the gate refuses.
        fn esync_create_dry_run(
            &self,
            _target: &lensai_core::esync::CreateTarget,
            _body: &serde_json::Value,
        ) -> $crate::backend::BoxFuture<Result<lensai_core::DryRun, lensai_core::QueryError>> {
            Box::pin(async {
                Ok(lensai_core::DryRun::NotOffered {
                    reason: "not wired yet".to_owned(),
                })
            })
        }

        /// Wave 11: creates the `ExternalSecret` `body` as field manager `lensai`. `Api` calls it
        /// only after its gate passed. An object that already exists is a failure, never an
        /// overwrite. Default: `Cancelled`, nothing sent.
        fn esync_create(
            &self,
            _target: &lensai_core::esync::CreateTarget,
            _body: &serde_json::Value,
        ) -> $crate::backend::BoxFuture<lensai_core::ActionOutcome> {
            Box::pin(async {
                lensai_core::ActionOutcome::Cancelled {
                    reason: "not wired yet".to_owned(),
                }
            })
        }
    };
}

/// The lensai implementation, expanded inside `impl ClusterBackend for KubeBackend`.
macro_rules! esync_kube_methods {
    () => {
        fn esync_read(
            &self,
            context: &lensai_core::ContextId,
            scope: lensai_core::NamespaceScope,
        ) -> BoxFuture<QueryResult<lensai_core::esync::EsyncRead>> {
            esync::read(Arc::clone(&self.cache), context, scope)
        }

        fn esync_create_dry_run(
            &self,
            target: &lensai_core::esync::CreateTarget,
            body: &serde_json::Value,
        ) -> BoxFuture<Result<lensai_core::DryRun, lensai_core::QueryError>> {
            esync::create_dry_run(Arc::clone(&self.cache), target, body)
        }

        fn esync_create(
            &self,
            target: &lensai_core::esync::CreateTarget,
            body: &serde_json::Value,
        ) -> BoxFuture<lensai_core::ActionOutcome> {
            esync::create(Arc::clone(&self.cache), target, body)
        }
    };
}

/// The fixture implementation, expanded inside `impl ClusterBackend for FixtureBackend`.
#[cfg(feature = "fixtures")]
macro_rules! esync_fixture_methods {
    () => {
        fn esync_read(
            &self,
            context: &lensai_core::ContextId,
            scope: lensai_core::NamespaceScope,
        ) -> $crate::backend::BoxFuture<lensai_core::QueryResult<lensai_core::esync::EsyncRead>> {
            let result = self.esync_read_fixture(context, &scope);
            let hold = self.held();
            Box::pin(async move {
                if let Some(gate) = hold {
                    gate.opened().await;
                }
                result
            })
        }

        fn esync_create_dry_run(
            &self,
            target: &lensai_core::esync::CreateTarget,
            body: &serde_json::Value,
        ) -> $crate::backend::BoxFuture<Result<lensai_core::DryRun, lensai_core::QueryError>> {
            let result = self.esync_create_dry_run_fixture(target, body);
            Box::pin(async move { result })
        }

        fn esync_create(
            &self,
            target: &lensai_core::esync::CreateTarget,
            body: &serde_json::Value,
        ) -> $crate::backend::BoxFuture<lensai_core::ActionOutcome> {
            let outcome = self.esync_create_fixture(target, body);
            Box::pin(async move { outcome })
        }
    };
}
