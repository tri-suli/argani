//! One task of the board, read from its folder, history, and claim.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use argani_messages::{Language, key};
use serde::Serialize;
use serde_json::{Value, json};

use super::Warning;
use super::metrics::{self, Duration, Metrics};
use super::questions;
use super::review::{self, Review};
use crate::checker::reading;
use crate::checker::records::{self, Handover, LimitChange, Question};
use crate::factory::{CLAIM_SCHEMA_VERSION, is_exceeded, limit_minutes, time_used};
use crate::factory::{Claim, ClaimFile};
use crate::home::{
    ArganiHome, DetectedBy, Entry, Event, HISTORY_FILE, History, LinkKind, Project, ProjectFile,
    Risk, SplitReason, TASK_FILE, TaskCode, TaskData, TaskFolder, TaskSnapshot, Timestamp, title,
};
use crate::stage::{self, TaskProblem, Waiting, label};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Continues {
    pub code: String,
    pub kind: LinkKind,
    pub detected_by: Option<DetectedBy>,
    pub reason: Option<String>,
    /// A person has corrected the link.
    pub edited: bool,
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Link {
    pub code: String,
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct After {
    pub code: String,
    pub done: bool,
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuedBy {
    pub code: String,
    pub kind: LinkKind,
    pub detected_by: Option<DetectedBy>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeLimit {
    pub limit_minutes: Option<u64>,
    /// `default`, `project`, or `time-limit.md`; nothing without a limit.
    pub source: Option<&'static str>,
    pub used_minutes: u64,
    pub exceeded: bool,
    /// Part of the history could not be read.
    pub partial: bool,
    pub changes: Vec<LimitChange>,
}

/// The claim file with the values that depend on the time (FR-BRD-013).
pub type ClaimView = Value;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StageEntry {
    pub ts: Timestamp,
    pub stage: String,
    pub column: crate::home::Column,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notice {
    pub ts: Timestamp,
    pub key: String,
    pub criteria: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub code: Option<String>,
    pub number: Option<u64>,
    pub slug: String,
    pub title: String,
    pub folder: PathBuf,
    pub working_directory: Option<String>,
    pub project_root: Option<String>,
    pub stage: &'static str,
    pub column: &'static str,
    pub cancelled: bool,
    pub counted_in_metrics: bool,
    pub risk: Option<&'static str>,
    pub reason: Option<String>,
    pub visit: Option<u32>,
    pub round: Option<u32>,
    pub questions: Vec<Question>,
    pub continues: Option<Continues>,
    pub continued_by: Vec<ContinuedBy>,
    pub split_from: Option<Link>,
    pub split_index: Option<u32>,
    pub split_reason: Option<SplitReason>,
    pub split_into: Vec<String>,
    pub after: Vec<After>,
    pub handover: Option<Handover>,
    pub time_limit: Option<TimeLimit>,
    pub claim: Option<ClaimView>,
    pub review: Option<Review>,
    pub notices: Vec<Notice>,
    pub history: Vec<StageEntry>,
    pub durations: Vec<Duration>,
    pub metrics: Metrics,
    pub warnings: Vec<Warning>,
    pub rating: Option<Value>,
}

/// The content of a file of the snapshot as text, empty when there is none.
pub(super) fn text<'a>(snapshot: &'a TaskSnapshot, name: &str) -> &'a str {
    let content = snapshot.files.get(name).and_then(Option::as_deref);
    content
        .and_then(|content| std::str::from_utf8(content).ok())
        .unwrap_or_default()
}

/// The number of the last finished revision, 0 without one.
fn revision(snapshot: &TaskSnapshot) -> u32 {
    snapshot
        .files
        .keys()
        .filter_map(|name| {
            let number = name.strip_prefix("revisions/")?;
            number.strip_suffix("/revise-note.md")?.parse().ok()
        })
        .max()
        .unwrap_or(0)
}

struct Data {
    data: Option<TaskData>,
    /// `None` when the file cannot be read.
    history: Option<History>,
    claim: Option<Claim>,
}

impl Data {
    fn entries(&self) -> &[Entry] {
        self.history
            .as_ref()
            .map_or(&[], |history| &history.entries)
    }
}

/// `task.json`, the history, and the claim. Damage leaves a warning and never changes the stage.
fn board_data(
    home: &ArganiHome,
    project: &str,
    code: Option<&TaskCode>,
    folder: &TaskFolder,
    warnings: &mut Vec<Warning>,
) -> Data {
    let history_file = folder.path.join(HISTORY_FILE);
    let history = History::read(&folder.path).ok();
    match &history {
        Some(history) if history.skipped_lines > 0 => {
            warnings.push(Warning::skipped_lines(&history_file, history.skipped_lines));
        }
        Some(_) => {}
        None => {
            let detail = json!({"task": code.map(ToString::to_string), "file": history_file});
            warnings.push(Warning::new(key::TASK_DATA_INVALID.name(), detail));
        }
    }
    let Some(number) = folder.number else {
        return Data {
            data: None,
            history,
            claim: None,
        };
    };
    // Without a readable project file there is no code; the folder name stands for it.
    let task = code.map_or_else(|| folder.name.clone(), ToString::to_string);
    let invalid = |file: PathBuf, fix| {
        let fix = label(Language::En, fix, &[("task", &task)]);
        let detail = json!({"task": task, "file": file, "fix": fix});
        Warning::new(key::TASK_DATA_INVALID.name(), detail)
    };
    let data = code.and_then(|code| match TaskData::read(&folder.path, code) {
        Ok(data) => Some(data),
        Err(crate::home::Error::HomeSchemaNewer { file, found }) => {
            let supported = crate::home::TASK_SCHEMA_VERSION;
            warnings.push(Warning::newer_schema(&file, found, supported));
            None
        }
        Err(_) => {
            let file = folder.path.join(TASK_FILE);
            let fix = key::TASK_DATA_INVALID_FIX_TASK_FILE;
            warnings.push(invalid(file, fix));
            None
        }
    });
    let file = home.claim_file(project, number);
    let claim = match home.read_claim(project, number) {
        Ok(ClaimFile::Present(claim)) => Some(*claim),
        Ok(ClaimFile::Absent) => None,
        Ok(ClaimFile::Newer(found)) => {
            warnings.push(Warning::newer_schema(&file, found, CLAIM_SCHEMA_VERSION));
            None
        }
        Ok(ClaimFile::Damaged) | Err(_) => {
            let fix = key::TASK_DATA_INVALID_FIX_CLAIM_FILE;
            warnings.push(invalid(file, fix));
            None
        }
    };
    Data {
        data,
        history,
        claim,
    }
}

fn claim_view(claim: &Claim, now: SystemTime) -> ClaimView {
    let waiting = claim.is_waiting(now);
    let mut view = json!(claim);
    view["lastActivityAt"] = json!(claim.last_activity());
    view["waiting"] = json!(waiting);
    view["waitUntil"] = json!(claim.wait_until.filter(|_| waiting));
    view["valid"] = json!(claim.is_held(now));
    view
}

fn time_limit(
    snapshot: &TaskSnapshot,
    project: Option<&Project>,
    history: &History,
    claim: Option<&Claim>,
    now: SystemTime,
) -> TimeLimit {
    let entries = &history.entries;
    let last_activity = claim.map(Claim::last_activity);
    let used = time_used(entries, last_activity, now);
    let intent = text(snapshot, "intent.md");
    let approved = reading::status(intent)
        .filter(|status| *status != crate::checker::Approval::Draft)
        .and_then(|_| records::risk(intent));
    let file = snapshot
        .files
        .contains_key("time-limit.md")
        .then(|| text(snapshot, "time-limit.md"));
    let limit = project.and_then(|project| limit_minutes(file, project, approved));
    let source = limit.map(|_| {
        let changed = project.and_then(|project| limit_minutes(file, project, None));
        let own = project
            .zip(approved)
            .and_then(|(project, risk)| project.setting("timeLimits")?.get(risk.name()))
            .is_some();
        match (changed, own) {
            (Some(_), _) => "time-limit.md",
            (None, true) => "project",
            (None, false) => "default",
        }
    });
    TimeLimit {
        limit_minutes: limit,
        source,
        used_minutes: used.as_secs() / 60,
        exceeded: limit.is_some_and(|limit| is_exceeded(entries, used, limit)),
        partial: history.skipped_lines > 0,
        changes: records::limit_changes(file.unwrap_or_default()),
    }
}

/// The rating in force: the last lawful line of `ratings.jsonl`, unless it withdraws.
fn rating(
    folder: &std::path::Path,
    code: Option<&TaskCode>,
    warnings: &mut Vec<Warning>,
) -> Option<Value> {
    let path = folder.join("ratings.jsonl");
    let content = match fs::read(&path) {
        Ok(content) => content,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                let detail = json!({"task": code.map(ToString::to_string), "file": path});
                warnings.push(Warning::new(key::TASK_DATA_INVALID.name(), detail));
            }
            return None;
        }
    };
    let mut entries = 0;
    let mut skipped = 0;
    let mut current = None;
    for line in content.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let row: Value = serde_json::from_slice(line).unwrap_or_default();
        let text = |key: &str| row[key].as_str();
        let written = text("ts").is_some() && text("by").is_some();
        match text("action") {
            Some("withdraw") if written => current = None,
            Some("rate") if written && row["score"].is_u64() && row["label"].is_string() => {
                current = Some(row);
            }
            _ => {
                skipped += 1;
                continue;
            }
        }
        entries += 1;
    }
    if skipped > 0 {
        warnings.push(Warning::skipped_lines(&path, skipped));
    }
    current.map(|row| {
        json!({
            "score": row["score"],
            "label": row["label"],
            "ratedAt": row["ts"],
            "by": row["by"],
            "entries": entries,
            "belowThreshold": row["score"].as_u64().is_some_and(|score| score < 70),
        })
    })
}

