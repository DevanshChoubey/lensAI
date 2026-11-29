//! External Secrets reads and the `ExternalSecret` create (Wave 11). Presence reuses the Wave 10
//! probe; objects come through `Api<DynamicObject>`; Secrets are listed as metadata only and pods
//! are reduced to the Secret names they use at once. No Secret value is requested, kept, logged
//! or returned (rule D7).

mod create;
mod read;

pub(super) use create::{create, create_dry_run};
pub(super) use read::read;
