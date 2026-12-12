//! Permissions (Wave 40, area 2): the reads behind the screen and the pure views over them. Each
//! read is made once when the screen is opened; the screen reads again only when the user asks
//! (F5). Nothing here watches.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use kubecortex_core::{
    ContextId, Effective, Flag, Identity, MergedRule, QueryResult, RbacObjects, RulesReview,
    Subject, UrlRule, effective, flags, merge_review,
};
use std::sync::Arc;

/// What a subject is granted, computed from the RBAC objects, and the broad-access flags of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessView {
    /// Bindings, merged rules and roles that gave none.
    pub effective: Effective,
    /// The flags over the merged rules.
    pub flags: Vec<Flag>,
}

/// What the API server says the current user may do in one namespace, in the shape of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewView {
    /// Merged resource rules, each scoped to the namespace asked and with no source.
    pub rules: Vec<MergedRule>,
    /// Merged non-resource rules.
    pub urls: Vec<UrlRule>,
    /// The flags over those rules.
    pub flags: Vec<Flag>,
}

impl Api {
    /// Reads the RBAC objects of the cluster, once (IR-16).
    pub fn permission_objects(&self, context: &ContextId) -> Ticket<QueryResult<RbacObjects>> {
        let span = tracing::info_span!("permission_objects", context = %context);
        let read = self.backend.rbac_objects(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// `SelfSubjectRulesReview` for the current user in `namespace`, once.
    pub fn my_rules(
        &self,
        context: &ContextId,
        namespace: &str,
    ) -> Ticket<QueryResult<RulesReview>> {
        let span = tracing::info_span!("my_rules", context = %context, namespace);
        let read = self.backend.rules_review(context, namespace.to_owned());
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// `SelfSubjectReview`: who the API server says the current user is, once.
    pub fn my_identity(&self, context: &ContextId) -> Ticket<QueryResult<Identity>> {
        let span = tracing::info_span!("my_identity", context = %context);
        let read = self.backend.self_identity(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// What `subject` is granted by `objects`. Pure: no call is made.
    #[must_use]
    pub fn access_of(&self, objects: &RbacObjects, subject: &Subject) -> AccessView {
        let effective = effective(subject, objects);
        let flags = flags(&effective.rules);
        AccessView { effective, flags }
    }

    /// The rows and flags of a rules review. Pure: no call is made.
    #[must_use]
    pub fn review_view(&self, review: &RulesReview) -> ReviewView {
        let (rules, urls) = merge_review(review);
        let flags = flags(&rules);
        ReviewView { rules, urls, flags }
    }
}
