//! The actions that write the files of a task and of a project.

mod aftermath;
mod approval;
mod direction;
mod entry;
mod framework;
mod journal;
mod links;
mod long;
pub mod redaction;
mod snapshot;
mod spec_check;
mod split;
#[cfg(test)]
mod testing;
mod time_limit;
mod waiting;
#[cfg(test)]
mod walk;

pub use direction::{Target, Via, cancel_reason};
pub use framework::{Actions, Error, Refusal, Result};
pub use journal::Pending;
pub use links::{LinkChange, LinkReport};
pub use snapshot::SnapshotOutcome;
pub use split::SplitReport;
pub use waiting::{Answer, AnswerProblem, OpenEntry, QuestionReply, Reply};
