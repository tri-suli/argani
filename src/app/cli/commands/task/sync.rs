//! `argani task sync`: brings the records up to date.

use argani_core::factory::SessionId;
use argani_core::home::FoundTask;

use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::refusal::Refused;
use crate::cli::result::ResultKind;
use crate::cli::write::write;

pub fn run(call: &Call, task: &FoundTask, session: Option<&str>) -> Answer {
    let refused = Refused {
        action: &call.name,
        command: &format!("argani task sync {}", task.code),
    };
    let id = session.and_then(SessionId::parse);
    write(
        call,
        task,
        session,
        &refused,
        |actions| actions.sync(task, id.as_ref()),
        |_| Answer::new(ResultKind::Ok),
    )
}
