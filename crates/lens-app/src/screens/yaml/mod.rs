//! The Edit YAML screen (`SCREENS.yaml` in `design/mock/index.html`).
//!
//! It reads the object with `Api::get_yaml`, asks for a dry run with `Api::prepare_apply` and
//! hands the plan to the shared confirmation, which sends it through `Api::apply`, the gate
//! (rules A4, A5). Edit and Diff views with YAML colours, the Checks panel, What changes and the
//! conflict view are drawn from what the plan carries; the screen works out nothing about the
//! cluster itself (rule C5). A plan is bound to the exact text it was prepared for, and unknown
//! fields are kept as typed (rule A9).

mod code;
mod highlight;
mod panel;
mod state;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use state::Editor;
pub(crate) use view::show;
