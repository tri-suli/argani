//! The event log, `events/<date>.jsonl` (FR-BRD-016): one JSON object per line, written with one
//! call and no lock, without file content or command output.

mod hooks;
mod summary;
#[cfg(test)]
mod tests;

pub(crate) use summary::counts;

pub use hooks::{
    AgentEnd, AgentEvent, EventTask, Part, export_session, input_task, record_agent_start,
    record_agent_stop, record_denial, record_hook_error, record_session_activity,
};

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argani_platform::file;
use argani_platform::lock::LockGuard;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::home::error::at;
use crate::home::{ArganiHome, HomeState, Result, Timestamp, is_date, jsonl};

pub const EVENT_SCHEMA_VERSION: u64 = 1;
/// The longest line, with its line break.
pub const MAXIMUM_LINE: usize = 4096;
const MAXIMUM_COMMAND: usize = 1024;
const MAXIMUM_DROPPED_NAME: usize = 100;
const EXTENSION: &str = ".jsonl";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const KEPT_DAYS: u32 = 90;
const MAXIMUM_FOLDER_SIZE: u64 = 200_000_000;
const TRUNCATED: &str = "truncated";
const ENVELOPE: [&str; 7] = [
    "ts",
    "schemaVersion",
    "event",
    "source",
    "session",
    "project",
    "task",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Hook,
    Binary,
}

pub struct Envelope<'a> {
    pub event: &'a str,
    pub source: Source,
    /// The session of the CLI agent, not of the orchestrator.
    pub session: Option<&'a str>,
    pub project: Option<&'a str>,
    /// The task code.
    pub task: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Purpose {
    Diff,
    Acceptance,
    Evidence,
    Handover,
}

/// A project command that the binary ran (NFR-FAC-005).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRun {
    pub command: String,
    pub cwd: String,
    pub purpose: Purpose,
    /// Absent when the command did not finish.
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
}

/// A line that was read back. Fields that this version does not know stay in `fields`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LoggedEvent {
    pub ts: Timestamp,
    pub event: String,
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

impl ArganiHome {
    pub fn events_folder(&self) -> PathBuf {
        self.root().join("events")
    }

    fn event_file(&self, date: &str) -> PathBuf {
        self.events_folder().join(format!("{date}{EXTENSION}"))
    }

    /// Adds one line; `false` when there is no usable Argani home, so the event is dropped.
    /// The envelope wins over a field of the same name. A caller that is a hook ignores the
    /// error; the binary warns with `event-log-unwritable`.
    pub fn write_event(
        &self,
        now: SystemTime,
        envelope: &Envelope,
        fields: Map<String, Value>,
    ) -> io::Result<bool> {
        if !matches!(self.check(), Ok(HomeState::Current)) {
            return Ok(false);
        }
        let line = line(now.into(), envelope, fields);
        let folder = self.events_folder();
        file::create_directory(&folder)
            .and_then(|()| {
                let path = self.event_file(&Timestamp::from(now).date());
                file::append_line_unlinked(&path, &line)
            })
            .map(|()| true)
    }

    /// The `command` event of the binary; the command text is cut to 1,024 characters.
    pub fn write_command_event(
        &self,
        now: SystemTime,
        session: Option<&str>,
        project: Option<&str>,
        task: Option<&str>,
        run: &CommandRun,
    ) -> io::Result<bool> {
        let mut fields: Map<String, Value> = serde_json::from_value(json!(run)).unwrap_or_default();
        if let Some((end, _)) = run.command.char_indices().nth(MAXIMUM_COMMAND) {
            fields.insert("command".to_owned(), json!(&run.command[..end]));
            fields.insert(TRUNCATED.to_owned(), json!(true));
        }
        let envelope = Envelope {
            event: "command",
            source: Source::Binary,
            session,
            project,
            task,
        };
        self.write_event(now, &envelope, fields)
    }

    /// The events of one UTC date in write order, and the number of damaged lines.
    pub fn read_events(&self, date: &str) -> Result<(Vec<LoggedEvent>, usize)> {
        let path = self.event_file(date);
        jsonl::read(&path).map_err(at(&path))
    }

