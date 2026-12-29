//! The files of the Argani home: its layout, the project registry, tasks, and the task read model.

mod config;
pub(crate) mod error;
mod filesystem;
mod history;
pub(crate) mod jsonl;
mod location;
mod names;
mod registry;
mod slug;
mod snapshot;
mod split;
mod task;
mod task_data;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
mod time;
mod violation;

pub(crate) use config::CATALOG_SCOPES;
pub(crate) use config::minutes as limit_duration;
pub use config::{
    MAXIMUM_SIZE, PROJECT_SCHEMA_VERSION, Project, Risk, Unreadable, parse as parse_project,
};
pub use error::{Error, RegistryProblem, Result, refuse_newer_file, unless_newer};
pub(crate) use error::{at, utf8};
pub use filesystem::UnreliableFilesystem;
pub(crate) use history::HISTORY_FILE;
pub use history::{
    AgentRun, ClaimAction, Column, Entry, Event, History, LinkAction, Outcome, PreviousClaim,
    RunRecord, RunResult, Step, Tokens,
};
pub use location::{ArganiHome, HomeState, SCHEMA_VERSION};
pub(crate) use names::is_project_name;
pub use registry::{ProjectFile, Resolution};
pub use slug::title;
pub use snapshot::TaskSnapshot;
pub use split::{SplitAfter, SplitPart, SplitTasks, split_order};
pub use task::{FoundTask, NewLink, NewTask, PreparedTask, ProjectTasks, TaskCode, TaskFolder};
pub(crate) use task::{request_title, task_number};
pub(crate) use task_data::TASK_FILE;
pub use task_data::{
    CheckedOrigin, DetectedBy, Link, LinkKind, SplitReason, TASK_SCHEMA_VERSION, TaskData,
    message_language,
};
pub use time::Timestamp;
pub(crate) use time::is_date;
pub use violation::Violation;