/// `None` for a folder that was removed while the board was read.
pub(super) fn read(
    home: &ArganiHome,
    file: &ProjectFile,
    folder: TaskFolder,
    now: SystemTime,
    language: Language,
) -> Option<Task> {
    let project = file.project.as_ref().ok();
    let code = folder
        .number
        .zip(project)
        .map(|(number, project)| TaskCode {
            prefix: project.prefix.clone(),
            number,
        });
    let read = TaskSnapshot::read(&folder.path);
    // A name that is not UTF-8 gives a path that leads nowhere; such a folder is still there.
    if read.is_err()
        && !folder.name.contains(char::REPLACEMENT_CHARACTER)
        && matches!(folder.path.try_exists(), Ok(false))
    {
        return None;
    }
    let snapshot = read.ok();
    let stage = match folder.number {
        Some(_) => stage::derive(snapshot.as_ref(), project),
        None => stage::Stage::Error(TaskProblem::InvalidFolderName),
    };
    let snapshot = snapshot.unwrap_or_default();
    let mut warnings = Vec::new();
    let data = board_data(home, &file.folder, code.as_ref(), &folder, &mut warnings);
    if let Some(claim) = &data.claim
        && claim.is_clock_skewed(now)
    {
        let task = code.as_ref().map(ToString::to_string);
        let detail = json!({"task": task, "at": claim.last_activity()});
        warnings.push(Warning::new(key::CLAIM_CLOCK_SKEW.name(), detail));
    }
    let title = title(&String::from_utf8_lossy(
        snapshot
            .files
            .get("request.md")
            .and_then(Option::as_deref)
            .unwrap_or_default(),
    ));
    let column = stage.column();
    let cancelled = stage == stage::Stage::Cancelled;
    let entries = data.entries();
    let history = stages(entries);
    let durations = metrics::durations(&history, now);
    let revision = revision(&snapshot);
    let review = review::read(&snapshot, project, &data.claim, entries, revision, now);
    let review = review.map(|(review, mut found)| {
        warnings.append(&mut found);
        review
    });
    let metrics = metrics::read(&snapshot, entries, &durations, now, &mut warnings);
    let rating = rating(&folder.path, code.as_ref(), &mut warnings);
    let (visit, round) = match &stage {
        stage::Stage::NeedsHuman(Waiting::Open { visit, round, .. }) => (Some(*visit), *round),
        stage::Stage::NeedsHuman(Waiting::Missing(condition)) => (None, condition.round()),
        _ => (None, None),
    };
    let request_language = data
        .data
        .as_ref()
        .and_then(|data| data.request_language.as_deref());
    let task = code.as_ref().map(ToString::to_string).unwrap_or_default();
    let place = questions::Place {
        task: &task,
        folder: &folder.path,
        project_file: &file.file,
        language,
        written: match request_language.and_then(|tag| tag.split('-').next()) {
            Some("id") => Language::Id,
            Some(_) => Language::En,
            None => language,
        },
    };
    let questions = questions::read(&stage, &snapshot, &place);
    let intent = text(&snapshot, "intent.md");
    let link = |code: &String| Link {
        code: code.clone(),
        missing: false,
    };
    let task_data = data.data.as_ref();
    Some(Task {
        code: code.map(|code| code.to_string()),
        number: folder.number,
        slug: folder.slug,
        title,
        folder: folder.path,
        working_directory: task_data.map(|data| data.working_directory.clone()),
        project_root: task_data.map(|data| data.project_root.clone()),
        stage: stage.name(),
        column: column.name(),
        cancelled,
        counted_in_metrics: stage == stage::Stage::Done,
        risk: records::risk(intent).map(Risk::name),
        reason: stage.reason().map(str::to_owned),
        visit,
        round,
        questions,
        continues: task_data.and_then(|data| {
            data.continues.as_ref().map(|link| Continues {
                code: link.code.clone(),
                kind: link.kind,
                detected_by: link.detected_by,
                reason: link.reason.clone(),
                edited: data.continues_edited,
                missing: false,
            })
        }),
        continued_by: Vec::new(),
        split_from: task_data.and_then(|data| data.split_from.as_ref().map(link)),
        split_index: task_data.and_then(|data| data.split_index),
        split_reason: task_data.and_then(|data| data.split_reason),
        split_into: Vec::new(),
        after: task_data.map_or_else(Vec::new, |data| {
            data.after
                .iter()
                .map(|code| After {
                    code: code.clone(),
                    done: false,
                    missing: false,
                })
                .collect()
        }),
        handover: snapshot
            .files
            .contains_key("handover.md")
            .then(|| records::handover(text(&snapshot, "handover.md"))),
        time_limit: data
            .history
            .as_ref()
            .map(|history| time_limit(&snapshot, project, history, data.claim.as_ref(), now)),
        claim: data.claim.as_ref().map(|claim| claim_view(claim, now)),
        review,
        notices: notices(entries),
        history,
        durations,
        metrics,
        warnings,
        rating,
    })
}