    /// The events of the dates from `from` to `now`; only the date of `from` when the clock
    /// went back. A file that cannot be read counts as one damaged line, so that it never stops
    /// a task.
    pub(crate) fn events_between(
        &self,
        from: SystemTime,
        now: SystemTime,
    ) -> (Vec<LoggedEvent>, usize) {
        let day = |time: SystemTime| {
            let since_epoch = time.duration_since(UNIX_EPOCH).unwrap_or_default();
            u32::try_from(since_epoch.as_secs() / DAY.as_secs()).unwrap_or(u32::MAX)
        };
        let mut events = Vec::new();
        let mut skipped = 0;
        for number in day(from)..=day(now).max(day(from)) {
            let date = Timestamp::from(UNIX_EPOCH + DAY * number).date();
            let (found, damaged) = self.read_events(&date).unwrap_or((Vec::new(), 1));
            events.extend(found);
            skipped += damaged;
        }
        (events, skipped)
    }

    /// Removes the oldest files until none is older than 90 days and the folder holds at most
    /// 200 MB; the files of today and yesterday stay. `summarize` gets each date and file before
    /// it is removed, and its error keeps the file. Returns the removed dates. The guard is the
    /// registry lock.
    pub fn clean_event_log(
        &self,
        _registry_lock: &LockGuard<'_>,
        now: SystemTime,
        summarize: &mut dyn FnMut(&str, &Path) -> Result<()>,
    ) -> Result<Vec<String>> {
        let mut files = self.dated_files()?;
        files.sort();
        let date = |days: u32| Timestamp::from(now - DAY * days).date();
        let (expired, yesterday) = (date(KEPT_DAYS), date(1));
        let mut total: u64 = files.iter().map(|(_, size)| size).sum();
        let mut removed = Vec::new();
        for (day, size) in files {
            if day >= yesterday || (day >= expired && total <= MAXIMUM_FOLDER_SIZE) {
                break;
            }
            let path = self.event_file(&day);
            summarize(&day, &path)?;
            fs::remove_file(&path).map_err(at(&path))?;
            total -= size;
            removed.push(day);
        }
        Ok(removed)
    }

    /// The dates and sizes of the regular files named after a date.
    fn dated_files(&self) -> Result<Vec<(String, u64)>> {
        let folder = self.events_folder();
        // A linked folder leads out of the Argani home, where nothing may be removed.
        if fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.is_symlink()) {
            return Ok(Vec::new());
        }
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(at(&folder)(error)),
        };
        let dated = entries.map(|entry| {
            entry.and_then(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let date = name.strip_suffix(EXTENSION).filter(|date| is_date(date));
                // Not followed: a folder or a link with such a name is not a file of the log.
                entry.metadata().map(|metadata| {
                    date.filter(|_| metadata.is_file())
                        .map(|date| (date.to_owned(), metadata.len()))
                })
            })
        });
        dated
            .filter_map(io::Result::transpose)
            .collect::<io::Result<_>>()
            .map_err(at(&folder))
    }
}

/// The line of an event, at most `MAXIMUM_LINE` bytes with its line break: the longest text
/// fields are cut, and an event that still does not fit becomes `dropped`.
fn line(now: Timestamp, envelope: &Envelope, mut fields: Map<String, Value>) -> String {
    let base = |event: &str| {
        Map::from_iter([
            ("ts".to_owned(), json!(now)),
            ("schemaVersion".to_owned(), json!(EVENT_SCHEMA_VERSION)),
            ("event".to_owned(), json!(event)),
            ("source".to_owned(), json!(envelope.source)),
        ])
    };
    fields.retain(|key, _| !ENVELOPE.contains(&key.as_str()));
    fields.extend(base(envelope.event));
    let known = [
        ("session", envelope.session),
        ("project", envelope.project),
        ("task", envelope.task),
    ];
    for (key, value) in known {
        fields.extend(value.map(|value| (key.to_owned(), json!(value))));
    }
    loop {
        let line = Value::Object(fields.clone()).to_string();
        let excess = (line.len() + 1).saturating_sub(MAXIMUM_LINE);
        if excess == 0 {
            return line;
        }
        let longest = fields
            .iter_mut()
            .filter(|(key, _)| !ENVELOPE.contains(&key.as_str()))
            .filter_map(|(_, value)| match value {
                Value::String(text) if !text.is_empty() => Some(text),
                _ => None,
            })
            .max_by_key(|text| text.len());
        let Some(text) = longest else {
            let name: String = envelope.event.chars().take(MAXIMUM_DROPPED_NAME).collect();
            let mut dropped = base("dropped");
            dropped.insert("droppedEvent".to_owned(), json!(name));
            return Value::Object(dropped).to_string();
        };
        // The mark that is added below needs room as well.
        let mut end = text.len().saturating_sub(excess + TRUNCATED.len() * 2);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        fields.insert(TRUNCATED.to_owned(), json!(true));
    }
}
