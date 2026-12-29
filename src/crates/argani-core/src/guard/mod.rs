//! The guard of the Argani home (PRD-06): neutral events in, `allow`, `deny`, or `none` out.
//! It knows nothing about the hook format of a CLI agent and writes nothing.

mod claims;
#[cfg(test)]
mod corpus {
    mod tests;
}
mod path;
mod project;
mod shell;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
mod write;

use std::path::PathBuf;

pub(crate) use claims::readable_session_claims;
pub use claims::{SessionClaim, is_bound, session_claims};
pub use project::{ProjectInfo, project_info, task_language};
pub use shell::{Installation, ShellEvent, allows_shell, failed_shell, refuse_shell};
pub use write::{Change, Target, failed_write, judge_read, judge_write, locate};

/// Who caused an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller<'a> {
    Main,
    /// The full name of the subagent.
    Subagent(&'a str),
    /// The hook reader cannot tell agents apart.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor<'a> {
    /// The session of the CLI agent.
    pub session: Option<&'a str>,
    pub caller: Caller<'a>,
}

/// The rule that refuses something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    BinaryOnly,
    HumanNotes,
    TaskCancelled,
    NoAgentRun,
    ClaimSchemaNewer,
    ClaimNotHeld,
    AgentNotRunning,
    /// The files that the running runs of this agent may write.
    NotYourOutput(Vec<String>),
    VerdictLine,
    StatusChanged,
    ContentUnknown,
    GuardError,
    ShellTouchesHome,
    TextMarkerLine,
    FromSkillForm,
}

impl Rule {
    /// The key written to the event log, never translated.
    pub fn name(&self) -> &'static str {
        match self {
            Self::BinaryOnly => "binary-only",
            Self::HumanNotes => "human-notes",
            Self::TaskCancelled => "task-cancelled",
            Self::NoAgentRun => "no-agent-run",
            Self::ClaimSchemaNewer => "claim-schema-newer",
            Self::ClaimNotHeld => "claim-not-held",
            Self::AgentNotRunning => "agent-not-running",
            Self::NotYourOutput(_) => "not-your-output",
            Self::VerdictLine => "verdict-line",
            Self::StatusChanged => "status-changed",
            Self::ContentUnknown => "content-unknown",
            Self::GuardError => "guard-error",
            Self::ShellTouchesHome => "shell-touches-home",
            Self::TextMarkerLine => "text-marker-line",
            Self::FromSkillForm => "from-skill-form",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denial {
    pub rule: Rule,
    /// The real target of a write, or the first path of the home that a command writes.
    pub path: String,
    /// Whether the refusal is a `write-denied` event; not in a home that must not be written.
    pub logged: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(Denial),
    /// No opinion: the permission rules of the CLI agent apply.
    None,
}

impl Decision {
    pub(crate) fn deny(rule: Rule, path: impl Into<String>) -> Self {
        Self::Deny(Denial {
            rule,
            path: path.into(),
            logged: true,
        })
    }
}

/// The task folder that a path lies in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPath {
    pub project: String,
    pub number: u64,
    pub folder: PathBuf,
    /// Below the folder, with `/` separators.
    pub relative: String,
}
