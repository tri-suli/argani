//! `ledger.jsonl`: the append-only journal of the Argani home, which keeps what has to outlive a
//! deleted folder (FR-BRD-027). Every write names the lock that the caller holds.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs;
use std::io;

use argani_platform::lock::{Lock, LockGuard};
use argani_platform::{clock, file};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::home::{
    ArganiHome, Error, LinkKind, Project, Result, TaskCode, TaskFolder, at, is_project_name,
};

pub const LEDGER_SCHEMA_VERSION: u64 = 1;

/// The task that a task continues.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continuation {
    pub code: String,
    pub kind: LinkKind,
}

/// What stays known about a task when its folder is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSummary {
    pub code: String,
    pub project: String,
    pub title: String,
    pub column: String,
    pub created_at: String,
    pub done_at: Option<String>,
    pub cancelled: bool,
    pub continues: Option<Continuation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Entry {
    TaskNumber {
        prefix: String,
        project: String,
        number: u64,
    },
    TaskSummary(TaskSummary),
    TaskMissing {
        code: String,
        project: String,
    },
    /// The counts of one event log file, written before the file is deleted.
    EventsSummary {
        date: String,
        month: String,
        counts: BTreeMap<String, u64>,
    },
    EventsCleanup {
        date: String,
        deleted: u64,
    },
}

#[derive(Serialize)]
struct Line<'a> {
    ts: &'a str,
    #[serde(rename = "schemaVersion")]
    schema_version: u64,
    #[serde(flatten)]
    entry: &'a Entry,
}

/// What the ledger says about one task.
#[derive(Clone, Copy, Debug, Default)]
pub struct TaskState<'a> {
    pub summary: Option<&'a TaskSummary>,
    /// The folder was found gone after the last summary.
    pub missing: bool,
}

/// The entries in the order in which they were written.
#[derive(Debug, Default)]
pub struct Ledger {
    pub entries: Vec<Entry>,
    /// The length of the file that was read.
    pub bytes: u64,
    /// Damaged, unknown, and newer lines (`data-line-skipped`).
    pub skipped_lines: usize,
}

impl Ledger {
    /// Prefix, project, and number of every `task-number` entry.
    pub fn task_numbers(&self) -> impl Iterator<Item = (&str, &str, u64)> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::TaskNumber {
                prefix,
                project,
                number,
            } => Some((prefix.as_str(), project.as_str(), *number)),
            _ => None,
        })
    }

    /// Every task with a summary or a missing mark, by project and code.
    pub fn tasks(&self) -> BTreeMap<(&str, &str), TaskState<'_>> {
        let mut tasks: BTreeMap<_, TaskState<'_>> = BTreeMap::new();
        for entry in &self.entries {
            match entry {
                Entry::TaskSummary(summary) => {
                    let key = (summary.project.as_str(), summary.code.as_str());
                    let state = TaskState {
                        summary: Some(summary),
                        missing: false,
                    };
                    tasks.insert(key, state);
                }
                Entry::TaskMissing { code, project } => {
                    let key = (project.as_str(), code.as_str());
                    tasks.entry(key).or_default().missing = true;
                }
                _ => {}
            }
        }
        tasks
    }
}

impl Entry {
    /// The project whose folder is looked up for the entry. A task number needs none.
    fn project(&self) -> Option<&str> {
        match self {
            Entry::TaskMissing { project, .. } => Some(project),
            Entry::TaskSummary(summary) => Some(&summary.project),
            Entry::TaskNumber { .. }
            | Entry::EventsSummary { .. }
            | Entry::EventsCleanup { .. } => None,
        }
    }
}

/// Whether one of `folders` holds the task: the same number, and the same prefix when the
/// project has a readable one.
pub(crate) fn has_folder(folders: &[TaskFolder], prefix: Option<&str>, task: &TaskCode) -> bool {
    prefix.is_none_or(|prefix| prefix.eq_ignore_ascii_case(&task.prefix))
        && folders
            .iter()
            .any(|folder| folder.number == Some(task.number))
}

/// An entry of a newer version is left alone, except a task number, which must never be reused.
fn parse(line: &[u8]) -> Option<Entry> {
    let value: Value = serde_json::from_slice(line).ok().filter(Value::is_object)?;
    let newer = value["schemaVersion"]
        .as_u64()
        .is_some_and(|version| version > LEDGER_SCHEMA_VERSION);
    let entry: Entry = serde_json::from_value(value).ok()?;
    // A name that is not a project name must never become part of a path. A number is kept, so
    // that it is never given again.
    if !entry.project().is_none_or(is_project_name) {
        return None;
    }
    (!newer || matches!(entry, Entry::TaskNumber { .. })).then_some(entry)
}

/// Reads without a lock and writes nothing. No ledger is an empty one.
pub fn read(home: &ArganiHome) -> Result<Ledger> {
    let path = home.ledger_file();
    let content = match fs::read(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(at(&path)(error)),
    };
    let mut ledger = Ledger {
        bytes: content.len() as u64,
        ..Ledger::default()
    };
    let lines = content.strip_suffix(b"\n").unwrap_or(&content);
    for line in lines.split(|byte| *byte == b'\n') {
        match parse(line) {
            Some(entry) => ledger.entries.push(entry),
            None if content.is_empty() => {}
            None => ledger.skipped_lines += 1,
        }
    }
    Ok(ledger)
}

