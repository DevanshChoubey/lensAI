//! The backend trait method for the scaling views (Wave 11), kept in its own file and expanded
//! inside `trait ClusterBackend` so the shared `backend.rs` gains one line.

/// `scaling_inputs`, with a default of `Unsupported` (rule A1: not wired is not empty).
macro_rules! scaling_trait_methods {
    () => {
        /// Wave 11: everything the scaling views need from `context` in one read: workloads, HPAs,
        /// VPAs, KEDA, Karpenter, unschedulable pods and the events about them. Each tool is its
        /// own [`kubecortex_core::ToolRead`], so "not installed" and "not readable" stay distinct from
        /// "none". Default: `Unsupported`.
        fn scaling_inputs(
            &self,
            _context: &kubecortex_core::ContextId,
        ) -> BoxFuture<kubecortex_core::QueryResult<kubecortex_core::ScalingInputs>> {
            Box::pin(async {
                kubecortex_core::QueryResult::Unsupported {
                    reason: "not wired yet".to_owned(),
                }
            })
        }
    };
}
