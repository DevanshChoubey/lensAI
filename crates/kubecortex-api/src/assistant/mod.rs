//! The assistant's engine side (Wave 7): key storage, the closed set of reads, answers built from
//! them with citations, and proposals. The model supplies text only; the engine makes every
//! source, freshness and proposal (rules A1, A2, A10, D6, D7).
//!
//! Step 0 freezes the interfaces. Reads are not wired to the screens' data yet and no real
//! provider is built from settings (A7): [`AssistantParts`] is empty until then, so a send
//! answers `NoProvider`, and the fixture parts play the mock's states.

mod cite;
#[cfg(any(test, feature = "fixtures"))]
mod fixture;
mod key;
mod parts_backend;
mod provider;
mod turn;
mod vault;

#[cfg(test)]
mod tests_pins;
#[cfg(test)]
mod tests_titles;
#[cfg(test)]
mod tests_turn_guard;

#[cfg(feature = "fixtures")]
pub use fixture::{FIXTURE_HOST, FixtureHandle, FixtureScript};
pub use key::ApiKey;
pub use provider::{HttpProvider, ProviderBuildError, ProviderConfig};
pub use turn::{AssistantInput, TurnPoll, TurnTicket};
pub(crate) use turn::{Done, ErrorSlot, TurnInput, TurnShared, drive, provider_error};
pub use vault::{KeyError, KeyVault};

use crate::reads::ReadSource;
use kubecortex_llm::Provider;
use std::sync::Arc;

/// What the assistant talks to: the model's provider, where its typed failures are left, the
/// source of reads, and the host to name in answers. Opaque: `Api::with_assistant` takes it.
pub struct AssistantParts {
    pub(crate) provider: Option<Arc<dyn Provider>>,
    pub(crate) errors: ErrorSlot,
    pub(crate) reads: Arc<dyn ReadSource>,
    pub(crate) host: Option<String>,
}

impl Default for AssistantParts {
    fn default() -> Self {
        Self {
            provider: None,
            errors: ErrorSlot::default(),
            reads: Arc::new(crate::reads::LiveReads::default()),
            host: None,
        }
    }
}

impl std::fmt::Debug for AssistantParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssistantParts")
            .field("provider", &self.provider.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, feature = "fixtures"))]
impl AssistantParts {
    /// The fixture assistant of `handle`: the scripted model and the fictional reads.
    pub fn from_fixture(handle: &fixture::FixtureHandle) -> Self {
        Self {
            provider: Some(handle.provider()),
            errors: handle.errors(),
            reads: handle.reads(),
            host: Some(fixture::FIXTURE_HOST.to_owned()),
        }
    }
}