fn unwritable(home: &ArganiHome) -> impl FnOnce(io::Error) -> Error {
    let file = home.ledger_file();
    move |source| Error::LedgerUnwritable { file, source }
}

/// Checked before the first write of an action, so that nothing is written that the ledger
/// cannot record.
pub fn ensure_writable(home: &ArganiHome) -> Result<()> {
    file::check_appendable(&home.ledger_file()).map_err(unwritable(home))
}

/// One durable line.
fn append(home: &ArganiHome, time: &str, entry: &Entry) -> Result<()> {
    let line = Line {
        ts: time,
        schema_version: LEDGER_SCHEMA_VERSION,
        entry,
    };
    serde_json::to_string(&line)
        .map_err(io::Error::from)
        .and_then(|line| file::append_line(&home.ledger_file(), &line, true))
        .map_err(unwritable(home))
}

fn append_now(home: &ArganiHome, entry: &Entry) -> Result<()> {
    append(home, &clock::rfc3339(clock::now()), entry)
}

/// Written before the task folder exists. Only task creation calls it, under the project lock.
pub(crate) fn record_task_number(
    home: &ArganiHome,
    time: &str,
    prefix: &str,
    project: &str,
    number: u64,
) -> Result<()> {
    let entry = Entry::TaskNumber {
        prefix: prefix.to_owned(),
        project: project.to_owned(),
        number,
    };
    append(home, time, &entry)
}

/// Adds the summary when it differs from what the ledger last said about the task; `true` when
/// it was added. The guard is the task lock.
pub fn record_task_summary(
    home: &ArganiHome,
    summary: &TaskSummary,
    task_lock: &LockGuard<'_>,
) -> Result<bool> {
    debug_assert!(
        matches!(task_lock.lock(), Lock::Task { project, .. } if *project == summary.project),
        "the task lock of the project is needed"
    );
    let ledger = read(home)?;
    let task = (summary.project.as_str(), summary.code.as_str());
    let changed = ledger
        .tasks()
        .get(&task)
        .is_none_or(|state| state.missing || state.summary != Some(summary));
    if changed {
        append_now(home, &Entry::TaskSummary(summary.clone()))?;
    }
    Ok(changed)
}

/// Adds the summary of a task that the ledger has none for, as its creation does. The guard is
/// the project lock.
pub(crate) fn record_created(
    home: &ArganiHome,
    summary: &TaskSummary,
    project_lock: &LockGuard<'_>,
) -> Result<()> {
    debug_assert!(
        matches!(project_lock.lock(), Lock::Project { project } if *project == summary.project),
        "the project lock is needed"
    );
    let ledger = read(home)?;
    let task = (summary.project.as_str(), summary.code.as_str());
    let known = ledger.tasks().get(&task).and_then(|state| state.summary);
    if known.is_none() {
        append_now(home, &Entry::TaskSummary(summary.clone()))?;
    }
    Ok(())
}

/// Marks the tasks of `project` that have a summary and no folder any more. The guard is the
/// project lock, so that no task is being created meanwhile.
pub fn record_missing(
    home: &ArganiHome,
    project: &Project,
    ledger: &Ledger,
    project_lock: &LockGuard<'_>,
) -> Result<()> {
    debug_assert!(
        matches!(project_lock.lock(), Lock::Project { project: held } if *held == project.name),
        "the project lock is needed"
    );
    let folders = home.task_folders(&project.name)?;
    let prefix = Some(project.prefix.as_str());
    for ((owner, code), state) in ledger.tasks() {
        let gone = owner == project.name
            && !state.missing
            && TaskCode::parse(code).is_some_and(|task| !has_folder(&folders, prefix, &task));
        if gone {
            let entry = Entry::TaskMissing {
                code: code.to_owned(),
                project: owner.to_owned(),
            };
            append_now(home, &entry)?;
        }
    }
    Ok(())
}

fn debug_assert_registry(lock: &LockGuard<'_>) {
    debug_assert!(
        matches!(lock.lock(), Lock::Registry),
        "the registry lock is needed"
    );
}

/// Adds the summary of the event log file of `date` (`YYYY-MM-DD`) once; `false` when the
/// ledger has it. The file may be deleted only after this succeeded. The guard is the registry
/// lock.
pub fn record_events_summary(
    home: &ArganiHome,
    date: &str,
    counts: BTreeMap<String, u64>,
    registry_lock: &LockGuard<'_>,
) -> Result<bool> {
    debug_assert_registry(registry_lock);
    let known = read(home)?.entries.iter().any(
        |entry| matches!(entry, Entry::EventsSummary { date: recorded, .. } if recorded == date),
    );
    if !known {
        let entry = Entry::EventsSummary {
            date: date.to_owned(),
            month: date.chars().take("YYYY-MM".len()).collect(),
            counts,
        };
        append_now(home, &entry)?;
    }
    Ok(!known)
}

/// The mark that the cleanup of `date` is done. The guard is the registry lock.
pub fn record_events_cleanup(
    home: &ArganiHome,
    date: &str,
    deleted: u64,
    registry_lock: &LockGuard<'_>,
) -> Result<()> {
    debug_assert_registry(registry_lock);
    let entry = Entry::EventsCleanup {
        date: date.to_owned(),
        deleted,
    };
    append_now(home, &entry)
}
