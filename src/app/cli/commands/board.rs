//! `argani board`: computes the board, and writes it to `board.json` on request.

use std::path::Path;

use argani_core::board::{self, Board, Warning};
use argani_core::home::Error;
use argani_core::home::Unreadable;
use argani_messages::{Language, key};
use argani_platform::clock;
use serde_json::{Value, json};

use crate::cli::answer::Answer;
use crate::cli::call::{Call, language_of};
use crate::cli::report::add_violations;
use crate::cli::result::{ResultKind, Role};

/// `all` shows every project, else only the one of `directory`; `write` exports every project.
pub fn run(call: &Call, all: bool, write: bool, directory: Option<&Path>) -> Answer {
    let language = language_of(&call.home, directory);
    // What is wrong with the home comes before what is wrong with the directory.
    if let Err(error) = call.home.check() {
        return call.failed(&error);
    }
    let mut only = None;
    if !all && !write {
        let directory = directory
            .map(Path::to_owned)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let name = match call.home.resolve(&directory) {
            Ok(found) => found.project,
            // The board still shows a project of a newer version, with its warning.
            Err(Error::HomeSchemaNewer { file, .. }) if folder_of(&file).is_some() => {
                folder_of(&file).unwrap_or_default()
            }
            Err(error) => return call.failed(&error),
        };
        only = Some(name);
    }
    let shown = |name: &str| only.as_ref().is_none_or(|only| only == name);
    let board = match board::compute_shown(&call.home, clock::now(), language, shown) {
        Ok(board) => board,
        Err(error) => return call.failed(&error),
    };
    let data = json!(board);
    if write && let Err(error) = board::export(&call.home, &data) {
        return export_failed(call, language, &error);
    }
    let mut answer = Answer::new(ResultKind::Ok);
    warn_about_configuration(&mut answer, call, language, &board);
    warn_about_skipped_lines(&mut answer, language, &board);
    // The export is in the file, not in the output.
    if let (false, Value::Object(data)) = (write, data) {
        answer.data = data;
    }
    answer
}

/// The name of the project whose folder holds `file`.
fn folder_of(file: &Path) -> Option<String> {
    Some(file.parent()?.file_name()?.to_str()?.to_owned())
}

fn export_failed(call: &Call, language: Language, error: &Error) -> Answer {
    let Error::Io { source, .. } = error else {
        return call.failed(error);
    };
    let file = call.home.board_file().display().to_string();
    let problem = source.to_string();
    let values = [("file", file.as_str()), ("problem", &problem)];
    Answer::report(language, key::BOARD_EXPORT_FAILED, Role::Cause, &values)
}

/// One warning for each project that is shown with invalid values (FR-BRD-006).
fn warn_about_configuration(answer: &mut Answer, call: &Call, language: Language, board: &Board) {
    for file in call.home.projects().unwrap_or_default() {
        if !board.projects.iter().any(|shown| shown.name == file.folder) {
            continue;
        }
        let violations = match &file.project {
            Ok(project) => &project.violations,
            Err(Unreadable::Invalid(violations)) => violations,
            Err(Unreadable::Newer { .. }) => continue,
        };
        add_violations(answer, language, &file.folder, &file.file, violations);
    }
}

/// One warning for each damaged file that the board was read from.
fn warn_about_skipped_lines(answer: &mut Answer, language: Language, board: &Board) {
    let of_a_line = |warning: &&Warning| warning.key == key::DATA_LINE_SKIPPED.name();
    let warnings = board.projects.iter().flat_map(|project| {
        let tasks = project.tasks.iter().flat_map(|task| &task.warnings);
        project.warnings.iter().chain(tasks)
    });
    for warning in warnings.filter(of_a_line) {
        let count = warning.detail["count"].to_string();
        let file = warning.detail["file"].as_str().unwrap_or_default();
        let values = [("count", count.as_str()), ("file", file)];
        answer.add(language, key::DATA_LINE_SKIPPED, &values);
    }
}
