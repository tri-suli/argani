//! `argani task create-snapshot`: copies the project files.

use argani_core::actions::SnapshotOutcome;
use argani_core::factory::SessionId;
use argani_core::home::FoundTask;
use argani_messages::key;

use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::refusal::Refused;
use crate::cli::result::ResultKind;
use crate::cli::write::write;

pub fn run(call: &Call, task: &FoundTask, session: &str) -> Answer {
    let refused = Refused {
        action: &call.name,
        command: &format!("argani task create-snapshot {}", task.code),
    };
    let id = SessionId::parse(session);
    write(
        call,
        task,
        Some(session),
        &refused,
        |actions| actions.create_snapshot(task, id.as_ref()),
        |outcome| {
            let mut answer = Answer::new(ResultKind::Ok);
            if outcome == (SnapshotOutcome::Created { recreated: true }) {
                let code = task.code.to_string();
                let values = [("project", task.project.as_str()), ("task", &code)];
                answer.add(call.language, key::SNAPSHOT_RECREATED, &values);
            }
            answer
        },
    )
}
