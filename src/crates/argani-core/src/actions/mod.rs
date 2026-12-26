//! The actions that write the files of a task and of a project.

mod approval;
mod direction;
mod framework;
#[cfg(test)]
mod framework_tests;
mod long;
pub mod redaction;
mod spec_check;
#[cfg(test)]
mod testing;

pub use direction::{Target, Via};
pub use framework::{Actions, Error, Refusal, Result};
