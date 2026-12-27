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
use std::iter;
use std::num::NonZero;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::SystemTime;

use argani_messages::{Language, key};
use argani_platform::file;
use serde::Serialize;
use serde_json::{Value, json};

use crate::home::{
    ArganiHome, Project, ProjectFile, Result, SCHEMA_VERSION, Timestamp, Unreadable, at,
    refuse_newer_file, utf8,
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

/// One entry of a `registry-inconsistent` error: what `names` share. The catalog words the
/// whole of it and has no text for the single kinds, so the names stand for `{problem}`.
fn registry_problem(
    home: &ArganiHome,
    config_key: &str,
    names: &[&str],
    language: Language,
) -> Problem {
    let home = home.root().display().to_string();
    let names = names.join(", ");
    let values = [("home", home.as_str()), ("problem", &names)];
    let (problem, suggestion) = cause_action(language, key::REGISTRY_INCONSISTENT, &values);
    Problem {
        config_key: config_key.to_owned(),
        problem,
        suggestion: Some(suggestion),
    }
}

fn registry_error(problems: Vec<Problem>) -> Option<ProjectError> {
    (!problems.is_empty()).then(|| ProjectError {
        key: key::REGISTRY_INCONSISTENT.name(),
        problems,
    })
}

/// `run` over every item, on at most `threads` threads; the results keep the order of the items.
fn in_parallel<T: Send, R: Send>(
    items: Vec<T>,
    threads: usize,
    run: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let size = items.len().div_ceil(threads.max(1));
    let mut items = items.into_iter();
    let run = &run;
    thread::scope(|scope| {
        let running: Vec<_> = iter::from_fn(|| {
            let chunk: Vec<T> = items.by_ref().take(size).collect();
            (!chunk.is_empty())
                .then(|| scope.spawn(|| chunk.into_iter().map(run).collect::<Vec<R>>()))
        })
        .collect();
        running
            .into_iter()
            .flat_map(|thread| thread.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect()
    })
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
    let clashes: Vec<Problem> = folders
        .chunk_by(|first, second| first.number == second.number)
        .filter(|same| same.len() > 1 && same[0].number.is_some())
        .map(|same| {
            let names: Vec<&str> = same.iter().map(|folder| folder.name.as_str()).collect();
            registry_problem(home, "tasks", &names, language)
        })
        .collect();
    // One thread per core: a task is read and derived without the others (NFR-BRD-001).
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    let read = |folder| task::read(home, file, folder, now, language);
    let mut tasks: Vec<Task> = in_parallel(folders, threads, read)
        .into_iter()
        .flatten()
        .collect();
    task::link(&mut tasks);
    ProjectBoard {
        name: file.folder.clone(),
        prefix: project.map(|project| project.prefix.clone()),
        paths: project.map_or_else(Vec::new, |project| project.paths.clone()),
        working_paths: project.map_or_else(Vec::new, |project| strings(project, "workingPaths")),
        related_projects: project
            .map_or_else(Vec::new, |project| strings(project, "relatedProjects")),
        error: configuration_error(file, language).or_else(|| registry_error(clashes)),
        warnings,
        tasks,
    }
}

/// A warning for each name of `relatedProjects` that no project has (FR-BRD-006).
fn add_unregistered(board: &mut ProjectBoard, files: &[ProjectFile]) {
    // A list with a name twice is invalid and not read, so each name comes once.
    let unknown = board
        .related_projects
        .iter()
        .filter(|name| files.iter().all(|file| file.folder != **name));
    let key = key::RELATED_PROJECT_UNREADABLE.name();
    let warnings = unknown.map(|name| Warning::new(key, json!({"project": name})));
    let warnings: Vec<Warning> = warnings.collect();
    board.warnings.extend(warnings);
}

/// Writes `board` to `board.json` of its Argani home as a whole (FR-BRD-018).
pub fn export(home: &ArganiHome, board: &Value) -> Result<()> {
    home.ensure()?;
    let path = home.board_file();
    refuse_newer_file(&path, SCHEMA_VERSION)?;
    file::write_atomic(&path, format!("{board}\n").as_bytes(), true).map_err(at(&path))
}

/// The board of every project, sorted by name, at `now`. The same files and time give the same
/// board (NFR-BRD-005).
pub fn compute(home: &ArganiHome, now: SystemTime, language: Language) -> Result<Board> {
    compute_shown(home, now, language, |_| true)
}

/// As `compute`, with only the projects that `shown` accepts by name. The tasks of the others
/// are not read, so the board of one project does not cost that of all (NFR-BRD-001).
pub fn compute_shown(
    home: &ArganiHome,
    now: SystemTime,
    language: Language,
    shown: impl Fn(&str) -> bool,
) -> Result<Board> {
    home.check()?;
    // The board holds paths of the home as text.
    utf8(home.root())?;
    let files = home.projects()?;
    // The projects of each prefix, in any letter case.
    let mut prefixes: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for file in &files {
        if let Ok(project) = &file.project {
            let prefix = project.prefix.to_ascii_uppercase();
            prefixes.entry(prefix).or_default().push(&file.folder);
        }
    }
    let projects = files
        .iter()
        .filter(|file| shown(&file.folder))
        .map(|file| {
            let mut board = project_board(home, file, now, language);
            let shared = board
                .prefix
                .as_ref()
                .map(|prefix| &prefixes[&prefix.to_ascii_uppercase()])
                .filter(|names| names.len() > 1);
            if let Some(names) = shared {
                let problem = registry_problem(home, "prefix", names, language);
                match &mut board.error {
                    None => board.error = registry_error(vec![problem]),
                    Some(error) if error.key == key::REGISTRY_INCONSISTENT.name() => {
                        error.problems.push(problem);
                    }
                    // What is wrong in the configuration comes first.
                    Some(_) => {}
                }
            }
            add_unregistered(&mut board, &files);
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
