//! The board: every project and task of the Argani home as `board.json` shows them (FR-BRD-017).
//! It is computed from the task folders, histories, and claims and writes nothing (FR-BRD-018).
//! Stages and their reasons come from `stage` only.

mod intake;
mod metrics;
mod questions;
mod review;
mod task;
#[cfg(test)]
mod tests;

pub use intake::{
    DoneTask, KnownIssue, KnownIssues, KnownIssuesOfProject, known_issues, recent_done,
};
pub use metrics::{Duration, Metrics};
pub use review::{Review, ReviewStatus, Scope};
pub use task::{
    After, ClaimView, ContinuedBy, Continues, Link, Notice, StageEntry, Task, TimeLimit,
};

pub use crate::checker::records::{Handover, HandoverStep, HumanCriterion, LimitChange, Question};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use argani_messages::{Language, key};
use serde::Serialize;
use serde_json::{Value, json};

use crate::home::{
    ArganiHome, Project, ProjectFile, Result, SCHEMA_VERSION, Timestamp, Unreadable,
};
use crate::stage::{Column, cause_action};

/// The warning of a project whose `tasks/` cannot be listed.
const TASKS_UNREADABLE: &str = "tasks-unreadable";

const COLUMNS: [Column; 7] = [
    Column::Intake,
    Column::Spec,
    Column::Build,
    Column::Review,
    Column::Approve,
    Column::NeedsHuman,
    Column::Done,
];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub schema_version: u64,
    pub generated_at: Timestamp,
    pub home: PathBuf,
    pub columns: [&'static str; 7],
    pub projects: Vec<ProjectBoard>,
}

/// One thing that is wrong in the configuration or the registry (KP-130).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub config_key: String,
    pub problem: String,
    pub suggestion: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProjectError {
    pub key: &'static str,
    pub problems: Vec<Problem>,
}

/// `detail` is an object of the placeholders of the catalog entry `key`, or free text.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Warning {
    pub key: &'static str,
    pub detail: Value,
}

impl Warning {
    fn new(key: &'static str, detail: Value) -> Self {
        Self { key, detail }
    }

    fn skipped_lines(file: &Path, count: usize) -> Self {
        Self::new(
            key::DATA_LINE_SKIPPED.name(),
            json!({"count": count, "file": file}),
        )
    }

    fn newer_schema(file: &Path, found: u64, supported: u64) -> Self {
        Self::new(
            key::HOME_SCHEMA_NEWER.name(),
            json!({"file": file, "found": found, "supported": supported}),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBoard {
    pub name: String,
    pub prefix: Option<String>,
    pub paths: Vec<PathBuf>,
    pub working_paths: Vec<String>,
    pub related_projects: Vec<String>,
    pub error: Option<ProjectError>,
    pub warnings: Vec<Warning>,
    pub tasks: Vec<Task>,
}

fn strings(project: &Project, key: &str) -> Vec<String> {
    let list = project.setting(key).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn configuration_error(file: &ProjectFile, language: Language) -> Option<ProjectError> {
    let violations = match &file.project {
        Ok(project) => &project.violations,
        Err(Unreadable::Invalid(violations)) => violations,
        Err(Unreadable::Newer { found }) => {
            let found = found.to_string();
            let supported = crate::home::PROJECT_SCHEMA_VERSION.to_string();
            let path = file.file.display().to_string();
            let values = [
                ("file", path.as_str()),
                ("found", &found),
                ("supported", &supported),
            ];
            let (problem, suggestion) = cause_action(language, key::HOME_SCHEMA_NEWER, &values);
            return Some(ProjectError {
                key: key::HOME_SCHEMA_NEWER.name(),
                problems: vec![Problem {
                    config_key: "schemaVersion".to_owned(),
                    problem,
                    suggestion: Some(suggestion),
                }],
            });
        }
    };
    (!violations.is_empty()).then(|| ProjectError {
        key: key::PROJECT_CONFIG_INVALID.name(),
        problems: violations
            .iter()
            .map(|violation| Problem {
                config_key: violation.key.clone(),
                problem: violation.problem_text(language),
                suggestion: violation.suggestion_text(language),
            })
            .collect(),
    })
}

/// The catalog has no text for what is inconsistent, so the error lists no problem.
fn registry_error() -> ProjectError {
    ProjectError {
        key: key::REGISTRY_INCONSISTENT.name(),
        problems: Vec::new(),
    }
}

/// One project with its tasks, ordered by number. A damaged task never stops the others.
fn project_board(
    home: &ArganiHome,
    file: &ProjectFile,
    now: SystemTime,
    language: Language,
) -> ProjectBoard {
    let project = file.project.as_ref().ok();
    let mut warnings = Vec::new();
    let mut folders = home.task_folders(&file.folder).unwrap_or_else(|_| {
        let folder = home.tasks_folder(&file.folder);
        warnings.push(Warning::new(TASKS_UNREADABLE, json!(folder)));
        Vec::new()
    });
    folders.sort_by_key(|folder| (folder.number.is_none(), folder.number));
    let shared_number = folders
        .windows(2)
        .any(|pair| pair[0].number.is_some() && pair[0].number == pair[1].number);
    let mut tasks: Vec<Task> = folders
        .into_iter()
        .filter_map(|folder| task::read(home, file, folder, now, language))
        .collect();
    task::link(&mut tasks);
    ProjectBoard {
        name: file.folder.clone(),
        prefix: project.map(|project| project.prefix.clone()),
        paths: project.map_or_else(Vec::new, |project| project.paths.clone()),
        working_paths: project.map_or_else(Vec::new, |project| strings(project, "workingPaths")),
        related_projects: project
            .map_or_else(Vec::new, |project| strings(project, "relatedProjects")),
        error: configuration_error(file, language).or_else(|| shared_number.then(registry_error)),
        warnings,
        tasks,
    }
}

/// The board of every project, sorted by name, at `now`. The same files and time give the same
/// board (NFR-BRD-005).
pub fn compute(home: &ArganiHome, now: SystemTime, language: Language) -> Result<Board> {
    home.check()?;
    let files = home.projects()?;
    let mut prefixes: BTreeMap<String, usize> = BTreeMap::new();
    for project in files.iter().filter_map(|file| file.project.as_ref().ok()) {
        *prefixes
            .entry(project.prefix.to_ascii_uppercase())
            .or_default() += 1;
    }
    let projects = files
        .iter()
        .map(|file| {
            let mut board = project_board(home, file, now, language);
            let shared = board
                .prefix
                .as_ref()
                .is_some_and(|prefix| prefixes[&prefix.to_ascii_uppercase()] > 1);
            board.error = board.error.or_else(|| shared.then(registry_error));
            board
        })
        .collect();
    Ok(Board {
        schema_version: SCHEMA_VERSION,
        generated_at: now.into(),
        home: home.root().to_owned(),
        columns: COLUMNS.map(Column::name),
        projects,
    })
}
