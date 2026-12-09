//! Triage and Explain more (Wave 33, design sections 3, 4 and 6). A command the user chose reads a
//! masked brief on stdin and prints an answer; the app reads only that answer. Headless: nothing
//! here draws, and nothing here knows a model's name beyond the preset table.
//!
//! - [`brief`]: what the command is told about an issue (allowlisted, masked).
//! - [`command`]: the presets, their flags, and the environment a run gets.
//! - [`runner`]: one contained child process: empty temp dir, cleared env, stdin only, timeout, cancel.
//! - [`verdict`]: the printed answer into [`kubecortex_core::sre::TriageResult`], or nothing.
//! - [`limits`]: runs per hour, and the queue of issues waiting for the next window.
//! - [`service`]: one run at a time, Triage now, Explain more, Test command.

pub mod brief;
pub mod command;
pub mod limits;
pub mod runner;
pub mod service;
#[cfg(test)]
pub(crate) mod tests_brief;
#[cfg(test)]
mod tests_command;
#[cfg(test)]
mod tests_limits;
#[cfg(test)]
#[cfg(unix)]
mod tests_runner;
#[cfg(test)]
#[cfg(unix)]
mod tests_service;
#[cfg(test)]
mod tests_verdict;
mod text;
pub mod verdict;
