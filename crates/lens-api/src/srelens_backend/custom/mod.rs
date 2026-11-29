//! Custom resources: discovery of the kinds, and lists of a kind's instances with the printer
//! columns the server evaluates (Wave 4, task P).

mod discover;
mod objects;
mod table;
mod watch;

#[cfg(test)]
mod tests;

pub(in crate::srelens_backend) use discover::discover;
pub(in crate::srelens_backend) use objects::{convert, watch_objects};
pub(in crate::srelens_backend) use watch::watch_custom;
