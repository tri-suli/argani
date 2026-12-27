//! `argani check`: checks one artifact as its writer must (FR-ART-019, FR-ARC-024).

use argani_core::checker::{Artifact, Violation};
use argani_core::home::{FoundTask, TaskSnapshot};
use argani_core::stage::check_artifact;
use serde_json::{Value, json};

use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::environment::with_environment;
use crate::cli::refusal;
use crate::cli::result::ResultKind;

pub fn run(call: &Call, task: &FoundTask, file: &str) -> Answer {
    // Before the task folder is read, so that a foreign name opens no file.
    let Some(artifact) = Artifact::from_path(file) else {
        return call.usage();
    };
    let needs_directory = matches!(
        artifact,
        Artifact::Verification | Artifact::Acceptance { .. }
    );
    let read = call
        .home
        .project(&task.project)
        .and_then(|project| Ok((project, TaskSnapshot::read(&task.folder)?)));
    let (project, snapshot) = match read {
        Ok(read) => read,
        Err(error) => return call.failed(&error),
    };
    let found = with_environment(task, needs_directory, |environment| {
        check_artifact(&snapshot, &project, file, environment)
    });
    let violations = match found {
        Ok(Some(violations)) => violations,
        Ok(None) => return call.usage(),
        Err(error) => return call.failed(&error),
    };
    let mut answer = if violations.is_empty() {
        Answer::new(ResultKind::Ok)
    } else {
        let command = format!("argani check {} {file}", task.code);
        refusal::violations(call.language, &violations, &command)
    };
    let listed: Vec<Value> = violations.iter().map(|found| listed(call, found)).collect();
    answer.data.insert("violations".to_owned(), json!(listed));
    answer
}

fn listed(call: &Call, found: &Violation) -> Value {
    json!({
        "rule": found.key.name(),
        "file": found.file,
        "line": found.line,
        "criterion": found.ac.map(|number| format!("AC-{number}")),
        "text": found.message(call.language),
    })
}
