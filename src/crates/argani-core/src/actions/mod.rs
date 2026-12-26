//! The actions that write the files of a task and of a project.

mod aftermath;
mod approval;
mod direction;
mod entry;
mod framework;
mod journal;
mod long;
pub mod redaction;
mod spec_check;
#[cfg(test)]
mod testing;
mod time_limit;
mod waiting;

pub use direction::{Target, Via};
pub use framework::{Actions, Error, Refusal, Result};
pub use journal::Pending;
pub use waiting::{Answer, AnswerProblem, QuestionReply, Reply};