fn stages(entries: &[Entry]) -> Vec<StageEntry> {
    entries
        .iter()
        .filter_map(|entry| match &entry.event {
            Event::Stage {
                stage,
                column,
                reason,
            } => Some(StageEntry {
                ts: entry.ts,
                stage: stage.clone(),
                column: *column,
                reason: reason.clone(),
            }),
            _ => None,
        })
        .collect()
}

fn notices(entries: &[Entry]) -> Vec<Notice> {
    entries
        .iter()
        .filter_map(|entry| match &entry.event {
            Event::Notice { key, criteria } => Some(Notice {
                ts: entry.ts,
                key: key.clone(),
                criteria: criteria.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// The links that one task shows of another (FR-BRD-010, FR-BRD-011). A task whose folder is gone
/// is `missing`.
pub(super) fn link(tasks: &mut [Task]) {
    let mut done = std::collections::BTreeMap::new();
    let mut continued_by: std::collections::BTreeMap<String, Vec<ContinuedBy>> = Default::default();
    let mut split_into: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for task in tasks.iter() {
        let Some(code) = &task.code else {
            continue;
        };
        done.insert(code.clone(), task.stage == "done");
        if let Some(link) = &task.continues {
            continued_by
                .entry(link.code.clone())
                .or_default()
                .push(ContinuedBy {
                    code: code.clone(),
                    kind: link.kind,
                    detected_by: link.detected_by,
                    cancelled: task.cancelled,
                });
        }
        if let Some(link) = &task.split_from {
            split_into
                .entry(link.code.clone())
                .or_default()
                .push(code.clone());
        }
    }
    for task in tasks {
        if let Some(code) = &task.code {
            task.continued_by = continued_by.remove(code).unwrap_or_default();
            task.split_into = split_into.remove(code).unwrap_or_default();
        }
        if let Some(link) = &mut task.continues {
            link.missing = !done.contains_key(&link.code);
        }
        if let Some(link) = &mut task.split_from {
            link.missing = !done.contains_key(&link.code);
        }
        for after in &mut task.after {
            let found = done.get(&after.code);
            after.done = found == Some(&true);
            after.missing = found.is_none();
        }
        let linked = |kind| {
            task.continued_by
                .iter()
                .filter(|link| link.kind == kind && !link.cancelled)
                .count()
        };
        task.metrics.fix_tasks = linked(LinkKind::Fix);
        task.metrics.follow_up_tasks = linked(LinkKind::FollowUp);
    }
}
