//! `argani factory time-limit`: changes the time limit.

use argani_core::factory::SessionId;
use argani_core::home::FoundTask;
use serde_json::json;

use crate::cli::agent_input;
use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::refusal::Refused;
use crate::cli::result::ResultKind;
use crate::cli::write::write;

pub fn run(call: &Call, task: &FoundTask, session: &str, input: &str) -> Answer {
    let Some(change) = agent_input::time_limit(input) else {
        return call.usage();
    };
    let refused = Refused {
        action: &call.name,
        command: &format!("argani factory time-limit {}", task.code),
    };
    let id = SessionId::parse(session);
    write(
        call,
        task,
        Some(session),
        &refused,
        |actions| actions.change_time_limit(task, id.as_ref(), &change.limit, &change.reason),
        |_| {
            let mut answer = Answer::new(ResultKind::Ok);
            answer.data.insert("applied".to_owned(), json!(true));
            answer
        },
    )
}
