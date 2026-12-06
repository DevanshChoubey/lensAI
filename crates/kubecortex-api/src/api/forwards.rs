//! `Api::start_forward`, `Api::forwards` and the controls (rules A2, D4). A forward listens on
//! 127.0.0.1 only and survives context switches; it stops when asked, when its context is
//! closed by the user, or when the `Api` is dropped.

use super::Api;
use crate::forward::{Forward, check_request};
use kubecortex_core::{
    ContextId, ForwardId, ForwardRequest, ForwardState, ForwardSummary, QueryError,
};
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

impl Api {
    /// Starts forwarding `request.local_port` (or a free port on 127.0.0.1) to the target's
    /// port. Returns at once with the handle; the forward is `Starting` until the listener is
    /// bound and a ready pod found (rule D1). A busy local port is `Failed`, never another port.
    ///
    /// # Errors
    ///
    /// The request is refused before anything is bound when the target is not a pod or a
    /// service, has no namespace, or a port is 0.
    pub fn start_forward(&self, request: ForwardRequest) -> Result<Forward, Box<QueryError>> {
        if let Some(error) = check_request(&request) {
            return Err(Box::new(error));
        }
        let id = ForwardId(self.next_forward.fetch_add(1, Ordering::AcqRel));
        let forward = Forward::new(
            id,
            request,
            self.clock.now(),
            ForwardState::Starting,
            Arc::clone(&self.repaint),
        );
        let span = tracing::info_span!("forward", id = id.0);
        let task = self.handle().map(|handle| {
            handle.spawn(tracing::Instrument::instrument(
                forward.run(Arc::clone(&self.backend), self.forward_recheck),
                span,
            ))
        });
        forward.attach(task);
        self.forward_list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(forward.clone());
        Ok(forward)
    }

    /// Every forward, oldest first, including stopped and failed ones until forgotten.
    pub fn forwards(&self) -> Vec<ForwardSummary> {
        self.forward_handles()
            .iter()
            .map(Forward::summary)
            .collect()
    }

    /// The handles behind [`Api::forwards`], for a screen that polls their generation.
    pub fn forward_handles(&self) -> Vec<Forward> {
        self.forward_list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Stops one forward. It stays listed as `Stopped` until forgotten.
    pub fn stop_forward(&self, id: ForwardId) {
        for forward in self.forward_handles() {
            if forward.id() == id {
                forward.stop();
            }
        }
    }

    /// Stops every forward bound to `context` (the user closed the context).
    pub fn stop_forwards_for(&self, context: &ContextId) {
        for forward in self.forward_handles() {
            if forward.summary().context() == context {
                forward.stop();
            }
        }
    }

    /// Removes a stopped or failed forward from the list. A live one is stopped first.
    pub fn forget_forward(&self, id: ForwardId) {
        self.stop_forward(id);
        self.forward_list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|forward| forward.id() != id);
    }

    /// How often forwards recheck that their pod is still ready. Applies to forwards started
    /// afterwards.
    pub fn set_forward_recheck(&mut self, every: Duration) {
        self.forward_recheck = every;
    }

    /// Adds a forward with a scripted state and no listener, aged `age`, for the demo and tests
    /// (the fixture's "Port forwards" rows).
    #[cfg(feature = "fixtures")]
    pub fn add_scripted_forward(
        &self,
        request: ForwardRequest,
        state: ForwardState,
        age: Duration,
    ) -> Forward {
        let id = ForwardId(self.next_forward.fetch_add(1, Ordering::AcqRel));
        let now = self.clock.now();
        let opened = now.checked_sub(age).unwrap_or(now);
        let forward = Forward::new(id, request, opened, state, Arc::clone(&self.repaint));
        self.forward_list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(forward.clone());
        forward
    }
}

impl Api {
    /// Stops every forward; called when the `Api` is dropped.
    pub(super) fn stop_all_forwards(&self) {
        for forward in self.forward_handles() {
            forward.stop();
        }
    }
}
