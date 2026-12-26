//! `history.jsonl`: the append-only history of one task (FR-BRD-012). Only the binary writes it,
//! under the task lock; hooks and read-only views never do.

#[cfg(test)]
mod tests;

use std::io;
use std::path::Path;
use std::time::SystemTime;

use argani_platform::file;
use argani_platform::lock::LockGuard;
use serde::{Deserialize, Serialize};

use super::error::{Result, at};
use super::jsonl;
use super::split::SplitPart;
use super::task_data::{DetectedBy, Link};
use super::time::Timestamp;

pub(crate) const HISTORY_FILE: &str = "history.jsonl";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Column {
    Intake,
    Spec,
    Build,
    Review,
    Approve,
    #[serde(rename = "Needs human")]
    NeedsHuman,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClaimAction {
    Acquire,
    Release,
    Takeover,
}

/// The claim that this entry ended: it was taken over, or it was past its limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviousClaim {
    pub previous_session: String,
    pub previous_last_activity_at: Timestamp,
}

/// What makes two "run this agent" steps the same step (FR-BRD-014), and nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub role: String,
    /// Full name of the component, project subagent, or skill.
    pub agent: String,
    pub mode: Option<String>,
    pub paths: Option<Vec<String>>,
    pub scope: Option<String>,
    pub criteria: Option<Vec<String>>,
    pub stage: String,
    pub round: Option<u32>,
    pub revision: u32,
}

impl Step {
    /// `paths` and `criteria` are sets; a missing value equals only a missing one.
    pub fn is_same_as(&self, other: &Step) -> bool {
        let ordered = |step: &Step| {
            let mut step = step.clone();
            for list in [&mut step.paths, &mut step.criteria].into_iter().flatten() {
                list.sort();
                list.dedup();
            }
            step
        };
        ordered(self) == ordered(other)
    }
}

/// What is known about an agent run when it starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    pub run: u32,
    #[serde(flatten)]
    pub step: Step,
    pub model: Option<String>,
    pub started_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_creation: u64,
    pub cache_read: u64,
    pub total: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Ended,
    Abandoned,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    #[serde(flatten)]
    pub run: AgentRun,
    pub session: String,
    pub ended_at: Option<Timestamp>,
    pub duration_ms: Option<u64>,
    pub tokens: Option<Tokens>,
    pub outcome: Outcome,
    pub invocation_failed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunResult {
    Passed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkAction {
    Set,
    Changed,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Stage {
        stage: String,
        column: Column,
        reason: Option<String>,
    },
    Claim {
        action: ClaimAction,
        session: String,
        #[serde(flatten)]
        previous: Option<PreviousClaim>,
    },
    Run(Box<RunRecord>),
    RunResult {
        run: u32,
        result: RunResult,
        violations: Vec<String>,
    },
    BuildStarted,
    TimeLimitExceeded {
        limit_minutes: u64,
        used_minutes: u64,
    },
    TimeLimitChanged {
        from_minutes: u64,
        to_minutes: u64,
    },
    Split {
        revision: u32,
        parts: Vec<SplitPart>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cannot_split: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        criteria_count: Option<u32>,
    },
    Link {
        action: LinkAction,
        continues: Option<Link>,
        by: DetectedBy,
    },
    EmptyChange {
        round: u32,
        revision: u32,
    },
    Notice {
        /// A catalog key.
        key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        criteria: Option<Vec<String>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// When the binary recorded the entry.
    pub ts: Timestamp,
    #[serde(flatten)]
    pub event: Event,
}

/// The readable entries in file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub entries: Vec<Entry>,
    /// Damaged lines, unknown kinds, and invalid times (`data-line-skipped`).
    pub skipped_lines: usize,
}

impl History {
    /// A task whose file was removed has an empty history.
    pub fn read(folder: &Path) -> Result<Self> {
        let path = folder.join(HISTORY_FILE);
        jsonl::read(&path)
            .map(|(entries, skipped_lines)| Self {
                entries,
                skipped_lines,
            })
            .map_err(at(&path))
    }

    /// Adds one entry durably. The guard is the task lock.
    pub fn append(
        folder: &Path,
        _task_lock: &LockGuard<'_>,
        now: SystemTime,
        event: Event,
    ) -> Result<()> {
        Self::append_unlocked(folder, now, event).map_err(at(&folder.join(HISTORY_FILE)))
    }

    /// For the folder of a task that no other process can see yet.
    pub(super) fn append_unlocked(folder: &Path, now: SystemTime, event: Event) -> io::Result<()> {
        let entry = Entry {
            ts: now.into(),
            event,
        };
        serde_json::to_string(&entry)
            .map_err(io::Error::from)
            .and_then(|line| file::append_line(&folder.join(HISTORY_FILE), &line, true))
    }

    /// Adds a `stage` entry when the stage, column, or reason differs from the last one;
    /// `true` when it was added. The guard is the task lock.
    pub fn record_stage(
        folder: &Path,
        task_lock: &LockGuard<'_>,
        now: SystemTime,
        stage: &str,
        column: Column,
        reason: Option<&str>,
    ) -> Result<bool> {
        let event = Event::Stage {
            stage: stage.to_owned(),
            column,
            reason: reason.map(str::to_owned),
        };
        let history = Self::read(folder)?;
        let last = history
            .entries
            .iter()
            .rev()
            .find(|entry| matches!(entry.event, Event::Stage { .. }));
        let changed = last.is_none_or(|entry| entry.event != event);
        if changed {
            Self::append(folder, task_lock, now, event)?;
        }
        Ok(changed)
    }
}
