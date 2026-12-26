//! What the `intake` Agent is told about other tasks (FR-BRD-020, FR-BRD-028). Both lists come
//! from the board, so their stages are the derived ones and nothing is written.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use argani_messages::Language;
use serde_json::json;

use super::task::Task;
use super::{TASKS_UNREADABLE, Warning, project_board, strings};
use crate::home::{ArganiHome, Column, LinkKind, Project, Result, Timestamp};
use crate::snapshot::changed_paths;

/// Proposed limits of FR-BRD-020 and FR-BRD-028.
const ISSUES_PER_PROJECT: usize = 20;
const DONE_TASKS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownIssue {
    pub code: String,
    pub title: String,
    pub project: String,
    pub stage: &'static str,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownIssuesOfProject {
    pub issues: Vec<KnownIssue>,
    /// How many more there are than are listed.
    pub more: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnownIssues {
    pub projects: Vec<KnownIssuesOfProject>,
    pub warnings: Vec<Warning>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoneTask {
    pub code: String,
    pub title: String,
    /// `request.md` and `spec.md`.
    pub request: PathBuf,
    pub spec: PathBuf,
    /// The files of `change.diff` of the approved round.
    pub files: Vec<String>,
}

/// An open repair, a task that waits for a human, or one that cannot be read.
fn is_issue(task: &Task) -> bool {
    let repair = task
        .continues
        .as_ref()
        .is_some_and(|link| link.kind == LinkKind::Fix);
    repair && task.stage != "done" && !task.cancelled
        || matches!(task.stage, "needs-human" | "error")
}

/// The known issues of the projects that `project` names in `relatedProjects`, by project and
/// number.
pub fn known_issues(
    home: &ArganiHome,
    project: &Project,
    now: SystemTime,
    language: Language,
) -> Result<KnownIssues> {
    let files = home.projects()?;
    let mut related = strings(project, "relatedProjects");
    related.sort();
    related.dedup();
    let mut found = KnownIssues::default();
    for name in related {
        let file = files
            .iter()
            .find(|file| file.folder == name && file.project.is_ok());
        let board = file
            .map(|file| project_board(home, file, now, language))
            .filter(|board| {
                let mut warnings = board.warnings.iter();
                warnings.all(|warning| warning.key != TASKS_UNREADABLE)
            });
        let Some(board) = board else {
            // The catalog has no text for `{problem}`.
            let detail = json!({"project": name});
            let key = argani_messages::key::RELATED_PROJECT_UNREADABLE.name();
            found.warnings.push(Warning::new(key, detail));
            continue;
        };
        let mut issues: Vec<KnownIssue> = board
            .tasks
            .into_iter()
            .filter(is_issue)
            .filter_map(|task| {
                Some(KnownIssue {
                    code: task.code?,
                    title: task.title,
                    project: name.clone(),
                    stage: task.stage,
                    reason: task.reason,
                })
            })
            .collect();
        let more = issues.len().saturating_sub(ISSUES_PER_PROJECT);
        issues.truncate(ISSUES_PER_PROJECT);
        if !issues.is_empty() {
            found.projects.push(KnownIssuesOfProject { issues, more });
        }
    }
    Ok(found)
}

/// The first `stage` entry in the Done column.
fn done_at(task: &Task) -> Option<Timestamp> {
    let done = task
        .history
        .iter()
        .find(|entry| entry.column == Column::Done);
    done.map(|entry| entry.ts)
}

/// The newest done tasks of the project called `name`. `summary_done_at` holds the `doneAt` of the
/// last `task-summary` of the ledger by task code, for a task whose history cannot tell.
pub fn recent_done(
    home: &ArganiHome,
    name: &str,
    summary_done_at: &BTreeMap<String, Timestamp>,
    now: SystemTime,
    language: Language,
) -> Result<Vec<DoneTask>> {
    let files = home.projects()?;
    let Some(file) = files.iter().find(|file| file.folder == name) else {
        return Ok(Vec::new());
    };
    let mut done: Vec<(Option<Timestamp>, Task)> = project_board(home, file, now, language)
        .tasks
        .into_iter()
        .filter(|task| task.stage == "done")
        .map(|task| {
            let summary = || {
                let code = task.code.as_ref();
                code.and_then(|code| summary_done_at.get(code)).copied()
            };
            (done_at(&task).or_else(summary), task)
        })
        .collect();
    // Without a time last; the same time by number.
    done.sort_by(|(first, _), (second, _)| second.cmp(first));
    Ok(done
        .into_iter()
        .take(DONE_TASKS)
        .map(|(_, task)| {
            // A done task has a number and a review round.
            let round = task.review.as_ref().map_or(0, |review| review.round);
            let diff = task
                .folder
                .join(format!("review/round-{round}/change.diff"));
            let files = std::fs::read(diff).map(|diff| changed_paths(&diff));
            DoneTask {
                code: task.code.unwrap_or_default(),
                title: task.title,
                request: task.folder.join("request.md"),
                spec: task.folder.join("spec.md"),
                files: files.unwrap_or_default(),
            }
        })
        .collect())
}
